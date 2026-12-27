//! The [`Runtime`] on wasmtime.

use std::num::NonZeroUsize;

use wasmtime::{
    AnyRef, Caller, Config, Engine, Extern, Func, GcHeapOutOfMemory, Instance, Linker, Module,
    Rooted, Store, ThrownException, Val, WasmBacktrace, WasmBacktraceDetails,
};
/// The crate of the WASI that [`Wasmtime::new`] takes, in the version that it
/// takes.
pub use wasmtime_wasi;
use wasmtime_wasi::I32Exit;
use wasmtime_wasi::p1::{self, WasiP1Ctx};

use super::{Frame, Import, Runtime, Trap, TrapKind, Why, ctrl_c};

/// The stack that the calls of the host get besides that of wasm.
const HOST_STACK: usize = 1 << 20;

/// How a [`Wasmtime`] is configured.
#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// The bytes of stack for the code of the cells. The thread that runs them
    /// needs a stack that holds these and the calls of the host.
    pub max_wasm_stack: usize,
    /// What frees the objects that nothing points to.
    pub collector: Collector,
}

impl Default for Options {
    /// 512 KiB, the default of wasmtime, which hold about 16,000 calls of a
    /// small function, and [`Collector::Drc`].
    fn default() -> Options {
        Options {
            max_wasm_stack: 512 << 10,
            collector: Collector::Drc,
        }
    }
}

/// What frees the objects that nothing points to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Collector {
    /// Counts references. It never frees a cycle.
    Drc,
    /// Copies what is alive, and so frees a cycle. The documentation of
    /// wasmtime says that it is not ready for use.
    Copying,
}

/// The modules of a session, in one store of wasmtime, which keeps every
/// instance until it goes.
pub struct Wasmtime {
    store: Store<WasiP1Ctx>,
    /// What [`Import::Host`] gives.
    host: Linker<WasiP1Ctx>,
}

impl Wasmtime {
    /// A runtime whose modules get `wasi`.
    pub fn new(wasi: WasiP1Ctx, options: Options) -> wasmtime::Result<Wasmtime> {
        let engine = Engine::new(&config(options))?;
        let mut host = Linker::new(&engine);
        // The functions work on the memory that their caller exports.
        p1::add_to_linker_sync(&mut host, |wasi: &mut WasiP1Ctx| wasi)?;
        // The epoch stops the code, so the code does not have to ask.
        host.func_wrap("env", "check_interrupt", || 0i32)?;
        host.func_wrap("env", "wasm_try", wasm_try)?;
        Ok(Wasmtime {
            store: Store::new(&engine, wasi),
            host,
        })
    }

    /// From now on a Ctrl-C stops the code of this runtime, and of no other,
    /// and does not end the process.
    pub fn stop_on_ctrl_c(&self) {
        ctrl_c::interrupts(self.store.engine());
    }

    /// What a Ctrl-C does.
    #[cfg(test)]
    pub(crate) fn stop(&self) {
        self.store.engine().increment_epoch();
    }

    /// How the code that `error` stopped ended.
    fn stopped(&mut self, error: &wasmtime::Error) -> Why {
        if let Some(exit) = error.downcast_ref::<I32Exit>() {
            return Why::Exit(exit.0);
        }
        if error.is::<ThrownException>() {
            // The store holds it until someone takes it.
            let _ = self.store.take_pending_exception();
        }
        let frames = error
            .downcast_ref::<WasmBacktrace>()
            .map(frames)
            .unwrap_or_default();
        let (kind, message) = match error.downcast_ref::<wasmtime::Trap>() {
            Some(trap) => (kind(*trap), trap.to_string()),
            None => (TrapKind::Other, error.root_cause().to_string()),
        };
        Why::Trap(Trap {
            kind,
            message,
            frames,
        })
    }
}

impl Runtime for Wasmtime {
    type Instance = Instance;
    type Export = Extern;

    fn start(&mut self) {
        // The epoch moves only at a Stop.
        self.store.set_epoch_deadline(1);
    }

