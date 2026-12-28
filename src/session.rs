//! The cells of a session: each is a module that uses what the ones before it
//! published.
//!
//! The compiler of the language writes the cells, and this module knows
//! nothing of inputs.
//!
//! # The contract of a cell
//!
//! - It exports a function `run`, `[] -> []`, and the code of the user runs in
//!   it, never in the start function. In a browser, a start function can not
//!   use WASI on the memory that its module exports.
//! - An import of the module `repl` is a name that an earlier cell published.
//!   Every other import is the host's: WASI, `env.check_interrupt`,
//!   `env.wasm_try`, and what the language gives to its runtime. A cell imports
//!   each name once.
//! - A value that `run` computes goes into a mutable global that starts null,
//!   or zero for a number. A cell that imports a mutable global declares it
//!   with the exact type of the export.
//! - The recursive group of a type is the same, member by member and in the
//!   same order, in every cell that names the type. Two types with the same
//!   structure are one type, so a language where they differ at run time tells
//!   them apart by itself.
//! - It calls `env.check_interrupt`, `[] -> [i32]`, at the entry of a function
//!   and at the head of a loop, through a counter, and executes `unreachable`
//!   when the answer is 1. In a browser nothing else stops a cell, and neither
//!   does on WAMR, but for `Wamr::stopper`.
//! - It exits with a code from 0 to 125.
//! - It gives its name in the name section, without a `.`, an `@` or an end of
//!   line, so that the frames of a [`Trap`] say which cell they are in. Firefox
//!   joins the names of the module and of the function with a `.`.
//!
//! The cells of a session share one linear memory, which is a name like any
//! other: the first cell that needs it publishes it, and a cell that calls
//! WASI also exports it as `memory`. A language that never runs in a browser can
//! give each cell a memory of its own, exported as `memory`. A browser takes few
//! memories.
//!
//! [`Trap`]: crate::runtime::Trap

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use wasmparser::{Parser, Payload};

use crate::runtime::{Import, Runtime, Why};

/// The module of the imports that are names of the session.
const SESSION: &str = "repl";

/// A module that runs once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    /// The module, which exports a function `run`, `[] -> []`.
    pub wasm: Vec<u8>,
    /// The exports that later cells can import, each under a name of the
    /// session.
    pub publishes: Vec<Published>,
}

/// An export of a cell that later cells can import.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Published {
    /// The name of the session, any text. The last cell that publishes a name
    /// wins. A cell already linked keeps what it was linked to.
    pub name: String,
    /// The name of the export.
    pub export: String,
}

/// How the cells of a [`Session::run`] ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ended {
    /// Every cell returned. The time is that of the calls of `run`, without
    /// the instantiations.
    Returned(Duration),
    /// The first `ran` cells returned and are published. The next one did
    /// not, and the ones after it did not start.
    Stopped {
        /// How many cells returned.
        ran: usize,
        /// Why the next one did not.
        why: Why,
    },
}

/// The names that the cells published, over the runtime that runs them.
pub struct Session<R: Runtime> {
    runtime: R,
    names: HashMap<String, R::Export>,
}

impl<R: Runtime> Session<R> {
    /// A session with no names.
    pub fn new(runtime: R) -> Session<R> {
        Session {
            runtime,
            names: HashMap::new(),
        }
    }

    /// The runtime, for what it has of its own, such as a state of the language.
    pub fn runtime_mut(&mut self) -> &mut R {
        &mut self.runtime
    }

    /// Runs the cells in order, up to the first that does not return.
    ///
    /// The names of a cell are published when its `run` returns. What a cell
    /// wrote to the globals and the objects of the earlier ones stays written,
    /// also when it does not return, and the session can go on.
    pub fn run(&mut self, cells: &[Cell]) -> Ended {
        self.runtime.start();
        let mut elapsed = Duration::ZERO;
        for (ran, cell) in cells.iter().enumerate() {
            match self.run_cell(cell) {
                Ok(time) => elapsed += time,
                Err(why) => return Ended::Stopped { ran, why },
            }
        }
        Ended::Returned(elapsed)
    }

    fn run_cell(&mut self, cell: &Cell) -> Result<Duration, Why> {
        let imports = imports(&cell.wasm, &self.names)?;
        let instance = self.runtime.instantiate(&cell.wasm, &imports)?;
        let mut export = |name: &str| {
            self.runtime
                .export(&instance, name)
                .ok_or_else(|| Why::Broken(format!("the cell does not export `{name}`")))
        };
        let run = export("run")?;
        let mut published = Vec::with_capacity(cell.publishes.len());
        for Published { name, export: from } in &cell.publishes {
            published.push((name.clone(), export(from)?));
        }
        let start = Instant::now();
        self.runtime.call(&run)?;
        let elapsed = start.elapsed();
        self.names.extend(published);
        Ok(elapsed)
    }
}

