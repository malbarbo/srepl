//! Measures a session on wasmtime or on swasm: the time of an input, from its text to the
//! end of its cell, the memory of a session of many, and garbage with cycles.
//!
//! `cargo run --release -p toy --features wasmtime --example measure -- drc|copying|swasm`
//!
//! The first two are the collectors of wasmtime.

use std::error::Error;
use std::fs::File;
use std::time::{Duration, Instant};

use srepl::runtime::wasmtime::wasmtime_wasi::WasiCtxBuilder;
use srepl::runtime::wasmtime::{Collector, Options, Wasmtime};
use srepl::runtime::{Import, Runtime, swasm};
use srepl::session::{Cell, Ended, Session};
use toy::repl::Toy;
use wasm_encoder::{
    BlockType, CodeSection, ExportKind, ExportSection, FieldType, Function, FunctionSection,
    HeapType, Module, RefType, StorageType, TypeSection, ValType,
};

/// An input of each kind, one a line. `toy/web/measure.ts` runs the same.
const INPUTS: &str = include_str!("measure.txt");

/// Counts the time of the instantiations, which has that of the compilation.
struct Timed<R> {
    inner: R,
    instantiate: Duration,
}

impl<R: Runtime> Runtime for &mut Timed<R> {
    type Instance = R::Instance;
    type Export = R::Export;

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
    let wasmtime = |collector| {
        move || {
            let options = Options {
                collector,
                ..Options::default()
            };
            Ok(Wasmtime::new(WasiCtxBuilder::new().build_p1(), options)?)
        }
    };
    match std::env::args().nth(1).as_deref() {
        Some("drc") => measure(wasmtime(Collector::Drc)),
        Some("copying") => measure(wasmtime(Collector::Copying)),
        // What the cells write goes nowhere, as on wasmtime.
        Some("swasm") => measure(|| {
            let wasi = swasm::Wasi {
                stdout: File::options().write(true).open("/dev/null")?,
                ..swasm::Wasi::inherit_stdio()?
            };
            let options = swasm::Options {
                wasi: Some(wasi),
                ..swasm::Options::default()
            };
            Ok(swasm::Swasm::new(options)?)
        }),
        _ => Err("the runtime is `drc`, `copying` or `swasm`".into()),
    }
}

fn measure<R: Runtime>(
    runtime: impl Fn() -> Result<R, Box<dyn Error>>,
) -> Result<(), Box<dyn Error>> {
    let count = 1000;
    let start = Instant::now();
    let mut timed = Timed {
        inner: runtime()?,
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
        let mut session = Session::new(runtime()?);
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
