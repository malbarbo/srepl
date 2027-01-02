//! What a session asks of a runtime, on each one, with modules written by hand.

use crate::{Tested, on_each_runtime};
use srepl::runtime::{Import, Runtime, Trap, TrapKind, Why};
use wasmparser::{Operator, Parser, Payload};

on_each_runtime! {
    an_exception_of_a_cell_is_caught_in_another
    a_null_global_starts_in_the_first_module
    what_stops_a_start_function_is_not_a_broken_module
    a_trap_says_its_kind
    an_exit_gives_its_code
    wasm_try_goes_on_after_a_stack_overflow
    wasm_try_passes_the_value
    wasm_try_stops_at_nothing_else
    an_import_that_the_host_lacks_is_named
    an_import_of_another_type_is_named
    a_module_that_is_not_valid_is_broken
    a_run_of_another_type_is_broken
    a_type_is_the_same_in_every_cell
    two_groups_of_types_are_not_the_same
    an_import_can_be_exported_again
    a_recursion_between_two_cells_ends
    a_function_of_a_cell_that_did_not_start_can_be_called
    a_function_of_a_cell_that_trapped_can_be_called
    an_exit_can_be_of_an_earlier_cell
    wasm_try_can_be_inside_another
    a_trap_inside_wasm_try_has_all_its_frames
    each_call_of_a_trap_has_its_offset
    two_cells_can_tail_call_each_other_for_long
    a_function_under_a_supertype_keeps_its_type
    wasm_try_takes_one_type_of_function
    an_export_lives_after_its_instance_is_dropped
    two_runtimes_run_in_two_threads
    a_name_of_an_export_means_nothing
    a_memory_has_the_size_that_its_cell_declares
    a_constant_expression_can_compute
}

fn runtime<E: Tested>() -> E {
    let mut runtime = E::with_output().0;
    runtime.start();
    runtime
}

/// Instantiates `wat`. Its imports of `repl` are `exports`, in their order, and
/// the others are of the host.
fn link<R: Runtime>(
    runtime: &mut R,
    wat: &str,
    exports: &[&R::Export],
) -> Result<R::Instance, Why> {
    let wasm = wat::parse_str(wat).unwrap();
    let mut exports = exports.iter();
    let mut imports = Vec::new();
    for payload in Parser::new(0).parse_all(&wasm) {
        if let Payload::ImportSection(section) = payload.unwrap() {
            imports.extend(
                section
                    .into_imports()
                    .map(|import| match import.unwrap().module {
                        "repl" => Import::Export(*exports.next().unwrap()),
                        _ => Import::Host,
                    }),
            );
        }
    }
    assert!(exports.next().is_none());
    runtime.instantiate(&wasm, &imports)
}

/// Instantiates `wat`, whose imports are all of the host.
fn instantiate<R: Runtime>(runtime: &mut R, wat: &str) -> Result<R::Instance, Why> {
    link(runtime, wat, &[])
}

/// Instantiates `wat`, linked to `exports`, and calls its `run`.
fn run_with<R: Runtime>(runtime: &mut R, wat: &str, exports: &[&R::Export]) -> Result<(), Why> {
    let instance = link(runtime, wat, exports)?;
    let run = runtime.export(&instance, "run").unwrap();
    runtime.call(&run)
}

/// Instantiates `wat` and calls its `run`.
fn run(runtime: &mut impl Runtime, wat: &str) -> Result<(), Why> {
    run_with(runtime, wat, &[])
}

/// The exports `names` of a module with no imports.
fn exports<R: Runtime, const N: usize>(
    runtime: &mut R,
    wat: &str,
    names: [&str; N],
) -> [R::Export; N] {
    let instance = instantiate(runtime, wat).unwrap();
    names.map(|name| runtime.export(&instance, name).unwrap())
}

fn trap<T>(result: Result<T, Why>) -> Trap {
    match result.map(drop) {
        Err(Why::Trap(trap)) => trap,
        other => panic!("not a trap: {other:?}"),
    }
}

fn broken<T>(result: Result<T, Why>) -> String {
    match result.map(drop) {
        Err(Why::Broken(message)) => message,
        other => panic!("not broken: {other:?}"),
    }
}

