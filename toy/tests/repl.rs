//! What a list of phrases that all return does not test: the inputs that fail,
//! and the prompt.
#![cfg(any(feature = "native", feature = "wamr"))]

#[path = "../../tests/common/mod.rs"]
mod common;

use std::io::Write;
use std::process::{Command, Stdio};

use common::{Engine, Output};
use srepl::runtime::{TrapKind, Why};
use srepl::shell::{Completion, Enter, Refused, Repl};
use toy::repl::{Failure, Toy};

on_each_runtime! {
    the_values_are_shown
    a_failure_defines_nothing_and_keeps_what_was_written
    a_type_of_an_input_that_failed_is_not_a_later_one
    a_type_that_took_the_name_of_another_is_another
    a_stack_overflow_ends_the_input_only
    a_frame_names_the_input_of_its_code
    a_wrong_input_does_not_run
    the_repl_answers_the_prompt
    the_prompt_reads_inputs_and_commands
}

/// What differs from a runtime to another.
trait Tested: Engine {
    /// The arguments of the binary that runs on it.
    const ARGS: &[&str];
    /// The frames of a stack overflow go up to the first call.
    const ALL_FRAMES: bool;
}

#[cfg(feature = "native")]
impl Tested for srepl::runtime::native::Wasmtime {
    const ARGS: &[&str] = &[];
    const ALL_FRAMES: bool = true;
}

#[cfg(feature = "wamr")]
impl Tested for srepl::runtime::wamr::Wamr {
    const ARGS: &[&str] = &["--wamr"];
    const ALL_FRAMES: bool = false;
}

struct Session<E: Engine> {
    toy: Toy<E>,
    output: Output,
    read: usize,
}

impl<E: Engine> Session<E> {
    fn new() -> Session<E> {
        let (runtime, output) = E::with_output();
        Session {
            toy: Toy::new(runtime).expect("the runtime runs"),
            output,
            read: 0,
        }
    }

    /// Runs an input: what it showed, and how it failed if it did.
    fn run(&mut self, input: &str) -> (String, Option<String>) {
        let result = self.toy.input(input);
        let output = self.output.text();
        let shown = output[self.read..].to_string();
        self.read = output.len();
        (shown, result.err().map(|failure| failure.to_string()))
    }

    fn shows(&mut self, input: &str, expected: &str) {
        assert_eq!(self.run(input), (expected.to_string(), None), "{input}");
    }

    fn fails(&mut self, input: &str, shown: &str, failure: &str) {
        let expected = (shown.to_string(), Some(failure.to_string()));
        assert_eq!(self.run(input), expected, "{input}");
    }
}

fn the_values_are_shown<E: Tested>() {
    let mut session = Session::<E>::new();
    session.shows("0; 1200; 3-5", "0\n1200\n-2\n");
    session.shows("0-9223372036854775807-1", "-9223372036854775808\n");
    session.shows("type A(x: Int, f: fn() -> Int); type B(a: A)", "");
    session.shows("B(A(1, || 2))", "B(A(1, <fn>))\n");
    // More than the runtime keeps before it writes.
    let zeros = vec!["0"; 200].join(", ");
    let fields: Vec<String> = (0..200).map(|i| format!("x{i}: Int")).collect();
    let nested: Vec<String> = (0..200).map(|i| format!("y{i}: L")).collect();
    session.shows(
        &format!(
            "type L({}); type M({}); let l = L({zeros})",
            fields.join(", "),
            nested.join(", ")
        ),
        "",
    );
    let line = format!("L({zeros})");
    let lines = vec![line.as_str(); 200].join(", ");
    let ls = vec!["l"; 200].join(", ");
    session.shows(&format!("M({ls})"), &format!("M({lines})\n"));
}

