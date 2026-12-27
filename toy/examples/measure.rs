//! Measures a session on wasmtime: the time of an input, from its text to the
//! end of its cell, the memory of a session of many, and garbage with cycles.
//!
//! `cargo run --release -p toy --example measure -- drc|copying`

use std::error::Error;
use std::time::{Duration, Instant};

use srepl::runtime::native::wasmtime_wasi::WasiCtxBuilder;
use srepl::runtime::native::{Collector, Options, Wasmtime};
use srepl::runtime::{Import, Runtime};
use srepl::session::{Cell, Ended, Session};
use toy::repl::Toy;
use wasm_encoder::{
    BlockType, CodeSection, ExportKind, ExportSection, FieldType, Function, FunctionSection,
    HeapType, Module, RefType, StorageType, TypeSection, ValType,
};

/// An input of each kind, one a line. `toy/web/measure.ts` runs the same.
const INPUTS: &str = include_str!("measure.txt");

/// Counts the time of the instantiations, which has that of the compilation.
struct Timed {
    inner: Wasmtime,
    instantiate: Duration,
}

impl Runtime for &mut Timed {
    type Instance = <Wasmtime as Runtime>::Instance;
    type Export = <Wasmtime as Runtime>::Export;

    fn start(&mut self) {
        self.inner.start();
    }

    fn instantiate(
        &mut self,
        wasm: &[u8],
        imports: &[Import<'_, Self::Export>],
    ) -> Result<Self::Instance, srepl::runtime::Why> {
        let start = Instant::now();
        let instance = self.inner.instantiate(wasm, imports);
        self.instantiate += start.elapsed();
        instance
    }

    fn export(&mut self, instance: &Self::Instance, name: &str) -> Option<Self::Export> {
        self.inner.export(instance, name)
    }

    fn call(&mut self, func: &Self::Export) -> Result<(), srepl::runtime::Why> {
        self.inner.call(func)
    }
}

/// The memory of the process, in KiB.
fn resident() -> Result<usize, Box<dyn Error>> {
    let status = std::fs::read_to_string("/proc/self/status")?;
    let line = status.lines().find_map(|l| l.strip_prefix("VmRSS:"));
    let kib = line.and_then(|l| l.split_whitespace().next());
    Ok(kib.ok_or("no VmRSS")?.parse()?)
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let collector = match args.next().as_deref() {
        Some("drc") => Collector::Drc,
        Some("copying") => Collector::Copying,
        _ => return Err("the collector is `drc` or `copying`".into()),
    };
    let count = 1000;

    let options = Options {
        collector,
        ..Options::default()
    };
    let start = Instant::now();
    let mut timed = Timed {
        inner: Wasmtime::new(WasiCtxBuilder::new().build_p1(), options)?,
        instantiate: Duration::ZERO,
    };
    let mut toy = Toy::new(&mut timed)?;
    println!("start: {:?}, {} KiB", start.elapsed(), resident()?);

    let before = resident()?;
    let (mut call, mut slowest) = (Duration::ZERO, Duration::ZERO);
    let start = Instant::now();
    for input in INPUTS.lines().cycle().take(count) {
        let start = Instant::now();
        call += toy.input(input).map_err(|failure| failure.to_string())?;
        slowest = slowest.max(start.elapsed());
    }
    let total = start.elapsed();
    let memory = resident()? - before;
    drop(toy);
    let each = |time: Duration| time / count as u32;
    println!(
        "{count} inputs: each {:?} (instantiate {:?}, call {:?}), slowest {slowest:?}",
        each(total),
        each(timed.instantiate),
        each(call),
    );
    println!("memory: {memory} KiB, {} KiB each", memory / count);

    for objects in [1_000_000, 10_000_000, 100_000_000] {
        let mut session = Session::new(Wasmtime::new(WasiCtxBuilder::new().build_p1(), options)?);
        let ended = match session.run(&[cycles(objects)]) {
            Ended::Returned(time) => format!("{time:?}"),
            Ended::Stopped { why, .. } => format!("stopped: {why}"),
        };
        println!("{objects} cycles: {ended}, {} KiB", resident()?);
    }
    Ok(())
}

/// A cell that makes `objects` objects that point to themselves, and keeps
/// none.
fn cycles(objects: i32) -> Cell {
    let object = ValType::Ref(RefType {
        nullable: true,
        heap_type: HeapType::Concrete(0),
    });
    let mut types = TypeSection::new();
    types.ty().struct_([FieldType {
        element_type: StorageType::Val(object),
        mutable: true,
    }]);
    types.ty().function([], []);
    let mut functions = FunctionSection::new();
    functions.function(1);
    let mut exports = ExportSection::new();
    exports.export("run", ExportKind::Func, 0);
    let mut run = Function::new([(1, ValType::I32), (1, object)]);
    run.instructions()
        .i32_const(objects)
        .local_set(0)
        .loop_(BlockType::Empty)
        .struct_new_default(0)
        .local_tee(1)
        .local_get(1)
        .struct_set(0, 0)
        .local_get(0)
        .i32_const(1)
        .i32_sub()
        .local_tee(0)
        .br_if(0)
        .end()
        .end();
    let mut code = CodeSection::new();
    code.function(&run);
    let mut module = Module::new();
    module
        .section(&types)
        .section(&functions)
        .section(&exports)
        .section(&code);
    Cell {
        wasm: module.finish(),
        publishes: Vec::new(),
    }
}