const NULL_GLOBAL: &str = r#"(module
    (type $t (struct))
    (global $g (export "g") (mut (ref null $t)) (ref.null $t))
    (func (export "run") (global.set $g (struct.new $t))))"#;

/// Calls `$f`, whose body is `code`, through `wasm_try`, and traps with a
/// division by zero if the answer is not `answer`.
fn try_<E: Tested>(code: &str, answer: i32) -> Result<(), Why> {
    let wat = format!(
        r#"(module
        (import "env" "wasm_try" (func $try (param funcref anyref) (result i32)))
        (import "env" "check_interrupt" (func $check (result i32)))
        (tag $e)
        (elem declare func $f)
        (func $f (param anyref) {code})
        (func (export "run")
            (if (call $check) (then unreachable))
            (if (i32.ne (call $try (ref.func $f) (ref.i31 (i32.const 5)))
                        (i32.const {answer}))
                (then (drop (i32.div_s (i32.const 1) (i32.const 0)))))))"#
    );
    run(&mut runtime::<E>(), &wat)
}

fn a_null_global_starts_in_the_first_module<E: Tested>() {
    assert_eq!(run(&mut runtime::<E>(), NULL_GLOBAL), Ok(()));
}

fn what_stops_a_start_function_is_not_a_broken_module<E: Tested>() {
    let start = |code: &str| {
        let wat = format!(
            r#"(module
            (import "wasi_snapshot_preview1" "proc_exit" (func $exit (param i32)))
            (memory (export "memory") 1) (tag $e) (type $big (array i64))
            (func $start {code}) (start $start))"#
        );
        instantiate(&mut runtime::<E>(), &wat).map(drop)
    };
    assert_eq!(start("(call $exit (i32.const 7))"), Err(Why::Exit(7)));
    assert_eq!(trap(start("unreachable")).kind, TrapKind::Unreachable);
    assert_eq!(trap(start("(throw $e)")).kind, TrapKind::UncaughtException);
    let too_large = "(drop (array.new_default $big (i32.const 0x7fffffff)))";
    assert_eq!(trap(start(too_large)).kind, TrapKind::FullHeap);
}

fn a_trap_says_its_kind<E: Tested>() {
    for (code, kind) in [
        ("unreachable", TrapKind::Unreachable),
        ("call $f", TrapKind::StackOverflow),
        (
            "(drop (i32.load (i32.const -1)))",
            TrapKind::MemoryOutOfBounds,
        ),
        (
            "(drop (i32.div_s (i32.const 1) (i32.const 0)))",
            TrapKind::IntegerDivisionByZero,
        ),
        (
            "(drop (i32.div_s (i32.const 0x80000000) (i32.const -1)))",
            TrapKind::IntegerOverflow,
        ),
        (
            "(drop (call_indirect (result i32) (i32.const 0)))",
            TrapKind::BadSignature,
        ),
        (
            "(call_indirect (i32.const 1))",
            TrapKind::IndirectCallToNull,
        ),
        ("(call_indirect (i32.const 9))", TrapKind::TableOutOfBounds),
        ("(drop (ref.as_non_null (ref.null any)))", TrapKind::Other),
        ("(throw $e)", TrapKind::UncaughtException),
    ] {
        let wat = format!(
            r#"(module (memory 1) (table 2 funcref) (elem (i32.const 0) $f) (tag $e)
                (func $f (export "run") {code}))"#
        );
        let mut runtime = runtime::<E>();
        let trap = trap(run(&mut runtime, &wat));
        assert_eq!(trap.kind, kind, "{code}");
        // swasm leaves the calls before it knows that nothing catches.
        if !(code.contains("throw") && trap.frames.is_empty()) {
            assert_eq!(trap.frames[0].func.as_deref(), Some("f"), "{code}");
        }
        assert_eq!(run(&mut runtime, NULL_GLOBAL), Ok(()), "after {code}");
    }
}

