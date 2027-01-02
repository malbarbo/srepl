//! The [`Runtime`] on the interpreter of [swasm](::swasm), which has nothing to
//! compile before a cell starts.
//!
//! Only the `env.check_interrupt` of a cell sees the Ctrl-C of
//! [`Swasm::stop_on_ctrl_c`]. [`Swasm::stopper`] also ends a loop that does not
//! ask.
//!
//! What a cell or a program has on wasmtime and not here:
//!
//! - SIMD, more than one memory and a 64-bit memory, which end in
//!   [`Why::Broken`];
//! - a heap of more than 1 GiB;
//! - a stack of [`Options`] for the calls between cells, which take that of the
//!   thread: a recursion between two cells ends before 4,000 calls on a thread of
//!   2 MiB;
//! - all the frames of a trap, with their offsets. Here they are at most 1,024,
//!   the innermost one has no offset, and there is none for an exception that
//!   nothing caught;
//! - a buffer in memory as the stdout, which is a `File`, and on Windows a
//!   directory whose path is not Unicode;
//! - a runtime that is `Send`.

use std::cell::RefMut;

pub use ::swasm::{
    Dir, Exit, Export, HostFunction, HostResult, InstanceId, Number, Options, Params, StartError,
    Wasi,
};
use ::swasm::{Error, Session};

use super::{Frame, Import, Runtime, Trap, TrapKind, Why, ctrl_c};

/// The cells of a session, in instances that share one heap and one state of
/// WASI. `T` is the state that the functions of the language see.
pub struct Swasm<T: 'static = ()> {
    session: Session<T>,
}

impl Swasm {
    /// A runtime with no cells, which have the functions of srepl and those of
    /// the options.
    pub fn new(options: Options) -> Result<Swasm, StartError> {
        Swasm::with_host((), options, Vec::new(), |(), _| Ok(()))
    }
}

impl<T: 'static> Swasm<T> {
    /// A runtime with no cells, which also have `functions`, before the ones of
    /// srepl and of WASI with the same names. `overflow` gets each stack
    /// overflow that `env.wasm_try` catches, and its `Err` ends the cell.
    pub fn with_host(
        state: T,
        options: Options,
        mut functions: Vec<HostFunction<T>>,
        overflow: impl Fn(&mut T, &Trap) -> Result<(), Exit> + 'static,
    ) -> Result<Swasm<T>, StartError> {
        let on_overflow = move |state: &mut T, trap: ::swasm::Trap| overflow(state, &trap.into());
        for function in [
            HostFunction::stop_asked("env", "check_interrupt"),
            HostFunction::catch_overflow("env", "wasm_try", on_overflow),
        ] {
            // swasm refuses two functions with one name.
            if !functions
                .iter()
                .any(|f| (f.module(), f.name()) == (function.module(), function.name()))
            {
                functions.push(function);
            }
        }
        let session = Session::with_host(state, options, functions)?;
        Ok(Swasm { session })
    }

    /// The state that the functions of the language see.
    pub fn state_mut(&mut self) -> RefMut<'_, T> {
        self.session.state_mut()
    }

    /// From now on a Ctrl-C stops the code of this runtime, and of no other,
    /// and does not end the process. Only code that calls `env.check_interrupt`
    /// sees it.
    pub fn stop_on_ctrl_c(&self) {
        ctrl_c::interrupts(ctrl_c::Target::Flag(self.session.stop_flag()));
    }

    /// A function that stops the code of this runtime, from any thread: that of
    /// a call, also in a loop that does not call `env.check_interrupt`, and what
    /// would run until the next [`Runtime::start`]. A cell can catch an
    /// exception at the moment that a stop comes, so call it again until the
    /// code ends. A start function ends only if it asks, and a function of the
    /// host returns first.
    pub fn stopper(&self) -> impl Fn() + Send + Sync + 'static {
        self.session.stopper()
    }

    /// What a Ctrl-C does.
    #[cfg(test)]
    pub(crate) fn stop(&self) {
        use std::sync::atomic::Ordering;
        self.session.stop_flag().store(true, Ordering::Relaxed);
    }
}

impl<T: 'static> Runtime for Swasm<T> {
    type Instance = InstanceId;
    type Export = Export;

    fn start(&mut self) {
        self.session.start();
    }

    fn instantiate(
        &mut self,
        wasm: &[u8],
        imports: &[Import<'_, Export>],
    ) -> Result<InstanceId, Why> {
        let imports: Vec<_> = imports
            .iter()
            .map(|import| match import {
                Import::Host => ::swasm::Import::Host,
                Import::Export(export) => ::swasm::Import::Export(export),
            })
            .collect();
        Ok(self.session.instantiate(wasm, &imports)?)
    }

    fn export(&mut self, instance: &InstanceId, name: &str) -> Option<Export> {
        self.session.export(*instance, name)
    }

    fn call(&mut self, func: &Export) -> Result<(), Why> {
        Ok(self.session.call(func)?)
    }
}

