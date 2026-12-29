//! The prompt of the toy language: it reads inputs from stdin, a line each, or
//! more while a parenthesis is open.
//!
//! `--swasm` runs the cells on swasm, in a build that has another runtime too.

use std::error::Error;
use std::io::{self, BufRead};
use std::process::ExitCode;

use srepl::runtime::Runtime;
use srepl::shell::{Enter, Shell, Status, time};
use toy::repl::Toy;

#[cfg(feature = "wasmtime")]
fn wasmtime() -> Result<impl Runtime, Box<dyn Error>> {
    use srepl::runtime::wasmtime::{Options, Wasmtime};
    let wasi = srepl::runtime::wasmtime::wasmtime_wasi::WasiCtxBuilder::new()
        .inherit_stdio()
        .build_p1();
    let runtime = Wasmtime::new(wasi, Options::default())?;
    runtime.stop_on_ctrl_c();
    Ok(runtime)
}

#[cfg(feature = "swasm")]
fn swasm() -> Result<impl Runtime, Box<dyn Error>> {
    use srepl::runtime::swasm::{Options, Swasm};
    let runtime = Swasm::new(Options::inherit_stdio()?)?;
    runtime.stop_on_ctrl_c();
    Ok(runtime)
}

fn main() -> Result<ExitCode, Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        #[cfg(feature = "wasmtime")]
        [] => repl(wasmtime()?),
        #[cfg(all(feature = "swasm", not(feature = "wasmtime")))]
        [] => repl(swasm()?),
        #[cfg(feature = "swasm")]
        ["--swasm"] => repl(swasm()?),
        #[cfg(target_family = "wasm")]
        [] => repl(srepl::runtime::host::Host::default()),
        _ => Err(format!("this build of the toy does not take {args:?}").into()),
    }
}

/// Reads the inputs and runs them on `runtime`.
fn repl(runtime: impl Runtime) -> Result<ExitCode, Box<dyn Error>> {
    let mut shell = Shell::new(Toy::new(runtime)?);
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
