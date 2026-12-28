//! An engine whose inputs are the cells themselves, in the text format, for what
//! the cells of the toy do not do. `toy/web/cells_test.ts` drives it.
//!
//! The first line of an input names what its cell publishes, as `;; a b`.

use std::time::Duration;

use srepl::page::{Config, Page};
use srepl::runtime::host::{Host, Memory, frames};
use srepl::runtime::{Frame, Why};
use srepl::session::{Cell, Ended, Published, Session};
use srepl::shell::{Arg, Command, Completion, Enter, Outcome, Refused, Repl, Shell};

srepl::cell_functions! {
    /// What the cells import besides what every host gives.
    static FUNCTIONS;
    "lang" "upper" => fn lang_upper(address: i32, len: i32) -> i32 = upper;
    "lang" "print" => fn lang_print(number: i32) = print;
    "lang" "mix" => fn lang_mix(a: i64, b: f32, c: f64) -> f64 = mix;
    "lang" "stack" => fn lang_stack() -> i32 = stack;
    "lang" "work" => fn lang_work(depth: i32) -> i32 = work;
    "lang" "trace" => fn lang_trace() = trace;
    "lang" "panic" => fn lang_panic() = panic;
    "lang" "nest" => fn lang_nest() = nest;
}

/// Makes the text uppercase in its place, and answers 1, or 0 if it is not in the
/// memory.
fn upper(memory: &Memory, address: i32, len: i32) -> i32 {
    let (address, len) = (address as u32, len as u32);
    let written = memory
        .read(address, len)
        .and_then(|text| memory.write(address, &text.to_ascii_uppercase()));
    i32::from(written.is_some())
}

fn print(_: &Memory, number: i32) {
    println!("{number}");
}

fn mix(_: &Memory, a: i64, b: f32, c: f64) -> f64 {
    a as f64 + f64::from(b) + c
}

/// Where the stack of the engine is in its memory.
fn stack(_: &Memory) -> i32 {
    let local = 0u8;
    std::ptr::from_ref(std::hint::black_box(&local)) as i32
}

/// Uses the stack: `depth` calls inside each other, or with no end if it is
/// negative.
fn work(_: &Memory, depth: i32) -> i32 {
    fn call(depth: i32) -> i32 {
        match std::hint::black_box(depth) {
            0 => 0,
            depth => 1 + call(depth - 1),
        }
    }
    call(depth)
}

/// Shows the first frames of the last trap.
fn trace(_: &Memory) {
    let frames = frames();
    print!("{}\n{}", frames.len(), show(&frames[..1]));
}

fn panic(_: &Memory) {
    panic!("as the cell asked");
}

fn nest(_: &Memory) {
    let cell = cell(r#"(module (func (export "run")))"#).expect("the cell is valid");
    Session::new(Host::default()).run(&[cell]);
}

struct Cells(Session<Host>);

/// The cell that `input` writes.
fn cell(input: &str) -> Result<Cell, wat::Error> {
    let names = input
        .lines()
        .next()
        .and_then(|line| line.strip_prefix(";;"));
    Ok(Cell {
        wasm: wat::parse_str(input)?,
        publishes: names
            .unwrap_or_default()
            .split_whitespace()
            .map(|name| Published {
                name: name.to_string(),
                export: name.to_string(),
            })
            .collect(),
    })
}

/// A line for each frame: the module, the function, the index and the offset.
fn show(frames: &[Frame]) -> String {
    let line = |frame: &Frame| {
        let Frame {
            module,
            func,
            index,
            offset,
        } = frame;
        format!("{module:?} {func:?} {index:?} {offset:?}\n")
    };
    frames.iter().map(line).collect()
}

impl Repl for Cells {
    fn run(&mut self, input: &str) -> Outcome {
        let cell = match cell(input) {
            Ok(cell) => cell,
            Err(error) => {
                eprintln!("{error}");
                return Outcome::Failed;
            }
        };
        match self.0.run(&[cell]) {
            Ended::Returned(elapsed) => Outcome::Ran(elapsed),
            Ended::Stopped { why, .. } => {
                match why {
                    Why::Trap(trap) => eprint!("{:?}\n{}", trap.kind, show(&trap.frames)),
                    why => eprintln!("{why}"),
                }
                Outcome::Failed
            }
        }
    }

    fn type_of(&mut self, _: &str) -> Result<String, Refused> {
        Err(Refused)
    }

    fn enter(&mut self, _: &str, _: usize) -> Enter {
        Enter::Run
    }

    fn complete(&mut self, _: &str, _: usize) -> Completion {
        Completion::Nothing
    }
}

struct CellsPage(Shell<Cells>);

impl Page for CellsPage {
    type Repl = Cells;

    fn open(_: &str, _: Config<'_>) -> Option<CellsPage> {
        let mut shell = Shell::new(Cells(Session::new(Host::new(FUNCTIONS))));
        shell.add(Command {
            name: ":word",
            arg: Arg::None,
            help: "Show a text that does not end its line",
            action: Box::new(|_, _, out| {
                *out += "word";
                Ok(Outcome::Ran(Duration::ZERO))
            }),
        });
        Some(CellsPage(shell))
    }

    fn shell(&mut self) -> &mut Shell<Cells> {
        &mut self.0
    }

    fn format(code: &str) -> Option<String> {
        Some(code.to_string())
    }
}

srepl::page!(CellsPage);