/// The value of each import of `wasm`, in its order.
fn imports<'a, E>(wasm: &[u8], names: &'a HashMap<String, E>) -> Result<Vec<Import<'a, E>>, Why> {
    let invalid = |e: wasmparser::BinaryReaderError| Why::Broken(e.to_string());
    let mut imports = Vec::new();
    let mut seen = HashSet::new();
    for payload in Parser::new(0).parse_all(wasm) {
        match payload.map_err(invalid)? {
            Payload::ImportSection(section) => {
                for import in section.into_imports() {
                    let import = import.map_err(invalid)?;
                    let (module, name) = (import.module, import.name);
                    // The browser refuses it, so that no runtime takes it.
                    if !seen.insert((module, name)) {
                        return Err(Why::Broken(format!(
                            "the cell imports `{module}.{name}` twice"
                        )));
                    }
                    imports.push(if module == SESSION {
                        Import::Export(
                            names.get(name).ok_or_else(|| {
                                Why::Broken(format!("no cell published `{name}`"))
                            })?,
                        )
                    } else {
                        Import::Host
                    });
                }
            }
            // The imports come before the code, which can be long.
            Payload::CodeSectionStart { .. } => break,
            _ => {}
        }
    }
    Ok(imports)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread::sleep;

    /// A cell that does nothing.
    fn empty() -> Cell {
        Cell {
            wasm: wat::parse_str(r#"(module (func (export "run")))"#).expect("the text is valid"),
            publishes: Vec::new(),
        }
    }

    /// Stops the run after the first call, as a Ctrl-C between two cells does.
    #[cfg(any(feature = "native", feature = "wamr"))]
    struct StopAfterFirst<R> {
        inner: R,
        stop: fn(&R),
        calls: usize,
    }

    #[cfg(any(feature = "native", feature = "wamr"))]
    impl<R: Runtime> Runtime for StopAfterFirst<R> {
        type Instance = R::Instance;
        type Export = R::Export;

        fn start(&mut self) {
            self.inner.start();
        }

        fn instantiate(
            &mut self,
            wasm: &[u8],
            imports: &[Import<'_, Self::Export>],
        ) -> Result<Self::Instance, Why> {
            self.inner.instantiate(wasm, imports)
        }

        fn export(&mut self, instance: &Self::Instance, name: &str) -> Option<Self::Export> {
            self.inner.export(instance, name)
        }

        fn call(&mut self, func: &Self::Export) -> Result<(), Why> {
            let result = self.inner.call(func);
            self.calls += 1;
            if self.calls == 1 {
                (self.stop)(&self.inner);
            }
            result
        }
    }

    #[cfg(any(feature = "native", feature = "wamr"))]
    fn a_stop_between_two_cells_stops_the_second<R: Runtime>(inner: R, stop: fn(&R)) {
        use crate::runtime::TrapKind;
        let mut session = Session::new(StopAfterFirst {
            inner,
            stop,
            calls: 0,
        });
        let cells = [empty(), empty()];
        match session.run(&cells) {
            Ended::Stopped {
                ran: 1,
                why: Why::Trap(trap),
            } => assert_eq!(trap.kind, TrapKind::Interrupt),
            other => panic!("{other:?}"),
        }
        // The next run is another.
        assert!(matches!(session.run(&cells), Ended::Returned(_)));
    }

    #[cfg(feature = "native")]
    #[test]
    fn a_stop_between_two_cells_on_wasmtime() {
        use crate::runtime::native::{Options, Wasmtime, wasmtime_wasi::WasiCtxBuilder};
        let wasi = WasiCtxBuilder::new().build_p1();
        let runtime = Wasmtime::new(wasi, Options::default()).unwrap();
        a_stop_between_two_cells_stops_the_second(runtime, Wasmtime::stop);
    }

    #[cfg(feature = "wamr")]
    #[test]
    fn a_stop_between_two_cells_on_wamr() {
        use crate::runtime::wamr::{Options, Wamr};
        let runtime = Wamr::new(Options::inherit_stdio().unwrap()).unwrap();
        a_stop_between_two_cells_stops_the_second(runtime, Wamr::stop);
    }

    #[cfg(feature = "wamr")]
    #[test]
    fn the_language_gives_functions_to_cells_with_a_memory_each() {
        use crate::runtime::wamr::{HostFunction, Options, Wamr};
        let write = |memory: &mut [u8], output: &mut Vec<u8>, (start, size): (i32, i32)| {
            output.extend(&memory[start as usize..][..size as usize]);
            Ok(())
        };
        let write = HostFunction::new("lang", "write", write);
        let runtime = Wamr::with_host(Vec::new(), Options::default(), vec![write], |_, _| Ok(()));
        let mut session = Session::new(runtime.unwrap());
        // The second writes from its memory, and from that of the first through
        // a function.
        let cell = |text: &str, publishes: &str, more: &str| Cell {
            wasm: wat::parse_str(format!(
                r#"(module (import "lang" "write" (func $write (param i32 i32))) {more}
                    (memory (export "memory") 1) (data (i32.const 0) "{text}")
                    (func $own (export "own") (call $write (i32.const 0) (i32.const 3)))
                    (func (export "run") (call $own) (call $also)))"#
            ))
            .unwrap(),
            publishes: vec![Published {
                name: publishes.to_string(),
                export: "own".to_string(),
            }],
        };
        let first = cell("one", "first", "(func $also)");
        let second = cell("two", "second", r#"(import "repl" "first" (func $also))"#);
        for cells in [vec![first], vec![second]] {
            assert!(matches!(session.run(&cells), Ended::Returned(_)));
        }
        assert_eq!(*session.runtime_mut().state_mut(), b"onetwoone");
    }

    /// Takes long to instantiate a cell, and a little to call it.
    struct Slow;

    impl Runtime for Slow {
        type Instance = ();
        type Export = ();

        fn start(&mut self) {}

        fn instantiate(&mut self, _: &[u8], _: &[Import<'_, ()>]) -> Result<(), Why> {
            sleep(Duration::from_millis(200));
            Ok(())
        }

        fn export(&mut self, (): &(), _: &str) -> Option<()> {
            Some(())
        }

        fn call(&mut self, (): &()) -> Result<(), Why> {
            sleep(Duration::from_millis(5));
            Ok(())
        }
    }

    #[test]
    fn the_time_is_that_of_the_calls() {
        match Session::new(Slow).run(&[empty(), empty()]) {
            Ended::Returned(time) => {
                assert!(time >= Duration::from_millis(10), "{time:?}");
                assert!(time < Duration::from_millis(200), "{time:?}");
            }
            other => panic!("{other:?}"),
        }
    }
}