fn an_exit_gives_its_code<E: Tested>() {
    let wat = r#"(module
        (import "wasi_snapshot_preview1" "proc_exit" (func $exit (param i32)))
        (memory (export "memory") 1)
        (func (export "run") (call $exit (i32.const 7)) unreachable))"#;
    let mut runtime = runtime::<E>();
    assert_eq!(run(&mut runtime, wat), Err(Why::Exit(7)));
    assert_eq!(run(&mut runtime, NULL_GLOBAL), Ok(()));
}

fn wasm_try_goes_on_after_a_stack_overflow<E: Tested>() {
    assert_eq!(try_::<E>("(call $f (local.get 0))", 1), Ok(()));
}

fn wasm_try_passes_the_value<E: Tested>() {
    let traps_unless_5 = "(if (i32.ne (i31.get_s (ref.cast (ref i31) (local.get 0)))
                                      (i32.const 5)) (then unreachable))";
    assert_eq!(try_::<E>(traps_unless_5, 0), Ok(()));
}

fn wasm_try_stops_at_nothing_else<E: Tested>() {
    assert_eq!(
        trap(try_::<E>("unreachable", 1)).kind,
        TrapKind::Unreachable
    );
    assert_eq!(
        trap(try_::<E>("(throw $e)", 1)).kind,
        TrapKind::UncaughtException
    );
}

fn an_import_that_the_host_lacks_is_named<E: Tested>() {
    let wat = r#"(module (import "env" "nothing" (func)))"#;
    let why = instantiate(&mut runtime::<E>(), wat).map(drop).unwrap_err();
    assert_eq!(why.to_string(), "the host has no `env.nothing`");
    assert!(matches!(why, Why::NoImport { .. }), "{why:?}");
}

fn an_import_of_another_type_is_named<E: Tested>() {
    let mut runtime = runtime::<E>();
    let [f, t, m, g, e] = exports(
        &mut runtime,
        r#"(module (func (export "f")) (table (export "t") 1 funcref) (memory (export "m") 1)
            (global (export "g") i32 (i32.const 0)) (tag (export "e")))"#,
        ["f", "t", "m", "g", "e"],
    );
    for (value, ty) in [
        (&f, "(func (param i32))"),
        (&f, "(global i32)"),
        (&t, "(table 2 funcref)"),
        (&t, "(table 1 anyref)"),
        (&m, "(memory 2)"),
        (&g, "(global (mut i32))"),
        (&g, "(global i64)"),
        (&g, "(func)"),
        (&e, "(tag (param i32))"),
    ] {
        // It would trap if it ran.
        let wat = format!(
            r#"(module (import "repl" "x" {ty}) (func $start unreachable) (start $start))"#
        );
        let message = broken(link(&mut runtime, &wat, &[value]));
        assert!(message.contains(E::IMPORT), "{ty}: {message}");
    }
}

fn a_module_that_is_not_valid_is_broken<E: Tested>() {
    let message = broken(runtime::<E>().instantiate(b"\0asm\x01\0\0\0\x01", &[]));
    assert!(message.contains("unexpected end"), "{message}");
    let one = wat::parse_str(r#"(module (import "a" "b" (func)))"#).unwrap();
    assert_eq!(
        broken(runtime::<E>().instantiate(&one, &[])),
        "0 values for 1 imports"
    );
}

fn a_run_of_another_type_is_broken<E: Tested>() {
    let wat = r#"(module (func (export "run") (param i32)))"#;
    broken(run(&mut runtime::<E>(), wat));
    let wat = r#"(module (memory (export "run") 1))"#;
    assert_eq!(
        broken(run(&mut runtime::<E>(), wat)),
        "a call of what is not a function"
    );
}

/// Traps unless `$x`, an object, is of the type `$t`.
const TRAP_UNLESS_T: &str = "(if (i32.eqz (ref.test (ref $t) (global.get $x))) (then unreachable))";

fn a_type_is_the_same_in_every_cell<E: Tested>() {
    let mut runtime = runtime::<E>();
    // The types of the user have other indices in each cell.
    let [x, make] = exports(
        &mut runtime,
        r#"(module
            (rec (type $a (sub (struct (field i32)))) (type $t (sub $a (struct (field i32) (field i64)))))
            (global $x (export "x") (mut anyref) (ref.null any))
            (func (export "make") (global.set $x (struct.new $t (i32.const 1) (i64.const 2)))))"#,
        ["x", "make"],
    );
    runtime.call(&make).unwrap();
    let wat = format!(
        r#"(module (type (func (param f64))) (type (struct (field f32)))
            (rec (type $a (sub (struct (field i32)))) (type $t (sub $a (struct (field i32) (field i64)))))
            (import "repl" "x" (global $x (mut anyref)))
            (func (export "run") {TRAP_UNLESS_T}
                (if (i32.ne (struct.get $a 0 (ref.cast (ref $a) (global.get $x))) (i32.const 1))
                    (then unreachable))))"#
    );
    assert_eq!(run_with(&mut runtime, &wat, &[&x]), Ok(()));
}

