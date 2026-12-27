//! The session on each runtime, with cells written by hand.

use crate::{Tested, on_each_runtime};
use srepl::runtime::{TrapKind, Why};
use srepl::session::{Cell, Ended, Published, Session};

on_each_runtime! {
    the_last_export_of_a_name_wins
    a_name_of_the_session_is_not_that_of_the_export
    a_cell_that_fails_publishes_nothing
    what_a_cell_wrote_before_it_failed_stays
    an_exit_gives_its_code
    the_objects_and_the_functions_pass_from_a_cell_to_another
    two_cells_write_through_one_memory
    a_bug_of_the_compiler_is_named_before_the_cell_runs
}

/// A cell that publishes each export of `publishes` under its own name.
fn cell(publishes: &[&str], wat: &str) -> Cell {
    Cell {
        wasm: wat::parse_str(wat).unwrap(),
        publishes: publishes
            .iter()
            .map(|name| Published {
                name: name.to_string(),
                export: name.to_string(),
            })
            .collect(),
    }
}

/// A cell that publishes the constant `x`.
fn x(value: i32) -> Cell {
    cell(
        &["x"],
        &format!(r#"(module (global (export "x") i32 (i32.const {value})) (func (export "run")))"#),
    )
}

/// A cell that traps unless `x` is `value`.
fn expect_x(value: i32) -> Cell {
    cell(
        &[],
        &format!(
            r#"(module (import "repl" "x" (global $x i32))
                (func (export "run")
                    (if (i32.ne (global.get $x) (i32.const {value})) (then unreachable))))"#
        ),
    )
}

fn session<E: Tested>() -> Session<E> {
    Session::new(E::with_output().0)
}

fn returned(ended: Ended) {
    assert!(matches!(ended, Ended::Returned(_)), "{ended:?}");
}

fn trapped(ended: Ended, after: usize, expected: TrapKind) {
    match ended {
        Ended::Stopped {
            ran,
            why: Why::Trap(trap),
        } => assert_eq!((ran, trap.kind), (after, expected)),
        other => panic!("not a trap: {other:?}"),
    }
}

fn broken(ended: Ended) -> String {
    match ended {
        Ended::Stopped {
            ran: 0,
            why: why @ (Why::Broken(_) | Why::NoImport { .. }),
        } => why.to_string(),
        other => panic!("not broken: {other:?}"),
    }
}

fn the_last_export_of_a_name_wins<E: Tested>() {
    let mut session = session::<E>();
    let keeps_x = cell(
        &["old"],
        r#"(module (import "repl" "x" (global $x i32))
            (func (export "old") (result i32) (global.get $x))
            (func (export "run")))"#,
    );
    returned(session.run(&[]));
    returned(session.run(&[x(1), expect_x(1), keeps_x]));
    returned(session.run(&[x(2), expect_x(2)]));
    trapped(session.run(&[expect_x(1)]), 0, TrapKind::Unreachable);
    // What was linked before keeps the old one.
    returned(session.run(&[cell(
        &[],
        r#"(module (import "repl" "old" (func $old (result i32)))
            (func (export "run")
                (if (i32.ne (call $old) (i32.const 1)) (then unreachable))))"#,
    )]));
}

fn a_name_of_the_session_is_not_that_of_the_export<E: Tested>() {
    let mut session = session::<E>();
    let mut renamed = x(5);
    renamed.publishes.push(Published {
        name: "any text: x'".to_string(),
        export: "x".to_string(),
    });
    let uses = cell(
        &[],
        r#"(module (import "repl" "any text: x'" (global $x i32))
            (func (export "run")
                (if (i32.ne (global.get $x) (i32.const 5)) (then unreachable))))"#,
    );
    returned(session.run(&[renamed, uses]));
}

fn a_cell_that_fails_publishes_nothing<E: Tested>() {
    let failing = |code: &str| {
        cell(
            &["x"],
            &format!(
                r#"(module
                    (import "wasi_snapshot_preview1" "proc_exit" (func $exit (param i32)))
                    (memory (export "memory") 1) (tag $e)
                    (global (export "x") i32 (i32.const 2))
                    (func (export "run") {code}))"#
            ),
        )
    };
    for code in ["unreachable", "(throw $e)", "(call $exit (i32.const 3))"] {
        let mut session = session::<E>();
        returned(session.run(&[x(1)]));
        let ended = session.run(&[x(4), failing(code), x(3)]);
        assert!(
            matches!(ended, Ended::Stopped { ran: 1, .. }),
            "{code}: {ended:?}"
        );
        returned(session.run(&[expect_x(4)]));
    }
}

fn what_a_cell_wrote_before_it_failed_stays<E: Tested>() {
    let mut session = session::<E>();
    let global = cell(
        &["g"],
        r#"(module (global (export "g") (mut i32) (i32.const 0)) (func (export "run")))"#,
    );
    let writes = cell(
        &[],
        r#"(module (import "repl" "g" (global $g (mut i32)))
            (func (export "run") (global.set $g (i32.const 7)) unreachable))"#,
    );
    let reads = cell(
        &[],
        r#"(module (import "repl" "g" (global $g (mut i32)))
            (func (export "run")
                (if (i32.ne (global.get $g) (i32.const 7)) (then unreachable))))"#,
    );
    trapped(session.run(&[global, writes]), 1, TrapKind::Unreachable);
    returned(session.run(&[reads]));
}

