//! The functions that a language gives to its cells on a page.
//!
//! A cell can import only an export of a module, and the engine is one, so each
//! function is an export of the engine, which [`cell_functions!`] writes.
//!
//! The function runs on the stack of the cell, and a stack overflow inside it
//! would leave the engine half done. So the export first uses more stack than a
//! function should need, in [`guard`], and an overflow there ends the cell with
//! nothing of the engine begun. An overflow, a panic or another trap past that
//! point leaves [`RUNNING`] set, and [`Host`](super::Host) then ends the engine.
//!
//! [`cell_functions!`]: crate::cell_functions!

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use wasmparser::{BinaryReaderError, Parser, Payload};

use super::{Handle, wasm_memory_read, wasm_memory_write};

/// A function of the table that [`cell_functions!`](crate::cell_functions!)
/// writes.
#[derive(Clone, Copy, Debug)]
pub struct CellFunction {
    #[doc(hidden)]
    pub module: &'static str,
    #[doc(hidden)]
    pub name: &'static str,
    /// The export of the engine.
    #[doc(hidden)]
    pub export: &'static str,
}

/// Writes the functions that a language gives to its cells, and a table of them
/// for [`Host::new`](crate::runtime::host::Host::new).
///
/// ```ignore
/// srepl::cell_functions! {
///     /// What the cells import.
///     pub static FUNCTIONS;
///     "lang" "measure" => fn lang_measure(text: i32, size: i32) -> i32 = measure;
/// }
///
/// fn measure(memory: &Memory, text: i32, size: i32) -> i32 { ... }
/// ```
///
/// A line has the module and the name of the import, the export of the engine
/// that it becomes, and the function that it calls. The parameters and the
/// result are `i32`, `i64`, `f32` and `f64`.
///
/// - A function that panics ends the engine, and one that runs a cell panics. It
///   has no way to stop the cell: it returns a number, and the cell traps.
/// - It has 64 KB of the stack of the browser. If it needs more, near the end of
///   the stack it ends the engine, and not only the cell.
/// - Both srepl and the crate that calls the macro need `opt-level = 1` at least,
///   so a language sets it for the two in the `dev` profile of its workspace, as
///   the one here is not used there. Without it, each overflow loses a part of
///   the stack that the engine has in its memory, which is 64 KB for srepl.
#[macro_export]
macro_rules! cell_functions {
    (
        $(#[$attr:meta])*
        $vis:vis static $table:ident;
        $($module:literal $name:literal =>
            fn $export:ident($($arg:ident: $ty:ident),* $(,)?) $(-> $result:ident)? = $f:path;)*
    ) => {
        $(#[$attr])*
        $vis static $table: &[$crate::runtime::host::CellFunction] = &[
            $($crate::runtime::host::CellFunction {
                module: $module,
                name: $name,
                export: ::std::stringify!($export),
            }),*
        ];

        $(
            #[unsafe(no_mangle)]
            extern "C" fn $export($($arg: $ty),*) $(-> $result)? {
                // An overflow in the guard does not give back what this function
                // took of the stack in the memory. So it takes nothing there, and
                // leaves the rest to another function.
                #[inline(never)]
                fn body($($arg: $ty),*) $(-> $result)? {
                    $crate::runtime::host::run_function(|memory| $f(memory, $($arg),*))
                }
                $crate::runtime::host::guard();
                body($($arg),*)
            }
        )*
    };
}

/// The memory that the cells share.
#[derive(Debug)]
pub struct Memory(u32);

impl Memory {
    /// The `len` bytes at `address`, or none if they are not all in the memory.
    /// The numbers of a cell are `i32`, whose bits are these.
    pub fn read(&self, address: u32, len: u32) -> Option<Vec<u8>> {
        // A cell with a bug may give any length, so the last byte says that there
        // are as many, before the buffer is made.
        if let Some(before) = len.checked_sub(1) {
            self.read_into(address.checked_add(before)?, &mut [0])?;
        }
        let mut bytes = vec![0; len as usize];
        self.read_into(address, &mut bytes)?;
        Some(bytes)
    }

    fn read_into(&self, address: u32, bytes: &mut [u8]) -> Option<()> {
        // SAFETY: the host writes `len` bytes.
        let status = unsafe { wasm_memory_read(self.0, address, bytes.as_mut_ptr(), bytes.len()) };
        (status == 0).then_some(())
    }

    /// Writes `bytes` at `address`. None if they do not fit in the memory, and
    /// then nothing is written.
    pub fn write(&self, address: u32, bytes: &[u8]) -> Option<()> {
        // SAFETY: the host reads `len` bytes.
        let status = unsafe { wasm_memory_write(self.0, address, bytes.as_ptr(), bytes.len()) };
        (status == 0).then_some(())
    }
}

/// Returns `true` if `handle` is of a memory, `false` if it is of another export.
pub(super) fn is_memory(handle: &Handle) -> bool {
    Memory(handle.0).read(0, 0).is_some()
}

/// Whether a function of the language runs.
static RUNNING: AtomicBool = AtomicBool::new(false);

/// The memory of the call that runs, for [`run_function`], which the cell gives
/// no handle. 0 is none.
static MEMORY: AtomicU32 = AtomicU32::new(0);

/// Runs `f`, a function of the language, with the memory of the cells.
#[doc(hidden)]
pub fn run_function<T>(f: impl FnOnce(&Memory) -> T) -> T {
    // An overflow that `env.wasm_try` caught ended the one before.
    end_if_running();
    RUNNING.store(true, Ordering::Relaxed);
    let result = f(&Memory(MEMORY.load(Ordering::Relaxed)));
    RUNNING.store(false, Ordering::Relaxed);
    result
}

/// Runs code of the cells, whose functions see `memory`.
pub(super) fn run_cells<T>(memory: Option<&Handle>, run: impl FnOnce() -> T) -> T {
    assert!(
        !RUNNING.load(Ordering::Relaxed),
        "a function of the language runs a cell"
    );
    MEMORY.store(memory.map_or(0, |memory| memory.0), Ordering::Relaxed);
    let result = run();
    // The status does not tell of a function that did not end: it is `OK` when
    // `env.wasm_try` caught an overflow in it.
    end_if_running();
    result
}

/// Ends the engine if a function did not end. What the engine has may be broken
/// then, so it runs nothing more, not even the text of a panic.
fn end_if_running() {
    if RUNNING.load(Ordering::Relaxed) {
        core::arch::wasm32::unreachable();
    }
}

const DEPTH: usize = 64;

/// Uses 67 KB of the stack of the browser, and gives them back.
///
/// The calls are few and large. A trap here has them as its innermost frames, and
/// Firefox gives 128 in all. The browser puts many small calls inside others when
/// the code is hot, and they take less then. Nothing here is in the memory of the
/// engine, whose stack does not go back when an overflow ends a call.
#[doc(hidden)]
#[inline(never)]
pub fn guard() {
    use_stack(DEPTH);
}

/// 128 numbers, which each call of [`use_stack`] reads before the next call and
/// writes after it, so 1 KB of its frame is in use at the next call. The reads
/// and the writes are volatile, so no compiler removes them.
static NUMBERS: [AtomicU64; 128] = [const { AtomicU64::new(0) }; 128];

/// Runs `$inner` with eight numbers of `NUMBERS` for each of the rows, which are
/// variables of the function and not an array, which would be in the memory.
macro_rules! keep {
    ($inner:block) => { $inner };
    ($inner:block $row:literal $($rows:literal)*) => {
        let a = read($row);
        let b = read($row + 1);
        let c = read($row + 2);
        let d = read($row + 3);
        let e = read($row + 4);
        let f = read($row + 5);
        let g = read($row + 6);
        let h = read($row + 7);
        keep!($inner $($rows)*);
        write($row, a);
        write($row + 1, b);
        write($row + 2, c);
        write($row + 3, d);
        write($row + 4, e);
        write($row + 5, f);
        write($row + 6, g);
        write($row + 7, h);
    };
}

#[inline(never)]
fn use_stack(depth: usize) {
    if let Some(depth) = depth.checked_sub(1) {
        keep!({ use_stack(depth) } 0 8 16 24 32 40 48 56 64 72 80 88 96 104 112 120);
    }
}

#[inline(always)]
fn read(i: usize) -> u64 {
    // SAFETY: the address is of a static.
    unsafe { NUMBERS[i].as_ptr().read_volatile() }
}

#[inline(always)]
fn write(i: usize, number: u64) {
    // SAFETY: the address is of a static that takes writes, and the engine has
    // one thread.
    unsafe { NUMBERS[i].as_ptr().write_volatile(number) }
}

/// The module and the name of each import of `wasm`, in its order.
pub(super) fn import_names(wasm: &[u8]) -> Result<Vec<(&str, &str)>, BinaryReaderError> {
    let mut names = Vec::new();
    for payload in Parser::new(0).parse_all(wasm) {
        match payload? {
            Payload::ImportSection(section) => {
                for import in section.into_imports() {
                    let import = import?;
                    names.push((import.module, import.name));
                }
            }
            // The imports come before the code, which can be long.
            Payload::CodeSectionStart { .. } => break,
            _ => {}
        }
    }
    Ok(names)
}