fn two_groups_of_types_are_not_the_same<E: Tested>() {
    let mut runtime = runtime::<E>();
    let [x, make] = exports(
        &mut runtime,
        r#"(module (type $t (struct (field i32)))
            (global $x (export "x") (mut anyref) (ref.null any))
            (func (export "make") (global.set $x (struct.new $t (i32.const 1)))))"#,
        ["x", "make"],
    );
    runtime.call(&make).unwrap();
    let test = |types: &str| {
        format!(
            r#"(module {types} (import "repl" "x" (global $x (mut anyref)))
                (func (export "run") {TRAP_UNLESS_T}))"#
        )
    };
    // The same structure, alone in its group.
    let same = test("(type $t (struct (field i32)))");
    assert_eq!(run_with(&mut runtime, &same, &[&x]), Ok(()));
    // With another type in the group, before it, and after it in another cell.
    for types in [
        "(rec (type (struct)) (type $t (struct (field i32))))",
        "(rec (type $t (struct (field i32))) (type (struct)))",
        "(type $t (struct (field (mut i32))))",
        "(type $t (sub (struct (field i32))))",
    ] {
        let ended = run_with(&mut runtime, &test(types), &[&x]);
        assert_eq!(trap(ended).kind, TrapKind::Unreachable, "{types}");
    }
}

fn an_import_can_be_exported_again<E: Tested>() {
    let mut runtime = runtime::<E>();
    let [f, g, t, m] = exports(
        &mut runtime,
        r#"(module (func (export "f") (result i32) (i32.const 7))
            (global (export "g") (mut i32) (i32.const 0))
            (table (export "t") 1 funcref) (memory (export "m") 1))"#,
        ["f", "g", "t", "m"],
    );
    let again = link(
        &mut runtime,
        r#"(module (import "repl" "f" (func $f (result i32)))
            (import "repl" "g" (global $g (mut i32)))
            (import "repl" "t" (table $t 1 funcref)) (import "repl" "m" (memory $m 1))
            (export "f2" (func $f)) (export "g2" (global $g))
            (export "t2" (table $t)) (export "m2" (memory $m)))"#,
        &[&f, &g, &t, &m],
    )
    .unwrap();
    let again = ["f2", "g2", "t2", "m2"].map(|name| runtime.export(&again, name).unwrap());
    let types = r#"(import "repl" "f" (func $f (result i32)))
        (import "repl" "g" (global $g (mut i32)))
        (import "repl" "t" (table $t 1 funcref)) (import "repl" "m" (memory $m 1))"#;
    let writes = format!(
        r#"(module {types} (elem declare func $f)
            (func (export "run") (global.set $g (call $f)) (i32.store (i32.const 0) (call $f))
                (table.set $t (i32.const 0) (ref.func $f))))"#
    );
    assert_eq!(run_with(&mut runtime, &writes, &again.each_ref()), Ok(()));
    let reads = format!(
        r#"(module {types}
            (func (export "run")
                (if (i32.ne (global.get $g) (i32.const 7)) (then unreachable))
                (if (i32.ne (i32.load (i32.const 0)) (i32.const 7)) (then unreachable))
                (if (i32.ne (call_indirect (result i32) (i32.const 0)) (i32.const 7))
                    (then unreachable))))"#
    );
    assert_eq!(run_with(&mut runtime, &reads, &[&f, &g, &t, &m]), Ok(()));
}

