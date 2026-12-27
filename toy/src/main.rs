//! The prompt of the toy language: it reads inputs from stdin, a line each, or
//! more while a parenthesis is open.

use std::error::Error;
use std::io::{self, BufRead};
use std::process::ExitCode;

use srepl::runtime::Runtime;
use srepl::shell::{Enter, Shell, Status, time};
use toy::repl::Toy;

#[cfg(feature = "native")]
fn runtime() -> Result<impl Runtime, Box<dyn Error>> {
    use srepl::runtime::native::{Options, Wasmtime};
    let wasi = srepl::runtime::native::wasmtime_wasi::WasiCtxBuilder::new()
        .inherit_stdio()
        .build_p1();
    let runtime = Wasmtime::new(wasi, Options::default())?;
    runtime.stop_on_ctrl_c();
    Ok(runtime)
}

#[cfg(not(feature = "native"))]
fn runtime() -> Result<impl Runtime, Box<dyn Error>> {
    Ok(srepl::runtime::host::Host)
}

fn main() -> Result<ExitCode, Box<dyn Error>> {
    let mut shell = Shell::new(Toy::new(runtime()?)?);
    shell.add(time());
    let mut input = String::new();
    let mut lines = io::stdin().lock().lines();
    loop {
        let line = lines.next().transpose()?;
        let last = line.is_none();
        input += &line.unwrap_or_default();
        // The end of stdin ends an input that waits for more.
        if !last && shell.enter(&input, input.len()) != Enter::Run {
            input.push('\n');
            continue;
        }
        let status = shell.run(&input, &mut io::stdout(), &mut io::stderr())?;
        if let Status::Quit(code) = status {
            return Ok(ExitCode::from(u8::try_from(code)?));
        }
        if last {
            return Ok(ExitCode::SUCCESS);
        }
        input.clear();
    }
}
