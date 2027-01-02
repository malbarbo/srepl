//! What a session asks of the engine that runs its cells.
//!
//! `wasmtime` is the one on wasmtime, `swasm` the one on the interpreter of swasm,
//! and `host` the one of an engine that is a wasm module.

#[cfg(any(feature = "wasmtime", feature = "swasm"))]
mod ctrl_c;
#[cfg(target_family = "wasm")]
pub mod host;
#[cfg(feature = "swasm")]
pub mod swasm;
#[cfg(feature = "wasmtime")]
pub mod wasmtime;

use std::fmt;

use wasmparser::{BinaryReaderError, Parser, Payload};

/// An engine that runs modules, and keeps what they export for the modules
/// that come later.
pub trait Runtime {
    /// A module that was instantiated.
    type Instance;

    /// What an instance exports: a function, a global, a memory, a table or a
    /// tag. It is valid for as long as the runtime lives.
    type Export;

    /// Begins a run of the user. A Stop that came before is forgotten, and one
    /// that comes from here on stops the code of any instantiation and call,
    /// until the next `start`. In a browser and on swasm it stops only code that
    /// asks `env.check_interrupt`, but for the stop of `Swasm::stopper`. Nothing
    /// runs before the first one.
    fn start(&mut self);

    /// Compiles a module and instantiates it with `imports`, one for each
    /// import of the module, in its order.
    fn instantiate(
        &mut self,
        wasm: &[u8],
        imports: &[Import<'_, Self::Export>],
    ) -> Result<Self::Instance, Why>;

    /// What `instance` exports as `name`.
    fn export(&mut self, instance: &Self::Instance, name: &str) -> Option<Self::Export>;

    /// Calls `func`, a function of type `[] -> []`.
    fn call(&mut self, func: &Self::Export) -> Result<(), Why>;
}

/// The value of an import of [`Runtime::instantiate`].
#[derive(Clone, Copy, Debug)]
pub enum Import<'a, E> {
    /// What the runtime gives for the name of the import: a function of WASI,
    /// `env.check_interrupt` or `env.wasm_try`.
    Host,
    /// An export of an earlier instance.
    Export(&'a E),
}

/// Why a module did not run to its end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    /// `proc_exit`, with its code.
    Exit(i32),
    /// A trap, an exception that nothing caught, or a Stop.
    Trap(Trap),
    /// A module that does not compile or link, which is a bug of the
    /// compiler. The text says what is wrong, with the name of the import.
    Broken(String),
    /// An import that the host was asked for and does not have. A browser says
    /// it as [`Why::Broken`]. Nothing of the module ran.
    NoImport {
        /// The module of the import.
        module: String,
        /// Its name.
        name: String,
    },
    /// A runtime that had no memory for the module, or reached a limit of its own.
    /// Nothing of the module ran. A smaller one can still fit on swasm, and none
    /// on wasmtime. The text says what was full.
    Full(String),
}

impl fmt::Display for Why {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Why::Exit(code) => write!(f, "exit with code {code}"),
            Why::Trap(trap) => f.write_str(&trap.message),
            Why::Broken(message) => f.write_str(message),
            Why::NoImport { module, name } => write!(f, "the host has no `{module}.{name}`"),
            Why::Full(limit) => write!(f, "the runtime can not take the module: {limit}"),
        }
    }
}

impl std::error::Error for Why {}

/// Code that stopped before its end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trap {
    /// What stopped it.
    pub kind: TrapKind,
    /// The words of the runtime.
    pub message: String,
    /// The calls that were running, innermost first. In a browser, the calls of
    /// the engine that ran the cell come after those of the cell, and the
    /// browser can leave out the last ones. swasm leaves out those after the
    /// first 1,024. It has those of the functions of the host too, and none for
    /// an exception that nothing caught or for a stop of `Swasm::stopper`.
    pub frames: Vec<Frame>,
}

/// What stopped the code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrapKind {
    /// A Stop of the user, such as a Ctrl-C.
    Interrupt,
    /// The calls filled the stack.
    StackOverflow,
    /// An access outside a linear memory.
    MemoryOutOfBounds,
    /// An integer division by zero.
    IntegerDivisionByZero,
    /// An integer division whose result does not fit.
    IntegerOverflow,
    /// An indirect call of a function of another type.
    BadSignature,
    /// An indirect call of an empty element of a table.
    IndirectCallToNull,
    /// An access outside a table.
    TableOutOfBounds,
    /// The instruction `unreachable`.
    Unreachable,
    /// An object that does not fit in the heap of the collector. In a browser
    /// it is [`TrapKind::Other`].
    FullHeap,
    /// An exception that nothing caught. In a browser it is
    /// [`TrapKind::Other`].
    UncaughtException,
    /// Anything else, which the message says.
    Other,
}

/// A call that was running when the code stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    /// The name of the module, from its name section. Safari does not say it.
    pub module: Option<String>,
    /// The name of the function, from the name section.
    pub func: Option<String>,
    /// The index of the function in the module.
    pub index: Option<u32>,
    /// The offset of the code in the bytes of the module, which is that of the call
    /// in a frame that made one. Safari does not say it, and neither does swasm in
    /// the innermost frame and in the functions of the host.
    pub offset: Option<usize>,
}

/// The module and the name of each import of `wasm`, in its order.
pub(crate) fn import_names(wasm: &[u8]) -> Result<Vec<(&str, &str)>, Why> {
    let invalid = |error: BinaryReaderError| Why::Broken(error.to_string());
    let mut names = Vec::new();
    for payload in Parser::new(0).parse_all(wasm) {
        match payload.map_err(invalid)? {
            Payload::ImportSection(section) => {
                for import in section.into_imports() {
                    let import = import.map_err(invalid)?;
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

/// A cell for the tests of a Stop. It writes a byte, and then asks at each turn.
#[cfg(all(test, any(feature = "wasmtime", feature = "swasm")))]
const LOOP: &str = r#"(module $forever
    (import "wasi_snapshot_preview1" "fd_write"
        (func $write (param i32 i32 i32 i32) (result i32)))
    (import "env" "check_interrupt" (func $check (result i32)))
    (memory (export "memory") 1)
    (data (i32.const 0) "\08\00\00\00\01\00\00\00.")
    (func $spin (export "run")
        (drop (call $write (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 16)))
        (loop $l (if (call $check) (then unreachable)) (br $l))))"#;