/// Exports a table of functions `[] -> []`, and `call`, which calls the first.
const CALLS_THE_FIRST: &str = r#"(module $first
    (global (export "x") (mut anyref) (ref.null any))
    (table (export "t") 2 funcref)
    (func $call (export "call") (call_indirect (i32.const 0))))"#;

fn a_recursion_between_two_cells_ends<E: Tested>() {
    let mut runtime = runtime::<E>();
    let [table, call] = exports(&mut runtime, CALLS_THE_FIRST, ["t", "call"]);
    let wat = r#"(module $second (import "repl" "t" (table 2 funcref))
        (import "repl" "call" (func $call))
        (elem (i32.const 0) $back)
        (func $back (export "run") (call $call)))"#;
    for _ in 0..2 {
        let trap = trap(run_with(&mut runtime, wat, &[&table, &call]));
        assert_eq!(trap.kind, TrapKind::StackOverflow);
        let names: Vec<_> = trap.frames[..3].iter().map(|f| f.func.as_deref()).collect();
        assert!(
            names.contains(&Some("call")) && names.contains(&Some("back")),
            "{names:?}"
        );
        assert_eq!(run(&mut runtime, NULL_GLOBAL), Ok(()));
    }
}

/// What a cell that fails in its instantiation left in an earlier one is good.
fn a_function_of_a_cell_that_did_not_start_can_be_called<E: Tested>() {
    for (fails, kind) in [
        (
            "(elem (i32.const 2) $f) (func $f)",
            TrapKind::TableOutOfBounds,
        ),
        (
            "(func $start (global.set $x (struct.new $s (i32.const 5))) unreachable) (start $start)",
            TrapKind::Unreachable,
        ),
    ] {
        let mut runtime = runtime::<E>();
        let [table, x, call] = exports(&mut runtime, CALLS_THE_FIRST, ["t", "x", "call"]);
        let wat = format!(
            r#"(module $failed (type $s (struct (field i32)))
                (import "repl" "t" (table 2 funcref)) (import "repl" "x" (global $x (mut anyref)))
                (global $own (mut i32) (i32.const 5))
                (elem (i32.const 0) $left)
                (func $left
                    (global.set $own (i32.add (global.get $own) (i32.const 1)))
                    (if (i32.ne (global.get $own) (i32.const 6)) (then unreachable)))
                {fails})"#
        );
        assert_eq!(trap(link(&mut runtime, &wat, &[&table, &x])).kind, kind);
        // Garbage, so that what was freed is used again.
        for _ in 0..20 {
            let wat = r#"(module (type $a (array i64))
                (func (export "run") (drop (array.new $a (i64.const -1) (i32.const 10000)))))"#;
            assert_eq!(run(&mut runtime, wat), Ok(()));
        }
        assert_eq!(runtime.call(&call), Ok(()), "{fails}");
        let trap = trap(runtime.call(&call));
        let names: Vec<_> = trap
            .frames
            .iter()
            .map(|f| (f.module.as_deref(), f.func.as_deref()))
            .collect();
        assert_eq!(
            names,
            [
                (Some("failed"), Some("left")),
                (Some("first"), Some("call"))
            ]
        );
        if kind == TrapKind::Unreachable {
            let reads = r#"(module (type $s (struct (field i32)))
                (import "repl" "x" (global $x (mut anyref)))
                (func (export "run")
                    (if (i32.ne (struct.get $s 0 (ref.cast (ref $s) (global.get $x))) (i32.const 5))
                        (then unreachable))))"#;
            assert_eq!(run_with(&mut runtime, reads, &[&x]), Ok(()));
        }
    }
}

fn a_function_of_a_cell_that_trapped_can_be_called<E: Tested>() {
    let mut runtime = runtime::<E>();
    let [f, run] = exports(
        &mut runtime,
        r#"(module (global $n (mut i32) (i32.const 0))
            (func $f (export "f") (result i32)
                (global.set $n (i32.add (global.get $n) (i32.const 1))) (global.get $n))
            (func (export "run") (drop (call $f)) unreachable))"#,
        ["f", "run"],
    );
    assert_eq!(trap(runtime.call(&run)).kind, TrapKind::Unreachable);
    let wat = r#"(module (import "repl" "f" (func $f (result i32)))
        (func (export "run")
            (if (i32.ne (call $f) (i32.const 2)) (then unreachable))))"#;
    assert_eq!(run_with(&mut runtime, wat, &[&f]), Ok(()));
}

