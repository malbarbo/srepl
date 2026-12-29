//! What a runtime does for a session, on each runtime, with modules written by
//! hand.
#![cfg(any(feature = "wasmtime", feature = "swasm"))]

#[path = "../common/mod.rs"]
mod common;
mod runtime;
mod session;

use common::Engine;

/// What differs from a runtime to another.
trait Tested: Engine {
    /// How the message of a wrong import names `x` of `repl`.
    const IMPORT: &str;
    /// What the message says of a `run` that gives an `i32`.
    const WRONG_RUN: &str;

    /// A runtime with 64 KiB of stack.
    fn small() -> Self;
}

#[cfg(feature = "wasmtime")]
impl Tested for srepl::runtime::wasmtime::Wasmtime {
    const IMPORT: &str = "`repl::x`";
    const WRONG_RUN: &str = "type mismatch";

    fn small() -> Self {
        use srepl::runtime::wasmtime::Options;
        use srepl::runtime::wasmtime::wasmtime_wasi::WasiCtxBuilder;
        let options = Options {
            max_wasm_stack: 64 << 10,
            ..Options::default()
        };
        Self::new(WasiCtxBuilder::new().build_p1(), options).unwrap()
    }
}

#[cfg(feature = "swasm")]
impl Tested for srepl::runtime::swasm::Swasm {
    const IMPORT: &str = "`repl.x`";
    const WRONG_RUN: &str = "0 parameters and 1 results";

    fn small() -> Self {
        use srepl::runtime::swasm::Options;
        let options = Options {
            max_wasm_stack: 64 << 10,
            ..Options::inherit_stdio().unwrap()
        };
        Self::new(options).unwrap()
    }
}
