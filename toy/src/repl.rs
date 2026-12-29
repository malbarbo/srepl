//! The REPL of the language, over any runtime.

use std::fmt;
use std::time::Duration;

use srepl::runtime::{Runtime, TrapKind, Why};
use srepl::session::{Ended, Session};
use srepl::shell::{Completion, Enter, Outcome, Refused, Repl};

use crate::check::{Scope, check, type_of};
use crate::syntax::{KEYWORDS, open_parentheses, parse, parse_expr};
use crate::{Refusal, compile};

/// The state of a session: the names and their types here, and the values and
/// the functions in the cells.
pub struct Toy<R: Runtime> {
    session: Session<R>,
    scope: Scope,
    /// Counts the inputs, to name their cells.
    inputs: usize,
}

/// Why an input did not run to its end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// Nothing ran.
    Refused(Refusal),
    /// It ran in part. Its names are not defined, and what it wrote to the
    /// earlier ones stays.
    Stopped(Why),
    /// The same, and the text it left could not be written, for the second
    /// reason.
    Unwritten(Why, Why),
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failure::Refused(refusal) => write!(f, "error: {refusal}"),
            Failure::Stopped(Why::Trap(trap)) => match trap.kind {
                TrapKind::Interrupt => f.write_str("interrupted"),
                TrapKind::StackOverflow => f.write_str("stack overflow"),
                TrapKind::Unreachable => f.write_str("failed"),
                _ => write!(f, "bug: {}", trap.message),
            },
            Failure::Stopped(why @ Why::Full(_)) => write!(f, "the session is full: {why}"),
            Failure::Stopped(why) => write!(f, "bug: {why}"),
            Failure::Unwritten(why, unwritten) => {
                let stopped = Failure::Stopped(why.clone());
                write!(f, "{stopped}, and its output was lost: {unwritten}")
            }
        }
    }
}

impl<R: Runtime> Toy<R> {
    /// A session with no names. An `Err` is a runtime that can not run the
    /// first cell.
    pub fn new(runtime: R) -> Result<Toy<R>, Why> {
        let mut session = Session::new(runtime);
        match session.run(&[compile::runtime()]) {
            Ended::Returned(_) => Ok(Toy {
                session,
                scope: Scope::default(),
                inputs: 0,
            }),
            Ended::Stopped { why, .. } => Err(why),
        }
    }

    /// Runs an input, all of it in one cell.
    pub fn input(&mut self, input: &str) -> Result<Duration, Failure> {
        let phrases = parse(input).map_err(Failure::Refused)?;
        let checked = check(&phrases, &self.scope).map_err(Failure::Refused)?;
        self.inputs += 1;
        let cell = compile::compile(&checked, &format!("input {}", self.inputs));
        match self.session.run(&[cell]) {
            Ended::Returned(elapsed) => {
                self.scope = checked.scope;
                Ok(elapsed)
            }
            // Nothing ran, so no text is left, and no cell could write it.
            Ended::Stopped {
                why: why @ Why::Full(_),
                ..
            } => Err(Failure::Stopped(why)),
            Ended::Stopped { why, .. } => {
                self.scope.skip_ids_of(&checked.scope);
                match self.session.run(&[compile::flush()]) {
                    Ended::Returned(_) => Err(Failure::Stopped(why)),
                    Ended::Stopped { why: unwritten, .. } => {
                        Err(Failure::Unwritten(why, unwritten))
                    }
                }
            }
        }
    }
}

impl<R: Runtime> Repl for Toy<R> {
    fn run(&mut self, input: &str) -> Outcome {
        match self.input(input) {
            Ok(elapsed) => Outcome::Ran(elapsed),
            Err(failure) => {
                eprintln!("{failure}");
                Outcome::Failed
            }
        }
    }

    fn type_of(&mut self, expression: &str) -> Result<String, Refused> {
        match parse_expr(expression).and_then(|expr| type_of(&expr, &self.scope)) {
            Ok(ty) => Ok(ty.to_string()),
            Err(refusal) => {
                eprintln!("error: {refusal}");
                Err(Refused)
            }
        }
    }

    /// An input goes on in the next line while a parenthesis is open.
    fn enter(&mut self, input: &str, cursor: usize) -> Enter {
        match open_parentheses(input) {
            0 => Enter::Run,
            _ => Enter::Open(2 * open_parentheses(&input[..cursor])),
        }
    }

    /// Tab indents at the start of a line, and completes a word after it.
    fn complete(&mut self, input: &str, cursor: usize) -> Completion {
        let before = &input[..cursor];
        let line = before.rsplit('\n').next().unwrap_or_default();
        if line.trim().is_empty() {
            return Completion::Indent(2);
        }
        let start = before
            .trim_end_matches(|c: char| c.is_ascii_alphanumeric())
            .len();
        let word = &before[start..];
        if word.is_empty() {
            return Completion::Nothing;
        }
        let (values, types) = (self.scope.values.keys(), self.scope.types.keys());
        let mut names: Vec<String> = values
            .chain(types)
            .map(String::as_str)
            .chain(KEYWORDS.iter().copied())
            .filter(|name| name.starts_with(word))
            .map(str::to_string)
            .collect();
        names.sort();
        if names.is_empty() {
            return Completion::Nothing;
        }
        Completion::Candidates { start, names }
    }
}

