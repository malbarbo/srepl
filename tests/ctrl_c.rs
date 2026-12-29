//! A Ctrl-C reaches the process, so this test has a binary of its own.
#![cfg(all(unix, any(feature = "wasmtime", feature = "swasm")))]

mod common;

use std::process::Command;
use std::thread;
use std::time::Duration;

use common::Engine;
use srepl::runtime::{Import, TrapKind, Why};

/// Writes a byte and never ends.
const LOOP: &str = r#"(module
    (import "wasi_snapshot_preview1" "fd_write"
        (func $write (param i32 i32 i32 i32) (result i32)))
    (import "env" "check_interrupt" (func $check (result i32)))
    (memory (export "memory") 1)
    (data (i32.const 0) "\08\00\00\00\01\00\00\00.")
    (func (export "run")
        (drop (call $write (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 16)))
        (loop $l (if (call $check) (then unreachable)) (br $l))))"#;

/// Runs a loop on the last of two runtimes that asked for the Ctrl-C.
fn stops_the_last<E: Engine>(stop_on_ctrl_c: fn(&E)) {
    let (first, _) = E::with_output();
    stop_on_ctrl_c(&first);
    let (mut runtime, output) = E::with_output();
    stop_on_ctrl_c(&runtime);
    let wasm = wat::parse_str(LOOP).unwrap();
    let imports = [Import::Host, Import::Host];

    // Twice, since a handler can be good for one signal only.
    for times in 1..=2 {
        runtime.start();
        let instance = runtime.instantiate(&wasm, &imports).unwrap();
        let run = runtime.export(&instance, "run").unwrap();
        thread::scope(|scope| {
            scope.spawn(|| {
                while output.text().len() < times {
                    thread::sleep(Duration::from_millis(1));
                }
                let sent = Command::new("sh")
                    .args(["-c", "kill -INT $0", &std::process::id().to_string()])
                    .status();
                assert!(sent.unwrap().success());
            });
            match runtime.call(&run) {
                Err(Why::Trap(trap)) => assert_eq!(trap.kind, TrapKind::Interrupt),
                other => panic!("{other:?}"),
            }
        });
    }
}

/// One test, since the process has one handler. A runtime of each kind takes the
/// Ctrl-C from one of the other.
#[test]
fn a_ctrl_c_stops_the_last_runtime_that_asked_for_it() {
    for _ in 0..2 {
        #[cfg(feature = "wasmtime")]
        stops_the_last(srepl::runtime::wasmtime::Wasmtime::stop_on_ctrl_c);
        #[cfg(feature = "swasm")]
        stops_the_last(srepl::runtime::swasm::Swasm::stop_on_ctrl_c);
    }
}