fn an_exit_can_be_of_an_earlier_cell<E: Tested>() {
    let mut runtime = runtime::<E>();
    let [exit] = exports(
        &mut runtime,
        r#"(module (import "wasi_snapshot_preview1" "proc_exit" (func $exit (param i32)))
            (memory (export "memory") 1)
            (func (export "exit") (param i32) (call $exit (local.get 0))))"#,
        ["exit"],
    );
    let wat = r#"(module (import "repl" "exit" (func $exit (param i32)))
        (func (export "run") (call $exit (i32.const 3))))"#;
    assert_eq!(run_with(&mut runtime, wat, &[&exit]), Err(Why::Exit(3)));
    assert_eq!(run(&mut runtime, NULL_GLOBAL), Ok(()));
}

/// The call that overflows is in a `wasm_try` inside another, whose stack is
/// almost full too, and each goes on.
fn wasm_try_can_be_inside_another<E: Tested>() {
    let wat = r#"(module
        (import "env" "wasm_try" (func $try (param funcref anyref) (result i32)))
        (global $caught (mut i32) (i32.const 0))
        (elem declare func $f $g)
        (func $f (param anyref) (call $f (local.get 0)))
        (func $g (param anyref)
            (global.set $caught (i32.add (global.get $caught)
                (call $try (ref.func $f) (ref.null any))))
            (call $g (local.get 0)))
        (func (export "run")
            (if (i32.ne (call $try (ref.func $g) (ref.null any)) (i32.const 1)) (then unreachable))
            (if (i32.lt_s (global.get $caught) (i32.const 1)) (then unreachable))))"#;
    // Each of the many calls of `$g` fills the stack again, so it has to be
    // small.
    let mut runtime = E::small();
    runtime.start();
    assert_eq!(run(&mut runtime, wat), Ok(()));
    assert_eq!(run(&mut runtime, wat), Ok(()));
}

fn a_trap_inside_wasm_try_has_all_its_frames<E: Tested>() {
    let wat = r#"(module $m
        (import "env" "wasm_try" (func $try (param funcref anyref) (result i32)))
        (elem declare func $f $overflow)
        (func $overflow (param anyref) (call $overflow (local.get 0)))
        (func $deep unreachable)
        (func $f (param anyref) (call $deep))
        (func $run (export "run")
            (drop (call $try (ref.func $overflow) (ref.null any)))
            (drop (call $try (ref.func $f) (ref.null any)))))"#;
    let trap = trap(run(&mut runtime::<E>(), wat));
    assert_eq!(trap.kind, TrapKind::Unreachable);
    let mut frames: Vec<_> = trap
        .frames
        .iter()
        .map(|f| (f.func.as_deref(), f.index))
        .collect();
    // swasm has the functions of the host too.
    frames.retain(|frame| *frame != (Some("try"), Some(0)));
    assert_eq!(
        frames,
        [
            (Some("deep"), Some(2)),
            (Some("f"), Some(3)),
            (Some("run"), Some(4))
        ]
    );
}

/// The offsets of the calls of each function of `wat`.
fn calls(wat: &str) -> Vec<Vec<usize>> {
    let wasm = wat::parse_str(wat).unwrap();
    let bodies = Parser::new(0)
        .parse_all(&wasm)
        .filter_map(|payload| match payload.unwrap() {
            Payload::CodeSectionEntry(body) => Some(body),
            _ => None,
        });
    bodies
        .map(|body| {
            let operators = body.get_operators_reader().unwrap();
            operators
                .into_iter_with_offsets()
                .map(Result::unwrap)
                .filter(|(operator, _)| matches!(operator, Operator::Call { .. }))
                .map(|(_, offset)| offset)
                .collect()
        })
        .collect()
}

