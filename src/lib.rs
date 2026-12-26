//! A REPL whose inputs are compiled to WasmGC modules.
//!
//! [`session`] links the modules of an input to those of the earlier ones and
//! runs them, on an engine that [`runtime`] describes. [`shell`] answers the
//! `:` commands of a prompt, over a REPL that knows none of them. A language
//! puts its compiler between the two.

pub mod runtime;
pub mod session;
pub mod shell;