    fn instantiate(
        &mut self,
        wasm: &[u8],
        imports: &[Import<'_, Extern>],
    ) -> Result<Instance, Why> {
        let module = Module::new(self.store.engine(), wasm).map_err(|e| broken(&e))?;
        if module.imports().len() != imports.len() {
            return Err(Why::Broken(format!(
                "{} values for {} imports",
                imports.len(),
                module.imports().len()
            )));
        }
        let mut values = Vec::with_capacity(imports.len());
        for (import, declared) in imports.iter().zip(module.imports()) {
            values.push(match import {
                Import::Export(export) => (*export).clone(),
                Import::Host => self
                    .host
                    .get_by_import(&mut self.store, &declared)
                    .ok_or_else(|| {
                        Why::Broken(format!(
                            "the host has no `{}.{}`",
                            declared.module(),
                            declared.name()
                        ))
                    })?,
            });
        }
        Instance::new(&mut self.store, &module, &values).map_err(|error| {
            // Code runs here too: a start function, and the initializer of a
            // global with a GC type.
            if ran(&error) {
                self.stopped(&error)
            } else if let Some(limit) = error.to_string().strip_prefix(LIMIT) {
                Why::Full(limit.to_string())
            } else {
                broken(&error)
            }
        })
    }

    fn export(&mut self, instance: &Instance, name: &str) -> Option<Extern> {
        instance.get_export(&mut self.store, name)
    }

    fn call(&mut self, func: &Extern) -> Result<(), Why> {
        let func = func
            .clone()
            .into_func()
            .ok_or_else(|| Why::Broken("a call of what is not a function".to_string()))?
            .typed::<(), ()>(&self.store)
            .map_err(|e| broken(&e))?;
        func.call(&mut self.store, ())
            .map_err(|error| self.stopped(&error))
    }
}

fn config(options: Options) -> Config {
    let mut config = Config::new();
    config
        .wasm_gc(true)
        .wasm_function_references(true)
        .wasm_tail_call(true)
        .wasm_exceptions(true)
        .collector(match options.collector {
            Collector::Drc => wasmtime::Collector::DeferredReferenceCounting,
            Collector::Copying => wasmtime::Collector::Copying,
        })
        .epoch_interruption(true)
        .max_wasm_stack(options.max_wasm_stack)
        // `Engine::new` refuses a wasm stack larger than this one, which only
        // a call with `async` takes.
        .async_stack_size(options.max_wasm_stack + HOST_STACK)
        .wasm_backtrace_details(WasmBacktraceDetails::Disable)
        // As many as the stack holds, since a call takes 16 bytes or more. The
        // default of 20 loses the first call of a recursion.
        .wasm_backtrace_max_frames(NonZeroUsize::new(options.max_wasm_stack / 16));
    config
}

/// `env.wasm_try`: calls `f` with `x`, and answers 0, or 1 when a stack
/// overflow ended the call. Any other error goes on to the caller of the
/// module.
fn wasm_try(
    mut caller: Caller<'_, WasiP1Ctx>,
    f: Option<Func>,
    x: Option<Rooted<AnyRef>>,
) -> wasmtime::Result<i32> {
    let f = f.ok_or(wasmtime::Trap::NullReference)?;
    match f.call(&mut caller, &[Val::AnyRef(x)], &mut []) {
        Ok(()) => Ok(0),
        Err(e) if e.downcast_ref() == Some(&wasmtime::Trap::StackOverflow) => Ok(1),
        Err(e) => Err(e),
    }
}

/// A module that did not compile or link. The name of the import is in the
/// causes of the error, and not in the last one.
fn broken(error: &wasmtime::Error) -> Why {
    Why::Broken(format!("{error:#}"))
}

/// How the message of wasmtime starts when a store has all the instances,
/// memories or tables that it takes. The error has no type of its own.
const LIMIT: &str = "resource limit exceeded: ";

/// Returns `true` if `error` comes from code that ran, `false` if it comes from
/// the linking. wasmtime adds the calls to whatever stops the code, but for the
/// initializer of a global, which can only trap or fill the heap.
fn ran(error: &wasmtime::Error) -> bool {
    error.is::<WasmBacktrace>()
        || error.is::<wasmtime::Trap>()
        || error.is::<GcHeapOutOfMemory<()>>()
}

fn frames(backtrace: &WasmBacktrace) -> Vec<Frame> {
    backtrace
        .frames()
        .iter()
        .map(|f| Frame {
            module: f.module().name().map(str::to_string),
            func: f.func_name().map(str::to_string),
            offset: f.module_offset(),
        })
        .collect()
}

fn kind(trap: wasmtime::Trap) -> TrapKind {
    use wasmtime::Trap as T;
    match trap {
        T::Interrupt => TrapKind::Interrupt,
        T::StackOverflow => TrapKind::StackOverflow,
        T::MemoryOutOfBounds => TrapKind::MemoryOutOfBounds,
        T::IntegerDivisionByZero => TrapKind::IntegerDivisionByZero,
        T::IntegerOverflow => TrapKind::IntegerOverflow,
        T::BadSignature => TrapKind::BadSignature,
        T::IndirectCallToNull => TrapKind::IndirectCallToNull,
        T::TableOutOfBounds => TrapKind::TableOutOfBounds,
        T::UnreachableCodeReached => TrapKind::Unreachable,
        _ => TrapKind::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;
    use std::time::Duration;
    use wasmtime_wasi::WasiCtxBuilder;

    fn runtime() -> Wasmtime {
        with(Options::default())
    }

    fn with(options: Options) -> Wasmtime {
        let mut runtime = Wasmtime::new(WasiCtxBuilder::new().build_p1(), options).unwrap();
        runtime.start();
        runtime
    }

    /// Instantiates `wat`, whose imports are all of the host.
    fn instantiate(runtime: &mut Wasmtime, wat: &str) -> Result<Instance, Why> {
        let wasm = wat::parse_str(wat).unwrap();
        let count = Module::new(runtime.store.engine(), &wasm)
            .unwrap()
            .imports()
            .len();
        runtime.instantiate(&wasm, &vec![Import::Host; count])
    }

    /// Instantiates `wat` and calls its `run`.
    fn run(runtime: &mut Wasmtime, wat: &str) -> Result<(), Why> {
        let instance = instantiate(runtime, wat)?;
        let run = runtime.export(&instance, "run").unwrap();
        runtime.call(&run)
    }

    fn trap(result: Result<impl std::fmt::Debug, Why>) -> Trap {
        match result {
            Err(Why::Trap(trap)) => trap,
            other => panic!("not a trap: {other:?}"),
        }
    }

    #[test]
    fn a_limit_of_the_store_is_not_a_broken_module() {
        let tables = "(table 0 funcref)".repeat(100);
        for (module, limit) in [("", "instance"), (tables.as_str(), "table")] {
            let mut runtime = runtime();
            let wasm = wat::parse_str(format!("(module {module})")).unwrap();
            // Compiled once, since a session would compile each of the 10,000.
            let compiled = Module::new(runtime.store.engine(), &wasm).unwrap();
            while Instance::new(&mut runtime.store, &compiled, &[]).is_ok() {}
            for _ in 0..2 {
                match runtime.instantiate(&wasm, &[]) {
                    Err(Why::Full(message)) => assert!(message.contains(limit), "{message}"),
                    other => panic!("not full: {other:?}"),
                }
            }
        }
    }

    fn broken(result: Result<impl std::fmt::Debug, Why>) -> String {
        match result {
            Err(Why::Broken(message)) => message,
            other => panic!("not broken: {other:?}"),
        }
    }

    /// Its initializer runs as code, so it stops at the epoch.
    const NULL_GLOBAL: &str = r#"(module
        (type $t (struct))
        (global $g (export "g") (mut (ref null $t)) (ref.null $t))
        (func (export "run") (global.set $g (struct.new $t))))"#;

    const LOOP: &str = r#"(module $forever
        (func $spin (export "run") (loop $l (br $l))))"#;

