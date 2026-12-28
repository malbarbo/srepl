//! An engine whose inputs are the cells themselves, in the text format, for what
//! the cells of the toy do not do. `toy/web/cells_test.ts` drives it.
//!
//! The first line of an input names what its cell publishes, as `;; a b`.

use srepl::page::{Config, Page};
use srepl::runtime::host::Host;
use srepl::runtime::{Frame, Why};
use srepl::session::{Cell, Ended, Published, Session};
use srepl::shell::{Completion, Enter, Outcome, Refused, Repl, Shell};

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
        Some(CellsPage(Shell::new(Cells(Session::new(Host)))))
    }

    fn shell(&mut self) -> &mut Shell<Cells> {
        &mut self.0
    }

    fn format(code: &str) -> Option<String> {
        Some(code.to_string())
    }
}

srepl::page!(CellsPage);