fn a_failure_defines_nothing_and_keeps_what_was_written<E: Tested>() {
    let mut session = Session::<E>::new();
    session.shows(
        "var x = 1; let y = 1; def f() -> Int = 1; fn g() -> Int = f()",
        "",
    );
    session.fails(
        "x = 2; let y = 2; let z = 2; def f() -> Int = 2; x; fail; x = 3",
        "2\n",
        "failed",
    );
    session.shows("x; y; g()", "2\n1\n2\n");
    session.fails("z", "", "error: there is no `z`");
}

fn a_type_of_an_input_that_failed_is_not_a_later_one<E: Tested>() {
    let mut session = Session::<E>::new();
    session.shows("type A(); var a = A()", "");
    session.fails("type B < A(n: Int); a = B(5); fail", "", "failed");
    // The same structure, and another type.
    session.shows("type B < A(n: Int); a is B; a; B(6) is B", "0\nB(5)\n1\n");
}

fn a_type_that_took_the_name_of_another_is_another<E: Tested>() {
    let mut session = Session::<E>::new();
    session.shows(
        "type A(n: Int); fn old(a: A) -> Int = a.n; let a = A(1)",
        "",
    );
    session.shows("type A(n: Int); a is A; old(a)", "0\n1\n");
    session.fails("old(A(1))", "", "error: `A(1)` is of type A, not A");
}

fn a_stack_overflow_ends_the_input_only<E: Tested>() {
    let mut session = Session::<E>::new();
    session.fails("def f() -> Int = 1 + f(); 1; f()", "1\n", "stack overflow");
    session.shows("2", "2\n");
}

fn a_frame_names_the_input_of_its_code<E: Tested>() {
    let mut session = Session::<E>::new();
    session.shows("def f(n: Int) -> Int = n", "");
    session.shows("fn g() -> Int = f(1)", "");
    session.shows("def f(n: Int) -> Int = f(n) + 1", "");
    let Err(Failure::Stopped(Why::Trap(trap))) = session.toy.input("g()") else {
        panic!("it did not trap");
    };
    assert_eq!(trap.kind, TrapKind::StackOverflow);
    let innermost = &trap.frames[0];
    assert_eq!(innermost.module.as_deref(), Some("input 3"));
    assert_eq!(innermost.func.as_deref(), Some("f"));
    if !E::ALL_FRAMES {
        return;
    }
    let mut calls: Vec<_> = trap
        .frames
        .iter()
        .rev()
        .map(|f| (f.module.as_deref(), f.func.as_deref()))
        .collect();
    calls.truncate(3);
    assert_eq!(
        calls,
        [
            (Some("input 4"), Some("run")),
            (Some("input 2"), Some("g")),
            (Some("input 3"), Some("f"))
        ]
    );
}

fn a_wrong_input_does_not_run<E: Tested>() {
    let mut session = Session::<E>::new();
    session.shows(
        "type A(n: Int); type B < A(); let y = 1; def f(n: Int) -> Int = n",
        "",
    );
    for (input, message) in [
        ("x", "there is no `x`"),
        ("y = 2", "`y` is not a var"),
        ("y(1)", "`y` is not a function"),
        ("f(A(1))", "`A(1)` is of type A, not Int"),
        ("f()", "0 values for 1"),
        ("def f() -> Int = 1", "`f` has the type fn(Int) -> Int"),
        ("A(1).m", "`A(1)` has no field `m`"),
        ("1 is A", "`1` is not a record"),
        ("C(1)", "there is no type `C`"),
        ("type C < A(n: Int)", "`n` is there twice"),
        ("fn g(a: Int, a: Int) -> Int = 1", "`a` is there twice"),
        ("fn g(a: A) -> B = a", "`a` is of type A, not B"),
    ] {
        session.fails(&format!("1; {input}"), "", &format!("error: {message}"));
    }
}

