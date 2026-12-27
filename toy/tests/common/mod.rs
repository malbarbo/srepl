use srepl::runtime::native::wasmtime_wasi::WasiCtxBuilder;
use srepl::runtime::native::wasmtime_wasi::p2::pipe::MemoryOutputPipe;
use srepl::runtime::native::{Options, Wasmtime};
use toy::repl::Toy;

/// A session, and what it shows.
pub fn toy() -> (Toy<Wasmtime>, MemoryOutputPipe) {
    let output = MemoryOutputPipe::new(1 << 20);
    let wasi = WasiCtxBuilder::new().stdout(output.clone()).build_p1();
    let runtime = Wasmtime::new(wasi, Options::default()).expect("wasmtime starts");
    (Toy::new(runtime).expect("the runtime runs"), output)
}
