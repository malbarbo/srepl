//! The memory of the process is what this test looks at, so it has a binary of
//! its own.
#![cfg(feature = "swasm")]

mod common;

use common::Engine;
use srepl::runtime::swasm::Swasm;
use srepl::session::{Cell, Ended, Session};

/// Runs a session whose cells return, trap, do not start and do not link.
fn session() {
    let (runtime, output) = Swasm::with_output();
    let mut session = Session::new(runtime);
    for module in [
        r#"(type $t (struct (field i64))) (global $g (mut (ref null $t)) (ref.null $t))
           (func (export "run") (global.set $g (struct.new $t (i64.const 1))))"#,
        r#"(func (export "run") unreachable)"#,
        r#"(func $f unreachable) (start $f) (func (export "run"))"#,
        r#"(import "env" "check_interrupt" (func)) (func (export "run"))"#,
        r#"(func (export "run") (drop (i32.const 1)))"#,
    ] {
        let wasm = wat::parse_str(format!("(module {module})")).unwrap();
        for _ in 0..4 {
            let cell = Cell {
                wasm: wasm.clone(),
                publishes: Vec::new(),
            };
            let ended = session.run(&[cell]);
            let returns = !module.contains("unreachable") && !module.contains("env");
            assert_eq!(matches!(ended, Ended::Returned(_)), returns, "{ended:?}");
        }
    }
    assert_eq!(output.text(), "");
}

/// The memory of the process, in KiB.
fn resident() -> usize {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = status.lines().find_map(|l| l.strip_prefix("VmRSS:"));
    let kib = line.and_then(|l| l.split_whitespace().next()).unwrap();
    kib.parse().unwrap()
}

#[test]
fn the_memory_of_a_session_goes_with_it() {
    for _ in 0..100 {
        session();
    }
    let before = resident();
    for _ in 0..400 {
        session();
    }
    let grown = resident().saturating_sub(before);
    println!("{grown} KiB more, of {before}");
    // Less than a KiB for each.
    assert!(grown < 400, "{grown} KiB more, of {before}");
}
