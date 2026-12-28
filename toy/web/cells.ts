// The runtime of the browser on cells written by hand (toy/examples/cells.rs).

import {
  assert,
  assertEquals,
  assertStringIncludes,
  assertThrows,
} from "@std/assert";
import { Page } from "./exports.ts";

const [RAN, FAILED] = [0, 1];

// A session, whose cells are in the text format.
class Session {
  private readonly page;
  private readonly repl;

  constructor(module: WebAssembly.Module) {
    this.page = new Page(module);
    this.repl = this.page.call("repl_new", "", "");
  }

  // Runs a cell that returns, and gives what it wrote.
  run(cell: string): string {
    const status = this.page.call("repl_run", this.repl, cell);
    const { out, err } = this.page.written();
    assertEquals([status, err], [RAN, ""]);
    return out;
  }

  // Runs a cell that does not return, and gives the lines that say why.
  fail(cell: string): string[] {
    const status = this.page.call("repl_run", this.repl, cell);
    const { err } = this.page.written();
    assertEquals(status, FAILED);
    return err.trimEnd().split("\n");
  }

  // Runs a cell that ends the engine, and gives what it wrote.
  end(cell: string): string {
    assertThrows(
      () => this.page.call("repl_run", this.repl, cell),
      WebAssembly.RuntimeError,
    );
    return this.page.written().err;
  }
}

// Imports of the functions that toy/examples/cells.rs gives.
const PRINT = '(import "lang" "print" (func $print (param i32)))';
const STACK = '(import "lang" "stack" (func $stack (result i32)))';
const WORK = '(import "lang" "work" (func $work (param i32) (result i32)))';
const UPPER =
  '(import "lang" "upper" (func $upper (param i32 i32) (result i32)))';
const TRY =
  '(import "env" "wasm_try" (func $try (param funcref anyref) (result i32)))';

const range = (n: number) => Array.from({ length: n }, (_, i) => i);

// A function with no end that calls `lang.work` in each call. Its frame is
// large, so the stack ends in few calls.
const LOCALS = 200;
const DOWN = `
  (func $down (param $n i64) (result i64)
    ${range(LOCALS).map((i) => `(local $l${i} i64)`).join(" ")}
    ${
  range(LOCALS).map((i) =>
    `(local.set $l${i} (i64.mul (local.get $n) (i64.const ${i + 3})))`
  ).join("\n")
}
    (drop (call $work (i32.const 100)))
    (call $down (i64.add (local.get $n) (i64.const 1)))
    ${range(LOCALS).map((i) => `(i64.xor (local.get $l${i}))`).join("\n")})
  (elem declare func $tried)
  (func $tried (param anyref) (drop (call $down (i64.const 1))))`;

