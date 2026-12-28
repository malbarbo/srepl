//! The [`Runtime`] of an engine that is itself a wasm module, on the
//! `env.wasm_*` imports of its host. The host runs the modules with its own
//! wasm, such as that of a browser. `docs/host.md` is the contract of these:
//!
//! - `wasm_instantiate(bytes, len, slots, n, out) -> status`: `slots` are `n`
//!   [`Slot`]s, one for each import of the module in its order. The instance
//!   goes into `*out`;
//! - `wasm_export(instance, name, len) -> handle`, 0 if there is none;
//! - `wasm_call(func, sig, sig_len, vals) -> status`: a signature is a letter
//!   for each parameter, a `:` and a letter for each result;
//! - `wasm_error(buf, cap) -> len`: the message of the last failure or trap.
//!   `len` is its whole length;
//! - `wasm_trace(buf, cap) -> len`: the calls of the last trap, a line each,
//!   innermost first: the index of the function, the offset in the module in
//!   hex, the name of the module and that of the function, with tabs between
//!   them. What the browser does not say is empty;
//! - `wasm_memory_read(memory, address, to, len) -> status` and
//!   `wasm_memory_write(memory, address, from, len) -> status`: copy bytes of the
//!   memory of a cell, or answer -1 if they are not all in it;
//! - `wasm_drop(handle)`: the host forgets it;
//! - `check_interrupt() -> i32`: 1 if the user asked for a Stop.
//!
//! When the status is not [`OK`], its detail is in `vals[0]`, or in `*out`.
#![expect(unsafe_code, reason = "the imports of the host are C functions")]

mod functions;

pub use functions::{CellFunction, Memory};
#[doc(hidden)]
pub use functions::{guard, run_function};

use super::{Frame, Import, Runtime, Trap, TrapKind, Why};
use functions::{import_names, is_memory, run_cells};

/// An import of `wasm_instantiate`: `kind` 0 is what the host gives, and 1 the
/// handle in `value`.
#[repr(C)]
struct Slot {
    kind: u32,
    value: u32,
}

const OK: i32 = 0;
const TRAP: i32 = 1;
const EXIT: i32 = 3;
const STOP: i32 = 4;

#[link(wasm_import_module = "env")]
unsafe extern "C" {
    safe fn check_interrupt() -> i32;
    safe fn wasm_drop(handle: u32);
    fn wasm_instantiate(
        bytes: *const u8,
        len: usize,
        slots: *const Slot,
        n: usize,
        out: *mut u32,
    ) -> i32;
    fn wasm_export(instance: u32, name: *const u8, len: usize) -> u32;
    fn wasm_call(func: u32, sig: *const u8, sig_len: usize, vals: *mut u64) -> i32;
    fn wasm_error(buf: *mut u8, cap: usize) -> usize;
    fn wasm_trace(buf: *mut u8, cap: usize) -> usize;
    fn wasm_memory_read(memory: u32, address: u32, to: *mut u8, len: usize) -> i32;
    fn wasm_memory_write(memory: u32, address: u32, from: *const u8, len: usize) -> i32;
}

/// The host of the module that this code is in.
///
/// A Stop reaches the code only through its own `env.check_interrupt`, and the
/// host is the one that forgets a Stop when a run begins.
#[derive(Debug, Default)]
pub struct Host {
    functions: Vec<(CellFunction, Handle)>,
    /// The memory of the cells: the one that the last cell with a `memory`
    /// exported.
    memory: Option<Handle>,
    /// The memory of the cell that was instantiated and did not return yet. If it
    /// fails, no later cell can have its memory.
    new_memory: Option<Handle>,
}

impl Host {
    /// A host whose cells can also import `functions`, which
    /// [`cell_functions!`](crate::cell_functions!) writes. [`Host::default`] has
    /// none.
    ///
    /// # Panics
    ///
    /// If the engine does not export one of them, which is a bug of its build.
    pub fn new(functions: &[CellFunction]) -> Host {
        let functions = functions.iter().map(|&function| {
            let handle = export(ENGINE, function.export)
                .unwrap_or_else(|| panic!("the engine does not export `{}`", function.export));
            (function, handle)
        });
        Host {
            functions: functions.collect(),
            memory: None,
            new_memory: None,
        }
    }

    /// The handle of the function of the language `module.name`, or 0.
    fn function(&self, (module, name): (&str, &str)) -> u32 {
        self.functions
            .iter()
            .find(|(function, _)| (function.module, function.name) == (module, name))
            .map_or(0, |(_, handle)| handle.0)
    }
}

/// The instance of the engine itself.
const ENGINE: u32 = 0;

fn export(instance: u32, name: &str) -> Option<Handle> {
    // SAFETY: the host reads `len` bytes.
    let handle = unsafe { wasm_export(instance, name.as_ptr(), name.len()) };
    (handle != 0).then(|| Handle(handle))
}

/// An instance or an export, which the host keeps until it is dropped.
#[derive(Debug)]
pub struct Handle(u32);