impl From<Error> for Why {
    fn from(error: Error) -> Why {
        match error {
            Error::Exit(code) => Why::Exit(code),
            Error::Trap(trap) => Why::Trap(trap.into()),
            Error::Invalid(message) => Why::Broken(message),
            Error::NoImport { module, name } => Why::NoImport { module, name },
            Error::Full(limit) => Why::Full(limit),
            Error::Limit(_) => Why::Full(error.to_string()),
        }
    }
}

impl From<::swasm::Trap> for Trap {
    fn from(trap: ::swasm::Trap) -> Trap {
        Trap {
            kind: trap.kind.into(),
            message: trap.message,
            frames: trap.frames.into_iter().map(Frame::from).collect(),
        }
    }
}

impl From<::swasm::Frame> for Frame {
    fn from(frame: ::swasm::Frame) -> Frame {
        Frame {
            module: frame.module,
            func: frame.func,
            index: Some(frame.index),
            offset: frame.offset,
        }
    }
}

impl From<::swasm::TrapKind> for TrapKind {
    fn from(kind: ::swasm::TrapKind) -> TrapKind {
        use ::swasm::TrapKind as Of;
        match kind {
            Of::Interrupt => TrapKind::Interrupt,
            Of::StackOverflow => TrapKind::StackOverflow,
            Of::MemoryOutOfBounds => TrapKind::MemoryOutOfBounds,
            Of::IntegerDivisionByZero => TrapKind::IntegerDivisionByZero,
            Of::IntegerOverflow => TrapKind::IntegerOverflow,
            Of::BadSignature => TrapKind::BadSignature,
            Of::IndirectCallToNull => TrapKind::IndirectCallToNull,
            Of::TableOutOfBounds => TrapKind::TableOutOfBounds,
            Of::Unreachable => TrapKind::Unreachable,
            Of::FullHeap => TrapKind::FullHeap,
            Of::UncaughtException => TrapKind::UncaughtException,
            Of::Other => TrapKind::Other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{LOOP, import_names};
    use super::*;
    use std::fs::File;
    use std::io::{self, Read};
    #[cfg(unix)]
    use std::os::fd::OwnedFd as Owned;
    #[cfg(windows)]
    use std::os::windows::io::OwnedHandle as Owned;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread;
    use std::time::Duration;

    fn new() -> Swasm {
        let mut runtime = Swasm::new(Options::default()).unwrap();
        runtime.start();
        runtime
    }

    /// Instantiates `wat`, whose imports are of the host, and calls its `run`.
    fn run<T>(runtime: &mut Swasm<T>, wat: &str) -> Result<(), Why> {
        let wasm = wat::parse_str(wat).unwrap();
        let imports = vec![Import::Host; import_names(&wasm)?.len()];
        let instance = runtime.instantiate(&wasm, &imports)?;
        let run = runtime.export(&instance, "run").unwrap();
        runtime.call(&run)
    }

    fn trap(result: Result<(), Why>) -> Trap {
        match result {
            Err(Why::Trap(trap)) => trap,
            other => panic!("not a trap: {other:?}"),
        }
    }

    const EMPTY: &str = r#"(module (func (export "run")))"#;

    #[test]
    fn a_stop_ends_a_loop_that_asks_and_not_the_run_after_it() {
        let (mut reader, writer) = io::pipe().unwrap();
        let wasi = Wasi {
            stdout: File::from(Owned::from(writer)),
            ..Wasi::inherit_stdio().unwrap()
        };
        let options = Options {
            wasi: Some(wasi),
            ..Options::default()
        };
        let mut runtime = Swasm::new(options).unwrap();
        runtime.start();
        let trap = thread::scope(|scope| {
            let flag = runtime.session.stop_flag();
            scope.spawn(move || {
                // The cell runs by then.
                reader.read_exact(&mut [0]).unwrap();
                flag.store(true, Ordering::Relaxed);
            });
            trap(run(&mut runtime, LOOP))
        });
        assert_eq!(trap.kind, TrapKind::Interrupt);
        let spin = Frame {
            module: Some("forever".to_string()),
            func: Some("spin".to_string()),
            index: Some(2),
            offset: None,
        };
        assert_eq!(trap.frames, [spin]);
        runtime.start();
        assert_eq!(run(&mut runtime, EMPTY), Ok(()));
    }

    #[test]
    fn the_stopper_ends_a_loop_that_does_not_ask() {
        let mut runtime = new();
        let stop = runtime.stopper();
        let ended = Arc::new(AtomicBool::new(false));
        let thread = thread::spawn({
            let ended = ended.clone();
            move || {
                while !ended.load(Ordering::Relaxed) {
                    stop();
                    thread::sleep(Duration::from_millis(1));
                }
            }
        });
        let spin = r#"(module (func (export "run") (loop $l (br $l))))"#;
        let result = run(&mut runtime, spin);
        ended.store(true, Ordering::Relaxed);
        thread.join().unwrap();
        assert_eq!(trap(result).kind, TrapKind::Interrupt);
        runtime.start();
        assert_eq!(run(&mut runtime, EMPTY), Ok(()));
    }

    #[test]
    fn a_function_of_the_language_comes_before_that_of_srepl() {
        let functions = vec![HostFunction::new(
            "env",
            "check_interrupt",
            |_, count: &mut i32, ()| {
                *count += 1;
                Ok(*count)
            },
        )];
        let options = Options::default();
        let mut runtime = Swasm::with_host(5, options, functions, |_, _| Ok(())).unwrap();
        runtime.start();
        let wat = r#"(module (import "env" "check_interrupt" (func $f (result i32)))
            (func (export "run") (if (i32.ne (call $f) (i32.const 6)) (then unreachable))))"#;
        assert_eq!(run(&mut runtime, wat), Ok(()));
        assert_eq!(*runtime.state_mut(), 6);
    }

    #[test]
    fn the_language_gets_the_overflow_that_wasm_try_catches() {
        let overflow = |traps: &mut Vec<Trap>, trap: &Trap| {
            traps.push(trap.clone());
            // The second one ends the cell.
            if traps.len() < 2 {
                Ok(())
            } else {
                Err(Exit(9))
            }
        };
        let options = Options::default();
        let mut runtime = Swasm::with_host(Vec::new(), options, Vec::new(), overflow).unwrap();
        runtime.start();
        let wat = r#"(module $m
            (import "env" "wasm_try" (func $try (param funcref anyref) (result i32)))
            (elem declare func $f)
            (func $f (param anyref) (call $f (local.get 0)) (call $f (local.get 0)))
            (func (export "run")
                (if (i32.ne (call $try (ref.func $f) (ref.null any)) (i32.const 1))
                    (then unreachable))
                (drop (call $try (ref.func $f) (ref.null any))) unreachable))"#;
        assert_eq!(run(&mut runtime, wat), Err(Why::Exit(9)));
        let overflows = runtime.state_mut();
        assert_eq!(overflows.len(), 2);
        for trap in &*overflows {
            assert_eq!(trap.kind, TrapKind::StackOverflow);
            let frame = &trap.frames[0];
            assert_eq!(frame.module.as_deref(), Some("m"));
            assert_eq!((frame.func.as_deref(), frame.index), (Some("f"), Some(1)));
        }
    }