// The bytes of the memory that an overflow in the guard may take from the stack
// of the engine: none in a release build, and 16 in a debug one.
export function cases(
  module: WebAssembly.Module,
  lost: number,
): Record<string, () => void> {
  return {
    "a trap says the cell, the function and the offset of each frame": () => {
      const session = new Session(module);
      session.run(`;; g
        (module $"input 1"
          (func $"g h" (export "g") unreachable)
          (func (export "run")))`);
      const [kind, ...frames] = session.fail(`
        (module $"a-b"
          (import "repl" "g" (func $g))
          (func (call $g))
          (func $run (export "run") (call 1)))`);
      assertEquals(kind, "Unreachable");
      assertEquals(
        frames.slice(0, 3).map((frame) => frame.replace(/\d+\)$/, "_)")),
        [
          'Some("input 1") Some("g h") Some(0) Some(_)',
          'Some("a-b") None Some(1) Some(_)',
          'Some("a-b") Some("run") Some(2) Some(_)',
        ],
      );
    },

    "a stack overflow says more frames than a browser does by itself": () => {
      const [kind, ...frames] = new Session(module).fail(`
        (module $deep (func $down (export "run") (call $down)))`);
      assertEquals(kind, "StackOverflow");
      assert(frames.length > 100, `${frames.length} frames`);
      assert(frames[0].startsWith('Some("deep") Some("down") Some(0) '));
    },

    "a function reads and writes the memory that the cells share": () => {
      const session = new Session(module);
      session.run(`;; memory show
        (module
          (import "wasi_snapshot_preview1" "fd_write"
            (func $write (param i32 i32 i32 i32) (result i32)))
          (memory (export "memory") 1)
          (data (i32.const 0) "\\10\\00\\00\\00\\04\\00\\00\\00abc\\0a")
          (data (i32.const 16) "abc\\0a")
          (func (export "show")
            (drop (call $write
              (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 8))))
          (func (export "run")))`);
      // This cell has no memory of its own.
      const out = session.run(`
        (module ${UPPER} ${PRINT}
          (import "repl" "show" (func $show))
          (func (export "run")
            (call $print (call $upper (i32.const 16) (i32.const 2)))
            (call $show)))`);
      assertEquals(out, "1\nABc\n");
    },

    "a range that is not in the memory is refused": () => {
      const session = new Session(module);
      const upper = (address: number, len: number) =>
        `(call $print (call $upper (i32.const ${address}) (i32.const ${len})))`;
      const size = 1 << 16;
      const ranges = [
        [size - 1, 1],
        [size, 0],
        [size, 1],
        [size - 1, 2],
        [-1, 1],
        [-1, 2],
        [0, -1],
        [8, -8],
      ];
      const checks = ranges.map(([address, len]) => upper(address, len));
      const none = `
        (module ${UPPER} ${PRINT} (func (export "run") ${upper(0, 1)}))`;
      assertEquals(session.run(none), "0\n");
      const out = session.run(`;; memory
        (module ${UPPER} ${PRINT} (memory (export "memory") 1)
          (func (export "run") ${checks.join("\n")}
            (drop (memory.grow (i32.const 1)))
            ${upper(size, 1)}))`);
      assertEquals(out.split("\n").join(""), "110000001");
    },

    "a cell that fails does not change the memory of the next one": () => {
      const session = new Session(module);
      const memory = (size: number, body: string) =>
        `;; memory
        (module (memory (export "memory") ${size}) (func (export "run") ${body}))`;
      const second = `(module ${UPPER} ${PRINT} (func (export "run")
        (call $print (call $upper (i32.const ${1 << 16}) (i32.const 1)))))`;
      session.run(memory(2, ""));
      assertEquals(session.run(second), "1\n");
      assertEquals(session.fail(memory(1, "unreachable"))[0], "Unreachable");
      assertEquals(session.run(second), "1\n");
      // An export with the name that is not a memory is not one either.
      session.run('(module (func (export "memory")) (func (export "run")))');
      assertEquals(session.run(second), "1\n");
      session.run(memory(1, ""));
      assertEquals(session.run(second), "0\n");
    },

    "a name of the session is any text": () => {
      const session = new Session(module);
      session.run(`;; toString constructor __proto__
        (module
          (func (export "toString")) (func (export "constructor"))
          (func (export "__proto__")) (func (export "run")))`);
      session.run(`(module
        (import "repl" "toString" (func)) (import "repl" "constructor" (func))
        (import "repl" "__proto__" (func)) (func (export "run")))`);
    },

    "the text of a command is shown when the command ends": () => {
      assertEquals(new Session(module).run(":word"), "word");
    },

    "a function takes and gives each type of number": () => {
      const out = new Session(module).run(`
        (module ${PRINT}
          (import "lang" "mix" (func $mix (param i64 f32 f64) (result f64)))
          (func (export "run") (call $print (i32.trunc_f64_s (f64.mul
            (call $mix (i64.const -4) (f32.const 0.5) (f64.const 0.25))
            (f64.const 100))))))`);
      assertEquals(out, "-325\n");
    },

    "a function that the language does not have is of the host": () => {
      const [why] = new Session(module).fail(`
        (module (import "lang" "other" (func)) (func (export "run")))`);
      assertStringIncludes(why, "lang.other");
    },

    "an overflow in a cell that calls a function ends the cell only": () => {
      const session = new Session(module);
      const cell = `(module $deep ${WORK} ${DOWN}
        (func (export "run") (call $tried (ref.null any))))`;
      for (let i = 0; i < 60; i++) {
        const [kind, ...frames] = session.fail(cell);
        assertEquals(kind, "StackOverflow");
        const of = frames.filter((f) =>
          f.startsWith('Some("deep") Some("down")')
        );
        assert(of.length > 10, `${of.length} frames of the cell`);
      }
      const out = session.run(`(module ${PRINT} ${WORK}
        (func (export "run") (call $print (call $work (i32.const 9)))))`);
      assertEquals(out, "9\n");
    },

    "the engine keeps its stack after overflows that wasm_try caught": () => {
      const session = new Session(module);
      const times = 1000;
      const out = session.run(`
        (module ${TRY} ${PRINT} ${STACK} ${WORK} ${DOWN}
          (func (export "run") (local $i i32) (local $caught i32)
            (call $print (call $stack))
            (loop $l
              (local.set $caught (i32.add (local.get $caught)
                (call $try (ref.func $tried) (ref.null any))))
              (local.set $i (i32.add (local.get $i) (i32.const 1)))
              (br_if $l (i32.lt_u (local.get $i) (i32.const ${times}))))
            (call $print (local.get $caught))
            (call $print (call $stack))))`);
      const [before, caught, after] = out.split("\n").map(Number);
      assertEquals(caught, times);
      const each = (before - after) / times;
      assert(each >= 0 && each <= lost, `${each} bytes lost in each`);
    },

    "a function reads the frames of an overflow that wasm_try caught": () => {
      const out = new Session(module).run(`
        (module $deep ${TRY} (import "lang" "trace" (func $trace))
          (elem declare func $down)
          (func $down (param anyref) (call $down (local.get 0)))
          (func (export "run")
            (drop (call $try (ref.func $down) (ref.null any)))
            (call $trace)))`);
      const [count, frame] = out.split("\n");
      assert(Number(count) > 100, `${count} frames`);
      assert(frame.startsWith('Some("deep") Some("down") '), frame);
    },

    "a panic in a function ends the engine": () => {
      const imports = `${TRY} (import "lang" "panic" (func $panic))`;
      const run = (body: string) =>
        new Session(module).end(`(module ${imports}
          (elem declare func $tried)
          (func $tried (param anyref) (call $panic))
          (func (export "run") ${body}))`);
      assertStringIncludes(run("(call $panic)"), "as the cell asked");
      run("(drop (call $try (ref.func $tried) (ref.null any)))");
    },

    "an overflow inside a function ends the engine": () => {
      const forever = "(call $work (i32.const -1))";
      const run = (body: string) =>
        new Session(module).end(`(module ${TRY} ${WORK}
          (elem declare func $tried)
          (func $tried (param anyref) (drop ${forever}))
          (func (export "run") ${body}))`);
      const caught = "(drop (call $try (ref.func $tried) (ref.null any)))";
      run(`(drop ${forever})`);
      // The cell returns.
      run(caught);
      // It calls another function, which ends.
      run(`${caught} (drop (call $work (i32.const 1)))`);
    },

    "a trap of the cell after a function ends the cell only": () => {
      const session = new Session(module);
      const [kind] = session.fail(`(module ${WORK}
        (func (export "run") (drop (call $work (i32.const 1))) unreachable))`);
      assertEquals(kind, "Unreachable");
      assertEquals(session.run('(module (func (export "run")))'), "");
    },

    "a function that runs a cell ends the engine": () => {
      const err = new Session(module).end(`
        (module (import "lang" "nest" (func $nest))
          (func (export "run") (call $nest)))`);
      assertStringIncludes(err, "a function of the language runs a cell");
    },
  };
}
