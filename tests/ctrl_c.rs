//! A Ctrl-C reaches the process, so this test has a binary of its own.
#![cfg(all(unix, feature = "native"))]

use std::process::Command;
use std::thread;
use std::time::Duration;

use srepl::runtime::native::{Options, Wasmtime};
use srepl::runtime::{Import, Runtime, TrapKind, Why};
use wasmtime_wasi::WasiCtxBuilder;
use wasmtime_wasi::p2::pipe::MemoryOutputPipe;

/// Writes a byte and never ends.
const LOOP: &str = r#"(module
    (import "wasi_snapshot_preview1" "fd_write"
        (func $write (param i32 i32 i32 i32) (result i32)))
    (memory (export "memory") 1)
    (data (i32.const 0) "\08\00\00\00\01\00\00\00.")
    (func (export "run")
        (drop (call $write (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 16)))
        (loop $l (br $l))))"#;

#[test]
fn a_ctrl_c_stops_the_last_runtime_that_asked_for_it() {
    let output = MemoryOutputPipe::new(1024);
    let wasi = || WasiCtxBuilder::new().stdout(output.clone()).build_p1();
    let first = Wasmtime::new(wasi(), Options::default()).unwrap();
    first.stop_on_ctrl_c();
    let mut runtime = Wasmtime::new(wasi(), Options::default()).unwrap();
    runtime.stop_on_ctrl_c();
    let wasm = wat::parse_str(LOOP).unwrap();

    // Twice, since a handler can be good for one signal only.
    for times in 1..=2 {
        let output = output.clone();
        let user = thread::spawn(move || {
            while output.contents().len() < times {
                thread::sleep(Duration::from_millis(1));
            }
            let sent = Command::new("sh")
                .args(["-c", "kill -INT $0", &std::process::id().to_string()])
                .status();
            assert!(sent.unwrap().success());
        });
        runtime.start();
        let instance = runtime.instantiate(&wasm, &[Import::Host]).unwrap();
        let run = runtime.export(&instance, "run").unwrap();
        match runtime.call(&run) {
            Err(Why::Trap(trap)) => assert_eq!(trap.kind, TrapKind::Interrupt),
            other => panic!("{other:?}"),
        }
        user.join().unwrap();
    }
}