    #[test]
    fn a_directory_can_have_two_colons() {
        let options = Options {
            wasi: Some(Wasi {
                dirs: vec![Dir {
                    guest: "a::b".to_string(),
                    host: ".".into(),
                }],
                ..Wasi::inherit_stdio().unwrap()
            }),
            ..Options::default()
        };
        assert!(Swasm::new(options).is_ok());
    }

    #[test]
    fn what_ends_a_cell_goes_from_swasm_to_srepl() {
        let (module, name) = ("m".to_string(), "f".to_string());
        let error = Error::NoImport {
            module: module.clone(),
            name: name.clone(),
        };
        assert_eq!(Why::from(error), Why::NoImport { module, name });
        let text = || "no memory".to_string();
        assert_eq!(Why::from(Error::Full(text())), Why::Full(text()));
        assert_eq!(Why::from(Error::Invalid(text())), Why::Broken(text()));
        let locals = "i64 ".repeat(40_000);
        let wat = format!("(module (func (export \"run\") (local {locals})))");
        match run(&mut new(), &wat) {
            Err(Why::Full(message)) => assert!(message.contains("locals"), "{message}"),
            other => panic!("not full: {other:?}"),
        }
        // 1 GiB is more than what the first array leaves.
        let wat = r#"(module (type $big (array i64)) (global $a (mut (ref null $big)) (ref.null $big))
            (func (export "run")
                (global.set $a (array.new_default $big (i32.const 0x4000000)))
                (drop (array.new_default $big (i32.const 0x4000000)))))"#;
        assert_eq!(trap(run(&mut new(), wat)).kind, TrapKind::FullHeap);
    }
}