fn an_exit_gives_its_code<E: Tested>() {
    let exit = cell(
        &[],
        r#"(module
            (import "wasi_snapshot_preview1" "proc_exit" (func $exit (param i32)))
            (memory (export "memory") 1)
            (func (export "run") (call $exit (i32.const 3))))"#,
    );
    assert_eq!(
        session::<E>().run(&[exit]),
        Ended::Stopped {
            ran: 0,
            why: Why::Exit(3)
        }
    );
}

fn the_objects_and_the_functions_pass_from_a_cell_to_another<E: Tested>() {
    let types = "(rec (type $point (sub (struct (field i32)))))
                 (rec (type $get (func (param (ref $point)) (result i32))))";
    let first = cell(
        &["get", "p"],
        &format!(
            r#"(module {types}
                (global $p (export "p") (mut (ref null $point)) (ref.null $point))
                (func (export "get") (type $get) (struct.get $point 0 (local.get 0)))
                (func (export "run") (global.set $p (struct.new $point (i32.const 7)))))"#
        ),
    );
    // The object is of a type that the first cell does not know.
    let second = cell(
        &[],
        &format!(
            r#"(module {types}
                (rec (type $point3 (sub $point (struct (field i32) (field i32)))))
                (import "repl" "p" (global $p (mut (ref null $point))))
                (import "repl" "get" (func $get (type $get)))
                (func (export "run")
                    (if (i32.ne (call $get (ref.as_non_null (global.get $p))) (i32.const 7))
                        (then unreachable))
                    (global.set $p (struct.new $point3 (i32.const 8) (i32.const 9)))
                    (if (i32.ne (call $get (ref.as_non_null (global.get $p))) (i32.const 8))
                        (then unreachable))))"#
        ),
    );
    returned(session::<E>().run(&[first, second]));
}

fn two_cells_write_through_one_memory<E: Tested>() {
    // `print` writes the bytes from 100 up to the length at 4.
    let first = cell(
        &["memory", "print"],
        r#"(module
            (import "wasi_snapshot_preview1" "fd_write"
                (func $write (param i32 i32 i32 i32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 0) "\64\00\00\00\03\00\00\00")
            (data (i32.const 100) "one")
            (func $print (export "print")
                (if (call $write (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 16))
                    (then unreachable)))
            (func (export "run") (call $print)))"#,
    );
    let through_the_first = cell(
        &[],
        r#"(module
            (import "repl" "memory" (memory 1))
            (import "repl" "print" (func $print))
            (data (i32.const 100) "two")
            (func (export "run") (call $print)))"#,
    );
    let by_itself = cell(
        &[],
        r#"(module
            (import "repl" "memory" (memory $m 1))
            (import "wasi_snapshot_preview1" "fd_write"
                (func $write (param i32 i32 i32 i32) (result i32)))
            (export "memory" (memory $m))
            (func (export "run")
                (i32.store8 (i32.const 100) (i32.const 0x54))
                (if (call $write (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 16))
                    (then unreachable))))"#,
    );
    let (runtime, output) = E::with_output();
    returned(Session::new(runtime).run(&[first, through_the_first, by_itself]));
    assert_eq!(output.text(), "onetwoTwo");
}

fn a_bug_of_the_compiler_is_named_before_the_cell_runs<E: Tested>() {
    let mut session = session::<E>();
    returned(session.run(&[x(1)]));
    // Each would trap if it ran.
    for (publishes, module, expected) in [
        (
            &[][..],
            r#"(import "repl" "nothing" (func)) (func (export "run") unreachable)"#,
            "no cell published `nothing`",
        ),
        (
            &[],
            r#"(import "repl" "x" (global i64)) (func (export "run") unreachable)"#,
            E::IMPORT,
        ),
        (
            &[],
            r#"(import "env" "nothing" (func)) (func (export "run") unreachable)"#,
            "the host has no `env.nothing`",
        ),
        (
            &[],
            r#"(import "repl" "x" (global i32)) (import "repl" "x" (global i32))
               (func (export "run") unreachable)"#,
            "imports `repl.x` twice",
        ),
        (
            &["y"],
            r#"(func (export "run") unreachable)"#,
            "does not export `y`",
        ),
        (&[], "", "does not export `run`"),
        (
            &[],
            r#"(func (export "run") (result i32) unreachable)"#,
            E::WRONG_RUN,
        ),
    ] {
        let message = broken(session.run(&[cell(publishes, &format!("(module {module})"))]));
        assert!(message.contains(expected), "{module}: {message}");
    }
    let mut bytes = x(1);
    bytes.wasm.truncate(12);
    assert!(broken(session.run(&[bytes])).contains("unexpected end"));
    returned(session.run(&[expect_x(1)]));
}