    #[test]
    fn a_null_global_starts_in_the_first_module() {
        assert_eq!(run(&mut runtime(), NULL_GLOBAL), Ok(()));
    }

    #[test]
    fn a_stop_ends_a_loop_and_not_the_run_after_it() {
        let mut runtime = runtime();
        let engine = runtime.store.engine().clone();
        let stop = thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            engine.increment_epoch();
        });
        let trap = trap(run(&mut runtime, LOOP));
        stop.join().unwrap();
        assert_eq!(trap.kind, TrapKind::Interrupt);
        assert_eq!(trap.frames[0].module.as_deref(), Some("forever"));
        assert_eq!(trap.frames[0].func.as_deref(), Some("spin"));
        assert!(trap.frames[0].offset.is_some());

        runtime.start();
        assert_eq!(run(&mut runtime, NULL_GLOBAL), Ok(()));
    }

    #[test]
    fn a_stop_during_an_instantiation_is_a_trap() {
        let mut runtime = runtime();
        runtime.stop();
        let trap = trap(instantiate(&mut runtime, NULL_GLOBAL));
        assert_eq!(trap.kind, TrapKind::Interrupt);
    }

    #[test]
    fn what_stops_a_start_function_is_not_a_broken_module() {
        let start = |code: &str| {
            let wat = format!(
                r#"(module
                (import "wasi_snapshot_preview1" "proc_exit" (func $exit (param i32)))
                (memory (export "memory") 1) (tag $e) (type $big (array i64))
                (func $start {code}) (start $start))"#
            );
            instantiate(&mut runtime(), &wat).map(drop)
        };
        assert_eq!(start("(call $exit (i32.const 7))"), Err(Why::Exit(7)));
        assert_eq!(trap(start("unreachable")).kind, TrapKind::Unreachable);
        assert_eq!(trap(start("(throw $e)")).kind, TrapKind::Other);
        let too_large = "(drop (array.new_default $big (i32.const 0x7fffffff)))";
        assert_eq!(trap(start(too_large)).kind, TrapKind::Other);
    }

    #[test]
    fn a_global_that_fills_the_heap_is_not_a_broken_module() {
        // The first is more than what the 64 MB leave of the 4 GB of a heap,
        // and the second more than any heap has.
        for length in ["0x1ffffff0", "0x7fffffff"] {
            let wat = format!(
                r#"(module (type $big (array i64))
                    (global (ref $big) (array.new_default $big (i32.const 0x800000)))
                    (global (ref $big) (array.new_default $big (i32.const {length}))))"#
            );
            let trap = trap(instantiate(&mut runtime(), &wat));
            assert_eq!(trap.kind, TrapKind::Other, "{length}");
        }
    }

    #[test]
    fn a_trap_says_its_kind() {
        for (code, kind) in [
            ("unreachable", TrapKind::Unreachable),
            ("call $f", TrapKind::StackOverflow),
            (
                "(drop (i32.load (i32.const -1)))",
                TrapKind::MemoryOutOfBounds,
            ),
            (
                "(drop (i32.div_s (i32.const 1) (i32.const 0)))",
                TrapKind::IntegerDivisionByZero,
            ),
            (
                "(drop (i32.div_s (i32.const 0x80000000) (i32.const -1)))",
                TrapKind::IntegerOverflow,
            ),
            (
                "(drop (call_indirect (result i32) (i32.const 0)))",
                TrapKind::BadSignature,
            ),
            (
                "(call_indirect (i32.const 1))",
                TrapKind::IndirectCallToNull,
            ),
            ("(call_indirect (i32.const 9))", TrapKind::TableOutOfBounds),
            ("(drop (ref.as_non_null (ref.null any)))", TrapKind::Other),
            ("(throw $e)", TrapKind::Other),
        ] {
            let wat = format!(
                r#"(module (memory 1) (table 2 funcref) (elem (i32.const 0) $f) (tag $e)
                    (func $f (export "run") {code}))"#
            );
            let mut runtime = runtime();
            let trap = trap(run(&mut runtime, &wat));
            assert_eq!(trap.kind, kind, "{code}");
            assert_eq!(trap.frames[0].func.as_deref(), Some("f"), "{code}");
            assert!(!runtime.store.has_pending_exception(), "{code}");
            assert_eq!(run(&mut runtime, NULL_GLOBAL), Ok(()), "after {code}");
        }
    }

    #[test]
    fn the_frames_reach_the_first_call_of_a_recursion() {
        let trap = trap(run(
            &mut runtime(),
            r#"(module (func $f (call $f)) (func $first (export "run") (call $f)))"#,
        ));
        assert!(trap.frames.len() > 1000);
        assert_eq!(trap.frames.last().unwrap().func.as_deref(), Some("first"));
    }

    #[test]
    fn a_larger_stack_holds_more_calls() {
        let wat = r#"(module
            (func $f (param i32)
                (if (local.get 0) (then (call $f (i32.sub (local.get 0) (i32.const 1))))))
            (func (export "run") (call $f (i32.const 100000))))"#;
        assert_eq!(trap(run(&mut runtime(), wat)).kind, TrapKind::StackOverflow);
        // The trace still reaches the first call.
        let endless = r#"(module (func $f (call $f)) (func $first (export "run") (call $f)))"#;
        let options = Options {
            max_wasm_stack: 16 << 20,
            ..Options::default()
        };
        let large = thread::Builder::new().stack_size(20 << 20).spawn(move || {
            let trap = trap(run(&mut with(options), endless));
            assert_eq!(trap.frames.last().unwrap().func.as_deref(), Some("first"));
            run(&mut with(options), wat)
        });
        assert_eq!(large.unwrap().join().unwrap(), Ok(()));
    }

    #[test]
    fn an_exit_gives_its_code() {
        let wat = r#"(module
            (import "wasi_snapshot_preview1" "proc_exit" (func $exit (param i32)))
            (memory (export "memory") 1)
            (func (export "run") (call $exit (i32.const 7)) unreachable))"#;
        let mut runtime = runtime();
        assert_eq!(run(&mut runtime, wat), Err(Why::Exit(7)));
        assert_eq!(run(&mut runtime, NULL_GLOBAL), Ok(()));
    }

    /// Calls `$f`, whose body is `code`, through `wasm_try`, and traps with a
    /// division by zero if the answer is not `answer`.
    fn try_(code: &str, answer: i32) -> Result<(), Why> {
        let wat = format!(
            r#"(module
            (import "env" "wasm_try" (func $try (param funcref anyref) (result i32)))
            (import "env" "check_interrupt" (func $check (result i32)))
            (tag $e)
            (elem declare func $f)
            (func $f (param anyref) {code})
            (func (export "run")
                (if (call $check) (then unreachable))
                (if (i32.ne (call $try (ref.func $f) (ref.i31 (i32.const 5)))
                            (i32.const {answer}))
                    (then (drop (i32.div_s (i32.const 1) (i32.const 0)))))))"#
        );
        run(&mut runtime(), &wat)
    }

    #[test]
    fn wasm_try_goes_on_after_a_stack_overflow() {
        assert_eq!(try_("(call $f (local.get 0))", 1), Ok(()));
    }

    #[test]
    fn wasm_try_passes_the_value() {
        let traps_unless_5 = "(if (i32.ne (i31.get_s (ref.cast (ref i31) (local.get 0)))
                                          (i32.const 5)) (then unreachable))";
        assert_eq!(try_(traps_unless_5, 0), Ok(()));
    }

    #[test]
    fn wasm_try_stops_at_nothing_else() {
        assert_eq!(trap(try_("unreachable", 1)).kind, TrapKind::Unreachable);
        assert_eq!(trap(try_("(throw $e)", 1)).kind, TrapKind::Other);
    }

    #[test]
    fn an_import_that_the_host_lacks_is_named() {
        let wat = r#"(module (import "env" "nothing" (func)))"#;
        assert_eq!(
            broken(instantiate(&mut runtime(), wat)),
            "the host has no `env.nothing`"
        );
    }

    #[test]
    fn an_import_of_another_type_is_named() {
        let mut runtime = runtime();
        let instance = instantiate(&mut runtime, NULL_GLOBAL).unwrap();
        let global = runtime.export(&instance, "g").unwrap();
        let wasm = wat::parse_str(r#"(module (import "repl" "x" (global i32)))"#).unwrap();
        let message = broken(runtime.instantiate(&wasm, &[Import::Export(&global)]));
        assert!(message.contains("`repl::x`"), "{message}");
        assert!(message.contains("expected global"), "{message}");
    }

    #[test]
    fn a_module_that_is_not_valid_is_broken() {
        let message = broken(runtime().instantiate(b"\0asm\x01\0\0\0\x01", &[]));
        assert!(message.contains("offset"), "{message}");
        let one = wat::parse_str(r#"(module (import "a" "b" (func)))"#).unwrap();
        assert_eq!(
            broken(runtime().instantiate(&one, &[])),
            "0 values for 1 imports"
        );
    }

    #[test]
    fn a_run_of_another_type_is_broken() {
        let wat = r#"(module (func (export "run") (param i32)))"#;
        broken(run(&mut runtime(), wat));
        let wat = r#"(module (memory (export "run") 1))"#;
        assert_eq!(
            broken(run(&mut runtime(), wat)),
            "a call of what is not a function"
        );
    }

    #[test]
    fn copying_frees_a_cycle() {
        // 300 objects of 16 MB that point to themselves, which are more than
        // the 4 GB that a heap can have.
        let wat = r#"(module
            (type $bytes (array (mut i8)))
            (type $t (struct (field $self (mut (ref null $t))) (field (ref $bytes))))
            (func (export "run") (local $n i32) (local $o (ref null $t))
                (loop $l
                    (local.set $o (struct.new $t (ref.null $t)
                        (array.new_default $bytes (i32.const 0x1000000))))
                    (struct.set $t $self (local.get $o) (local.get $o))
                    (local.set $n (i32.add (local.get $n) (i32.const 1)))
                    (br_if $l (i32.lt_u (local.get $n) (i32.const 300))))))"#;
        let options = Options {
            collector: Collector::Copying,
            ..Options::default()
        };
        assert_eq!(run(&mut with(options), wat), Ok(()));
    }

    #[test]
    fn a_why_says_what_happened() {
        assert_eq!(Why::Exit(3).to_string(), "exit with code 3");
        assert_eq!(Why::Broken("x".to_string()).to_string(), "x");
        assert_eq!(
            Why::Full("x".to_string()).to_string(),
            "the runtime takes no more modules: x"
        );
        let trap = trap(run(
            &mut runtime(),
            LOOP.replace("(br $l)", "unreachable").as_str(),
        ));
        assert_eq!(
            Why::Trap(trap).to_string(),
            "wasm trap: wasm `unreachable` instruction executed"
        );
    }
}
