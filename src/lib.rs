//! A REPL whose inputs are compiled to WasmGC modules.
//!
//! [`session`] links the modules of an input to those of the earlier ones and
//! runs them, on an engine that [`runtime`] describes. [`shell`] answers the
//! `:` commands of a prompt, over a REPL that knows none of them. A language
//! puts its compiler between the two. In an engine that is a wasm module, `page`
//! writes the exports that a page calls.

#[cfg(target_family = "wasm")]
pub mod page;
pub mod runtime;
pub mod session;
pub mod shell;
