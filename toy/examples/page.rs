//! The toy as an engine that a page loads, which `toy/web/exports_test.ts`
//! drives.

use srepl::page::{Config, Coverage, Fonts, Page, Version};
use srepl::runtime::host::Host;
use srepl::shell::{Shell, time};
use toy::repl::Toy;
use toy::syntax::open_parentheses;

struct ToyPage {
    shell: Shell<Toy<Host>>,
    coverage: Option<String>,
}

impl Page for ToyPage {
    type Repl = Toy<Host>;

    fn init() {
        std::panic::set_hook(Box::new(|info| eprintln!("the toy broke: {info}")));
    }

    fn open(code: &str, config: Config<'_>) -> Option<ToyPage> {
        let mut toy = Toy::new(Host::default()).expect("the host runs the first cell");
        let has_code = !code.trim().is_empty();
        if has_code && let Err(failure) = toy.input(code) {
            eprintln!("{failure}");
            return None;
        }
        let mut shell = Shell::new(toy);
        shell.add(time());
        // A program that loads ran whole.
        let measured = has_code && config.get("coverage") == Some("true");
        Some(ToyPage {
            shell,
            coverage: measured.then(String::new),
        })
    }

    fn shell(&mut self) -> &mut Shell<Toy<Host>> {
        &mut self.shell
    }

    /// Removes the spaces around the code. It lets a NUL through, which the page
    /// can not read.
    fn format(code: &str) -> Option<String> {
        if open_parentheses(code) > 0 {
            eprintln!("error: a parenthesis is open");
            return None;
        }
        Some(format!("{}\n", code.trim()))
    }
}

impl Version for ToyPage {
    fn version() -> String {
        format!("toy {}", env!("CARGO_PKG_VERSION"))
    }
}

impl Coverage for ToyPage {
    fn coverage(&self) -> Option<String> {
        self.coverage.clone()
    }
}

impl Fonts for ToyPage {
    /// One face with no bytes, as the toy draws nothing.
    fn face(i: u32) -> Option<&'static [u32; 6]> {
        static FACE: [u32; 6] = [0, 0, 0, 0, 700, 1];
        (i == 0).then_some(&FACE)
    }
}

srepl::page!(ToyPage: version, repl_ready, repl_complete, repl_coverage, font_face);
