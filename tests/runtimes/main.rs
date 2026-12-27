//! What a runtime does for a session, on each runtime, with modules written by
//! hand.
#![cfg(any(feature = "native", feature = "wamr"))]

#[path = "../common/mod.rs"]
mod common;
mod runtime;
mod session;

use common::Engine;

/// What differs from a runtime to another.
trait Tested: Engine {
    /// How the message of a wrong import names it.
    const IMPORT: fn(&str, &str) -> String;
    /// What the message says of a `run` that gives an `i32`.
    const WRONG_RUN: &str;

    /// A runtime with 64 KiB of stack.
    fn small() -> Self;
}

#[cfg(feature = "native")]
impl Tested for srepl::runtime::native::Wasmtime {
    const IMPORT: fn(&str, &str) -> String = |module, name| format!("`{module}::{name}`");
    const WRONG_RUN: &str = "type mismatch";

    fn small() -> Self {
        use srepl::runtime::native::Options;
        use srepl::runtime::native::wasmtime_wasi::WasiCtxBuilder;
        let options = Options {
            max_wasm_stack: 64 << 10,
            ..Options::default()
        };
        Self::new(WasiCtxBuilder::new().build_p1(), options).unwrap()
    }
}

#[cfg(feature = "wamr")]
impl Tested for srepl::runtime::wamr::Wamr {
    const IMPORT: fn(&str, &str) -> String = |module, name| format!("`{module}.{name}`");
    const WRONG_RUN: &str = "0 parameters and 1 results";

    fn small() -> Self {
        use srepl::runtime::wamr::Options;
        let options = Options {
            max_wasm_stack: 64 << 10,
            ..Options::inherit_stdio().unwrap()
        };
        Self::new(options).unwrap()
    }
}