fn each_call_of_a_trap_has_its_offset<E: Tested>() {
    let first = r#"(module
        (func $pass (param i32))
        (func $fail (param i32) (if (local.get 0) (then unreachable)))
        (func $f (export "f") (call $pass (i32.const 1)) (call $fail (i32.const 0))
            (call $fail (i32.const 1))))"#;
    let second = r#"(module (import "repl" "f" (func $f))
        (func $pass) (func (export "run") (call $pass) (call $f)))"#;
    let mut runtime = runtime::<E>();
    let [f] = exports(&mut runtime, first, ["f"]);
    let trap = trap(run_with(&mut runtime, second, &[&f]));
    assert_eq!(trap.kind, TrapKind::Unreachable);
    let offsets: Vec<_> = trap.frames[1..].iter().map(|f| f.offset).collect();
    assert_eq!(
        offsets,
        [Some(calls(first)[2][2]), Some(calls(second)[1][1])]
    );
}

fn two_cells_can_tail_call_each_other_for_long<E: Tested>() {
    let first = r#"(module
        (type $f (func (param i32)))
        (table (export "t") 1 funcref)
        (func (export "down") (param i32)
            (if (local.get 0) (then (return_call_indirect (type $f)
                (i32.sub (local.get 0) (i32.const 1)) (i32.const 0))))))"#;
    let second = r#"(module
        (import "repl" "t" (table 1 funcref))
        (import "repl" "down" (func $down (param i32)))
        (elem (i32.const 0) $back)
        (func $back (param i32) (return_call $down (local.get 0)))
        (func (export "run") (call $down (i32.const 1_000_000))))"#;
    let mut runtime = runtime::<E>();
    let [table, down] = exports(&mut runtime, first, ["t", "down"]);
    assert_eq!(run_with(&mut runtime, second, &[&table, &down]), Ok(()));
}

fn a_function_under_a_supertype_keeps_its_type<E: Tested>() {
    let types = "(rec (type $over (sub (func))) (type $under (sub $over (func))))";
    let first = format!("(module {types} (func (export \"f\") (type $under)))");
    let second = format!(
        r#"(module {types} (import "repl" "f" (func $f (type $over)))
        (export "g" (func $f)))"#
    );
    let third = format!(
        r#"(module {types} (import "repl" "g" (func $g (type $over)))
        (elem declare func $g)
        (func (export "run") (drop (ref.cast (ref $under) (ref.func $g)))))"#
    );
    let mut runtime = runtime::<E>();
    let [f] = exports(&mut runtime, &first, ["f"]);
    let instance = link(&mut runtime, &second, &[&f]).unwrap();
    let g = runtime.export(&instance, "g").unwrap();
    assert_eq!(run_with(&mut runtime, &third, &[&g]), Ok(()));
}

fn wasm_try_takes_one_type_of_function<E: Tested>() {
    for params in [
        "",
        "(param i32)",
        "(param (ref null struct))",
        "(param anyref) (result i32)",
    ] {
        let wat = format!(
            r#"(module
                (import "env" "wasm_try" (func $try (param funcref anyref) (result i32)))
                (elem declare func $f)
                (func $f {params} unreachable)
                (func (export "run")
                    (drop (call $try (ref.func $f) (ref.i31 (i32.const 0))))))"#
        );
        assert_eq!(
            trap(run(&mut runtime::<E>(), &wat)).kind,
            TrapKind::Other,
            "{params}"
        );
    }
}

fn an_export_lives_after_its_instance_is_dropped<E: Tested>() {
    let mut runtime = runtime::<E>();
    let [call] = exports(&mut runtime, r#"(module (func (export "f")))"#, ["f"]);
    for _ in 0..20 {
        assert_eq!(run(&mut runtime, NULL_GLOBAL), Ok(()));
    }
    assert_eq!(runtime.call(&call), Ok(()));
    let instance = instantiate(&mut runtime, NULL_GLOBAL).unwrap();
    assert!(runtime.export(&instance, "f").is_none());
}

fn two_runtimes_run_in_two_threads<E: Tested>() {
    let threads: Vec<_> = (0..4)
        .map(|_| {
            std::thread::spawn(|| {
                let mut runtime = runtime::<E>();
                let [mut last] = exports(
                    &mut runtime,
                    r#"(module (func (export "f") (result i32) (i32.const 0)))"#,
                    ["f"],
                );
                for i in 1..=100 {
                    let wat = format!(
                        r#"(module (import "repl" "f" (func $f (result i32)))
                            (func $g (export "f") (result i32) (i32.add (call $f) (i32.const 1)))
                            (func (export "run")
                                (if (i32.ne (call $g) (i32.const {i})) (then unreachable))))"#
                    );
                    let instance = link(&mut runtime, &wat, &[&last]).unwrap();
                    let run = runtime.export(&instance, "run").unwrap();
                    assert_eq!(runtime.call(&run), Ok(()));
                    last = runtime.export(&instance, "f").unwrap();
                }
            })
        })
        .collect();
    for thread in threads {
        thread.join().unwrap();
    }
}

