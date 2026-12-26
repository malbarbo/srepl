use srepl::runtime::native::{Options, Wasmtime};
use toy::repl::Toy;
use wasmtime_wasi::WasiCtxBuilder;
use wasmtime_wasi::p2::pipe::MemoryOutputPipe;

/// A session, and what it shows.
pub fn toy() -> (Toy<Wasmtime>, MemoryOutputPipe) {
    let output = MemoryOutputPipe::new(1 << 20);
    let wasi = WasiCtxBuilder::new().stdout(output.clone()).build_p1();
    let runtime = Wasmtime::new(wasi, Options::default()).expect("wasmtime starts");
    (Toy::new(runtime).expect("the runtime runs"), output)
}