impl Drop for Handle {
    fn drop(&mut self) {
        wasm_drop(self.0);
    }
}

impl Runtime for Host {
    type Instance = Handle;
    type Export = Handle;

    fn start(&mut self) {}

    fn instantiate(&mut self, wasm: &[u8], imports: &[Import<'_, Handle>]) -> Result<Handle, Why> {
        // Only a function of the language needs the names of the imports.
        let names = if self.functions.is_empty() {
            Vec::new()
        } else {
            import_names(wasm).map_err(|error| Why::Broken(error.to_string()))?
        };
        let slots: Vec<Slot> = imports
            .iter()
            .enumerate()
            .map(|(i, import)| match import {
                Import::Host => match names.get(i).map_or(0, |&name| self.function(name)) {
                    0 => Slot { kind: 0, value: 0 },
                    value => Slot { kind: 1, value },
                },
                Import::Export(handle) => Slot {
                    kind: 1,
                    value: handle.0,
                },
            })
            .collect();
        let mut out = 0;
        // SAFETY: the host reads `len` bytes and `n` slots, and writes `out`.
        let status = run_cells(self.memory.as_ref(), || unsafe {
            wasm_instantiate(
                wasm.as_ptr(),
                wasm.len(),
                slots.as_ptr(),
                slots.len(),
                &mut out,
            )
        });
        if status != OK {
            return Err(why(status, out.into()));
        }
        self.new_memory = if self.functions.is_empty() {
            None
        } else {
            export(out, "memory").filter(is_memory)
        };
        Ok(Handle(out))
    }

    fn export(&mut self, instance: &Handle, name: &str) -> Option<Handle> {
        export(instance.0, name)
    }

    fn call(&mut self, func: &Handle) -> Result<(), Why> {
        let sig = ":";
        let mut detail = 0;
        // SAFETY: the host reads `sig_len` bytes. The function takes and gives
        // no value, so the host writes only the detail.
        let new_memory = self.new_memory.take();
        let memory = new_memory.as_ref().or(self.memory.as_ref());
        let status = run_cells(memory, || unsafe {
            wasm_call(func.0, sig.as_ptr(), sig.len(), &mut detail)
        });
        match status {
            OK => {
                self.memory = new_memory.or(self.memory.take());
                Ok(())
            }
            _ => Err(why(status, detail)),
        }
    }
}

/// What a status other than [`OK`] says, with its detail.
fn why(status: i32, detail: u64) -> Why {
    match status {
        EXIT => Why::Exit(detail as i32),
        TRAP | STOP => Why::Trap(Trap {
            kind: match kind(detail) {
                _ if status == STOP => TrapKind::Interrupt,
                // A cell stops itself with `unreachable` when the user asks for
                // a Stop. The host knows a trap by the words of the browser, and
                // one with words it does not know is `Other`.
                TrapKind::Unreachable | TrapKind::Other if check_interrupt() == 1 => {
                    TrapKind::Interrupt
                }
                kind => kind,
            },
            message: message(),
            frames: frames(),
        }),
        _ => Why::Broken(message()),
    }
}

fn kind(code: u64) -> TrapKind {
    match code {
        1 => TrapKind::Interrupt,
        2 => TrapKind::StackOverflow,
        3 => TrapKind::MemoryOutOfBounds,
        4 => TrapKind::IntegerDivisionByZero,
        5 => TrapKind::IntegerOverflow,
        7 => TrapKind::BadSignature,
        8 => TrapKind::IndirectCallToNull,
        9 => TrapKind::TableOutOfBounds,
        10 => TrapKind::Unreachable,
        _ => TrapKind::Other,
    }
}

/// A text that the host writes. It says the whole length, and a longer text is
/// asked for again.
fn text(write: impl Fn(*mut u8, usize) -> usize) -> String {
    let mut buf = vec![0; 256];
    loop {
        let len = write(buf.as_mut_ptr(), buf.len());
        if len <= buf.len() {
            buf.truncate(len);
            return String::from_utf8_lossy(&buf).into_owned();
        }
        buf.resize(len, 0);
    }
}

fn message() -> String {
    // SAFETY: the host writes at most `cap` bytes.
    text(|buf, cap| unsafe { wasm_error(buf, cap) })
}

/// The calls of the last trap, also of a stack overflow that `env.wasm_try`
/// caught, so that a function that the cell calls after it can show them. They
/// go on below the cell, with the calls of the engine.
pub fn frames() -> Vec<Frame> {
    // SAFETY: as in `message`.
    text(|buf, cap| unsafe { wasm_trace(buf, cap) })
        .lines()
        .map(|line| {
            let mut fields = line.split('\t');
            let mut field = || fields.next().filter(|field| !field.is_empty());
            let index = field().and_then(|index| index.parse().ok());
            let offset = field().and_then(|offset| usize::from_str_radix(offset, 16).ok());
            Frame {
                module: field().map(str::to_string),
                func: field().map(str::to_string),
                index,
                offset,
            }
        })
        .collect()
}