fn an_exception_of_a_cell_is_caught_in_another<E: Tested>() {
    let mut runtime = runtime::<E>();
    let [e, throws] = exports(
        &mut runtime,
        r#"(module (tag $e (export "e") (param i32))
            (func (export "throws") (throw $e (i32.const 7))))"#,
        ["e", "throws"],
    );
    let wat = r#"(module (import "repl" "e" (tag $e (param i32)))
        (import "repl" "throws" (func $throws))
        (func (export "run")
            (if (i32.ne (i32.const 7)
                    (block $caught (result i32)
                        (try_table (catch $e $caught) (call $throws)) (i32.const 0)))
                (then unreachable))))"#;
    assert_eq!(run_with(&mut runtime, wat, &[&e, &throws]), Ok(()));
}

fn a_name_of_an_export_means_nothing<E: Tested>() {
    // Names that the tools of C give to what a host calls by itself.
    for name in [
        "_start",
        "_initialize",
        "__post_instantiate",
        "__wasm_call_ctors",
    ] {
        let mut runtime = runtime::<E>();
        let traps =
            format!(r#"(module (func (export "{name}") unreachable) (func (export "run")))"#);
        assert_eq!(run(&mut runtime, &traps), Ok(()), "{name}");
        // With the WASI, a parameter, and a later cell that calls it.
        let wat = format!(
            r#"(module
            (import "wasi_snapshot_preview1" "proc_exit" (func (param i32)))
            (memory (export "memory") 1)
            (func (export "{name}") (param i32) (if (local.get 0) (then unreachable))))"#
        );
        let [func] = exports(&mut runtime, &wat, [name]);
        let calls = format!(
            r#"(module (import "repl" "{name}" (func $f (param i32)))
            (func (export "run") (call $f (i32.const 0))))"#
        );
        assert_eq!(run_with(&mut runtime, &calls, &[&func]), Ok(()), "{name}");
    }
}

fn a_memory_has_the_size_that_its_cell_declares<E: Tested>() {
    let mut runtime = runtime::<E>();
    // The globals by which the linker of C says where the heap starts.
    let wat = r#"(module (memory (export "memory") 2)
        (global (export "__data_end") i32 (i32.const 1024))
        (global $sp (mut i32) (i32.const 66560))
        (global (export "__heap_base") i32 (i32.const 66560)))"#;
    let [memory] = exports(&mut runtime, wat, ["memory"]);
    let wat = r#"(module (import "repl" "memory" (memory 2))
        (func (export "run")
            (if (i32.ne (memory.size) (i32.const 2)) (then unreachable))
            (i32.store (i32.const 100000) (i32.const 1))))"#;
    assert_eq!(run_with(&mut runtime, wat, &[&memory]), Ok(()));
}

fn a_constant_expression_can_compute<E: Tested>() {
    let wat = r#"(module
        (global $a i32 (i32.add (i32.const 1) (i32.mul (i32.const 2) (i32.const 3))))
        (global $b i64 (i64.sub (i64.const 1) (i64.const 2)))
        (memory 1)
        (data (offset (i32.add (i32.const 1) (i32.const 1))) "x")
        (func (export "run")
            (if (i32.ne (global.get $a) (i32.const 7)) (then unreachable))
            (if (i64.ne (global.get $b) (i64.const -1)) (then unreachable))
            (if (i32.ne (i32.load8_u (i32.const 2)) (i32.const 120)) (then unreachable))))"#;
    assert_eq!(run(&mut runtime::<E>(), wat), Ok(()));
}
