//! A REPL whose inputs are compiled to WasmGC modules.
//!
//! [`runtime`] runs the modules, and [`shell`] answers the `:` commands of a
//! prompt, over a REPL that knows none of them.

pub mod runtime;
pub mod shell;