#[cfg(all(test, any(feature = "wasmtime", feature = "swasm")))]
#[path = "../../tests/common/mod.rs"]
mod common;

#[cfg(test)]
mod tests {
    use super::*;
    use srepl::runtime::Import;

    /// A runtime with room for this many modules, which runs none.
    struct Room(usize);

    impl Runtime for Room {
        type Instance = ();
        type Export = ();

        fn start(&mut self) {}

        fn instantiate(&mut self, _: &[u8], _: &[Import<'_, ()>]) -> Result<(), Why> {
            self.0 = self.0.checked_sub(1).ok_or(Why::Full("x".to_string()))?;
            Ok(())
        }

        fn export(&mut self, (): &(), _: &str) -> Option<()> {
            Some(())
        }

        fn call(&mut self, (): &()) -> Result<(), Why> {
            Ok(())
        }
    }

    #[test]
    fn a_full_session_says_so() {
        // The runtime of the toy is the first module.
        let mut toy = Toy::new(Room(2)).unwrap();
        assert!(toy.input("let x = 1").is_ok());
        for _ in 0..2 {
            let failure = toy.input("x").unwrap_err();
            let message = "the session is full: the runtime takes no more modules: x";
            assert_eq!(failure.to_string(), message);
        }
    }

    #[cfg(any(feature = "wasmtime", feature = "swasm"))]
    mod on_a_runtime {
        use super::super::common::Engine;
        use super::super::*;
        use srepl::session::Cell;
        use wasm_encoder::{
            CodeSection, EntityType, ExportKind, ExportSection, Function, FunctionSection,
            ImportSection, Module, TypeSection, ValType,
        };

        crate::on_each_runtime! {
            a_text_that_can_not_be_written_does_not_hide_the_failure
            the_text_of_an_input_that_stops_is_written
        }

        /// What differs from a runtime to another.
        trait Tested: Engine {
            /// A runtime whose stdout has no room for a byte.
            fn with_full_output() -> Self;
        }

        #[cfg(feature = "wasmtime")]
        impl Tested for srepl::runtime::wasmtime::Wasmtime {
            fn with_full_output() -> Self {
                use srepl::runtime::wasmtime::Options;
                use srepl::runtime::wasmtime::wasmtime_wasi::WasiCtxBuilder;
                use srepl::runtime::wasmtime::wasmtime_wasi::p2::pipe::MemoryOutputPipe;
                let wasi = WasiCtxBuilder::new()
                    .stdout(MemoryOutputPipe::new(0))
                    .build_p1();
                Self::new(wasi, Options::default()).expect("wasmtime starts")
            }
        }

        #[cfg(feature = "swasm")]
        impl Tested for srepl::runtime::swasm::Swasm {
            fn with_full_output() -> Self {
                use srepl::runtime::swasm::{Options, Wasi};
                let full = std::fs::File::options().write(true).open("/dev/full");
                let wasi = Wasi {
                    stdout: full.expect("Linux has the file"),
                    ..Wasi::inherit_stdio().expect("the process has a stdio")
                };
                let options = Options {
                    wasi: Some(wasi),
                    ..Options::default()
                };
                Self::new(options).expect("swasm starts")
            }
        }

        /// A cell that puts a letter in the line and does not end it, as one that
        /// is stopped while it shows a value.
        fn half_a_line() -> Cell {
            let mut types = TypeSection::new();
            types.ty().function([ValType::I32], []);
            types.ty().function([], []);
            let mut imports = ImportSection::new();
            imports.import("repl", "rt.put", EntityType::Function(0));
            let mut functions = FunctionSection::new();
            functions.function(1);
            let mut exports = ExportSection::new();
            exports.export("run", ExportKind::Func, 1);
            let mut run = Function::new([]);
            run.instructions().i32_const('x' as i32).call(0).end();
            let mut code = CodeSection::new();
            code.function(&run);
            let mut module = Module::new();
            module
                .section(&types)
                .section(&imports)
                .section(&functions)
                .section(&exports)
                .section(&code);
            Cell {
                wasm: module.finish(),
                publishes: Vec::new(),
            }
        }

        fn a_text_that_can_not_be_written_does_not_hide_the_failure<E: Tested>() {
            let mut toy = Toy::new(E::with_full_output()).expect("the runtime runs");
            toy.session.run(&[half_a_line()]);
            let result = toy.input("def f() -> Int = 1 + f(); f()");
            let message = result.expect_err("the calls have no end").to_string();
            assert!(
                message.starts_with("stack overflow, and its output was lost: "),
                "{message}"
            );
        }

        fn the_text_of_an_input_that_stops_is_written<E: Tested>() {
            let (runtime, output) = E::with_output();
            let mut toy = Toy::new(runtime).expect("the runtime runs");
            let ended = toy.session.run(&[half_a_line()]);
            assert!(matches!(ended, Ended::Returned(_)));
            assert_eq!(output.text(), "");
            assert!(toy.input("fail").is_err());
            assert_eq!(output.text(), "x");
        }
    }
}