fn the_repl_answers_the_prompt<E: Tested>() {
    let mut session = Session::<E>::new();
    session.shows(
        "type Apple(); let apple = 1; fn at(a: Apple) -> Int = 1",
        "",
    );
    let toy = &mut session.toy;
    assert_eq!(toy.type_of("at"), Ok("fn(Apple) -> Int".to_string()));
    assert_eq!(toy.type_of("at("), Err(Refused));
    assert_eq!(toy.enter("at(1", 4), Enter::Open(2));
    assert_eq!(toy.enter("at(1", 0), Enter::Open(0));
    assert_eq!(toy.enter("at(1)", 5), Enter::Run);
    let candidates = |start, names: &[&str]| Completion::Candidates {
        start,
        names: names.iter().map(|n| n.to_string()).collect(),
    };
    assert_eq!(toy.complete("1+a", 3), candidates(2, &["apple", "at"]));
    assert_eq!(toy.complete("A", 1), candidates(0, &["Apple"]));
    assert_eq!(toy.complete("éf", 3), candidates(2, &["fail", "fn"]));
    assert_eq!(toy.complete("1+", 2), Completion::Nothing);
    assert_eq!(toy.complete("zz", 2), Completion::Nothing);
}

/// Runs the binary: its streams, and its exit code.
fn prompt<E: Tested>(input: &str) -> (String, String, Option<i32>) {
    let mut toy = Command::new(env!("CARGO_BIN_EXE_toy"))
        .args(E::ARGS)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the binary starts");
    toy.stdin
        .take()
        .expect("stdin is a pipe")
        .write_all(input.as_bytes())
        .expect("the binary reads");
    let output = toy.wait_with_output().expect("the binary ends");
    (
        String::from_utf8(output.stdout).expect("text"),
        String::from_utf8(output.stderr).expect("text"),
        output.status.code(),
    )
}

fn the_prompt_reads_inputs_and_commands<E: Tested>() {
    let (out, err, code) = prompt::<E>("let x = (1 +\n2)\nx\n\n:type x\nfail\n:typ\n:quit\n3\n");
    assert_eq!(out, "3\nInt\n");
    assert_eq!(
        err,
        "failed\nUnknown command :typ. Type :help to see the commands.\n"
    );
    assert_eq!(code, Some(0));
    let (out, ..) = prompt::<E>(":time 7\n");
    assert!(out.starts_with("7\nTime: "), "{out}");
    let (out, err, _) = prompt::<E>("1\n(2");
    assert_eq!(out, "1\n");
    assert_eq!(err, "error: expected `)`, found the end\n");
}

/// The calls are on the main thread of the binary, whose stack is not that of
/// the threads of the other tests.
fn cells_call_each_other_400_deep<E: Tested>() {
    let mut input = "def f0(x: Int) -> Int = x + 1\n".to_string();
    for i in 1..400 {
        let before = i - 1;
        input += &format!("def f{i}(x: Int) -> Int = f{before}(x) + 1\n");
    }
    let (out, err, _) = prompt::<E>(&(input + "f399(0)\n"));
    assert_eq!((out.as_str(), err.as_str()), ("400\n", ""));
}

#[cfg(feature = "native")]
#[test]
fn cells_call_each_other_400_deep_on_wasmtime() {
    cells_call_each_other_400_deep::<srepl::runtime::native::Wasmtime>();
}

// A known failure on musl: WAMR takes 128 KiB for the stack of the main thread.
// When it passes, this test fails, and goes to `on_each_runtime`. It passes on
// aarch64 under qemu, which maps the whole stack at the start.
#[cfg(feature = "wamr")]
#[test]
#[cfg_attr(
    all(target_arch = "x86_64", target_env = "musl"),
    should_panic(expected = "stack overflow")
)]
fn cells_call_each_other_400_deep_on_wamr() {
    cells_call_each_other_400_deep::<srepl::runtime::wamr::Wamr>();
}

#[test]
fn an_argument_that_is_not_there_is_refused() {
    let toy = Command::new(env!("CARGO_BIN_EXE_toy")).arg("--x").output();
    let output = toy.expect("the binary starts");
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("--x"));
}
