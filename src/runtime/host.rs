//! The [`Runtime`] of an engine that is itself a wasm module, on the
//! `env.wasm_*` imports of its host. The host runs the modules with its own
//! wasm, such as that of a browser.
//!
//! - `wasm_instantiate(bytes, len, slots, n, out) -> status`: `slots` are `n`
//!   [`Slot`]s, one for each import of the module in its order. The instance
//!   goes into `*out`;
//! - `wasm_export(instance, name, len) -> handle`, 0 if there is none;
//! - `wasm_call(func, sig, sig_len, vals) -> status`: a signature is a letter
//!   for each parameter, a `:` and a letter for each result;
//! - `wasm_error(buf, cap) -> len`: the message of the last failure or trap.
//!   `len` is its whole length;
//! - `wasm_frames(id, buf, cap) -> len`: with 0, the calls of the last trap, a
//!   line each, innermost first: the offset in the module in hex, or `-`, a
//!   space, and the name of the function, or nothing;
//! - `wasm_drop(handle)`: the host forgets it;
//! - `check_interrupt() -> i32`: 1 if the user asked for a Stop.
//!
//! When the status is not [`OK`], its detail is in `vals[0]`, or in `*out`.
#![expect(unsafe_code, reason = "the imports of the host are C functions")]

use std::rc::Rc;

use super::{Frame, Import, Runtime, Trap, TrapKind, Why};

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
    fn wasm_frames(id: u32, buf: *mut u8, cap: usize) -> usize;
}

/// The host of the module that this code is in.
///
/// A Stop reaches the code only through its own `env.check_interrupt`, and the
/// host is the one that forgets a Stop when a run begins.
#[derive(Clone, Copy, Debug, Default)]
pub struct Host;

/// An instance or an export, which the host keeps until the last clone goes.
#[derive(Clone, Debug)]
pub struct Handle(Rc<Raw>);

#[derive(Debug)]
struct Raw(u32);

impl Drop for Raw {
    fn drop(&mut self) {
        wasm_drop(self.0);
    }
}

impl Handle {
    fn new(raw: u32) -> Handle {
        Handle(Rc::new(Raw(raw)))
    }
}

impl Runtime for Host {
    type Instance = Handle;
    type Export = Handle;

    fn start(&mut self) {}

    fn instantiate(&mut self, wasm: &[u8], imports: &[Import<'_, Handle>]) -> Result<Handle, Why> {
        let slots: Vec<Slot> = imports
            .iter()
            .map(|import| match import {
                Import::Host => Slot { kind: 0, value: 0 },
                Import::Export(handle) => Slot {
                    kind: 1,
                    value: handle.0.0,
                },
            })
            .collect();
        let mut out = 0;
        // SAFETY: the host reads `len` bytes and `n` slots, and writes `out`.
        let status = unsafe {
            wasm_instantiate(
                wasm.as_ptr(),
                wasm.len(),
                slots.as_ptr(),
                slots.len(),
                &mut out,
            )
        };
        match status {
            OK => Ok(Handle::new(out)),
            _ => Err(why(status, out.into())),
        }
    }

    fn export(&mut self, instance: &Handle, name: &str) -> Option<Handle> {
        // SAFETY: the host reads `len` bytes.
        let handle = unsafe { wasm_export(instance.0.0, name.as_ptr(), name.len()) };
        (handle != 0).then(|| Handle::new(handle))
    }

    fn call(&mut self, func: &Handle) -> Result<(), Why> {
        let sig = ":";
        let mut detail = 0;
        // SAFETY: the host reads `sig_len` bytes. The function takes and gives
        // no value, so the host writes only the detail.
        match unsafe { wasm_call(func.0.0, sig.as_ptr(), sig.len(), &mut detail) } {
            OK => Ok(()),
            status => Err(why(status, detail)),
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

fn frames() -> Vec<Frame> {
    // SAFETY: as in `message`.
    let lines = text(|buf, cap| unsafe { wasm_frames(0, buf, cap) });
    lines
        .lines()
        .map(|line| {
            let (offset, name) = line.split_once(' ').unwrap_or((line, ""));
            Frame {
                module: None,
                func: (!name.is_empty()).then(|| name.to_string()),
                offset: usize::from_str_radix(offset, 16).ok(),
            }
        })
        .collect()
}
