import { assertEquals, assertStringIncludes, assertThrows } from "@std/assert";
import {
  ERROR,
  EXIT,
  makeWasmHost,
  OK,
  TRAP,
  wasmFrames,
  wasmTrace,
} from "../wasm_host.ts";
import { MemoryFault, WasmMemory } from "../wasm_memory.ts";

// A module an engine might make, from this text (wasm-tools parse):
//
// (module
//  (import "wasi_snapshot_preview1" "proc_exit" (func $exit (param i32)))
//  (import "wasi_snapshot_preview1" "fd_write"
//    (func $w (param i32 i32 i32 i32) (result i32)))
//  (import "env" "check_interrupt" (func $ci (result i32)))
//  (import "host" "g" (global $g i32))
//  (memory (export "memory") 1)
//  (data (i32.const 16) "hi\n")
//  (func (export "add") (param i32 i32) (result i32)
//    local.get 0 local.get 1 i32.add global.get $g i32.add)
//  (func (export "trap") unreachable)
//  (func (export "bye") (param i32) local.get 0 call $exit)
//  (func (export "say") (result i32)
//    (i32.store (i32.const 0) (i32.const 16))
//    (i32.store (i32.const 4) (i32.const 3))
//    (call $w (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 8)))
//  (func (export "stop") (result i32) call $ci))
const GUEST = new Uint8Array([
  0,
  97,
  115,
  109,
  1,
  0,
  0,
  0,
  1,
  26,
  5,
  96,
  1,
  127,
  0,
  96,
  4,
  127,
  127,
  127,
  127,
  1,
  127,
  96,
  0,
  1,
  127,
  96,
  2,
  127,
  127,
  1,
  127,
  96,
  0,
  0,
  2,
  102,
  4,
  22,
  119,
  97,
  115,
  105,
  95,
  115,
  110,
  97,
  112,
  115,
  104,
  111,
  116,
  95,
  112,
  114,
  101,
  118,
  105,
  101,
  119,
  49,
  9,
  112,
  114,
  111,
  99,
  95,
  101,
  120,
  105,
  116,
  0,
  0,
  22,
  119,
  97,
  115,
  105,
  95,
  115,
  110,
  97,
  112,
  115,
  104,
  111,
  116,
  95,
  112,
  114,
  101,
  118,
  105,
  101,
  119,
  49,
  8,
  102,
  100,
  95,
  119,
  114,
  105,
  116,
  101,
  0,
  1,
  3,
  101,
  110,
  118,
  15,
  99,
  104,
  101,
  99,
  107,
  95,
  105,
  110,
  116,
  101,
  114,
  114,
  117,
  112,
  116,
  0,
  2,
  4,
  104,
  111,
  115,
  116,
  1,
  103,
  3,
  127,
  0,
  3,
  6,
  5,
  3,
  4,
  0,
  2,
  2,
  5,
  3,
  1,
  0,
  1,
  7,
  42,
  6,
  6,
  109,
  101,
  109,
  111,
  114,
  121,
  2,
  0,
  3,
  97,
  100,
  100,
  0,
  3,
  4,
  116,
  114,
  97,
  112,
  0,
  4,
  3,
  98,
  121,
  101,
  0,
  5,
  3,
  115,
  97,
  121,
  0,
  6,
  4,
  115,
  116,
  111,
  112,
  0,
  7,
  10,
  55,
  5,
  10,
  0,
  32,
  0,
  32,
  1,
  106,
  35,
  0,
  106,
  11,
  3,
  0,
  0,
  11,
  6,
  0,
  32,
  0,
  16,
  0,
  11,
  26,
  0,
  65,
  0,
  65,
  16,
  54,
  2,
  0,
  65,
  4,
  65,
  3,
  54,
  2,
  0,
  65,
  1,
  65,
  0,
  65,
  1,
  65,
  8,
  16,
  1,
  11,
  4,
  0,
  16,
  2,
  11,
  11,
  9,
  1,
  0,
  65,
  16,
  11,
  3,
  104,
  105,
  10,
  0,
  27,
  4,
  110,
  97,
  109,
  101,
  1,
  14,
  3,
  0,
  4,
  101,
  120,
  105,
  116,
  1,
  1,
  119,
  2,
  2,
  99,
  105,
  7,
  4,
  1,
  0,
  1,
  103,
]);

// The engine: a memory, `(module (memory (export "memory") 1))`.
const ENGINE = new Uint8Array([
  0,
  97,
  115,
  109,
  1,
  0,
  0,
  0,
  5,
  3,
  1,
  0,
  1,
  7,
  10,
  1,
  6,
  109,
  101,
  109,
  111,
  114,
  121,
  2,
  0,
]);

// A module that draws an image on the memory it imports, as a cell may
// do:
//
// (module
//  (import "m" "memory" (memory 1))
//  (import "env" "draw_svg" (func $d (param i32 i32)))
//  (data (i32.const 32) "<svg/>")
//  (func (export "draw") (call $d (i32.const 32) (i32.const 6))))
const DRAW = new Uint8Array([
  0,
  97,
  115,
  109,
  1,
  0,
  0,
  0,
  1,
  9,
  2,
  96,
  2,
  127,
  127,
  0,
  96,
  0,
  0,
  2,
  28,
  2,
  1,
  109,
  6,
  109,
  101,
  109,
  111,
  114,
  121,
  2,
  0,
  1,
  3,
  101,
  110,
  118,
  8,
  100,
  114,
  97,
  119,
  95,
  115,
  118,
  103,
  0,
  0,
  3,
  2,
  1,
  1,
  7,
  8,
  1,
  4,
  100,
  114,
  97,
  119,
  0,
  1,
  10,
  10,
  1,
  8,
  0,
  65,
  32,
  65,
  6,
  16,
  0,
  11,
  11,
  12,
  1,
  0,
  65,
  32,
  11,
  6,
  60,
  115,
  118,
  103,
  47,
  62,
  0,
  11,
  4,
  110,
  97,
  109,
  101,
  1,
  4,
  1,
  0,
  1,
  100,
]);

// A module that calls env.wasm_try (wasm-tools parse):
//
// (module
//  (import "env" "wasm_try" (func $try (param funcref anyref) (result i32)))
//  (import "wasi_snapshot_preview1" "proc_exit" (func $exit (param i32)))
//  (func $forever (param i32) (result i32)
//    (i32.add (i32.const 1) (call $forever (local.get 0))))
//  (func $deep (param anyref) (drop (call $forever (i32.const 0))))
//  (func $ok (param anyref))
//  (func $bye (param anyref) (call $exit (i32.const 7)))
//  (func $trap (param anyref) unreachable)
//  (elem declare func $deep $ok $bye $trap)
//  (func (export "overflow") (result i32)
//    (call $try (ref.func $deep) (ref.null any)))
//  (func (export "ok") (result i32) (call $try (ref.func $ok) (ref.null any)))
//  (func (export "bye") (result i32) (call $try (ref.func $bye) (ref.null any)))
//  (func (export "trap") (result i32)
//    (call $try (ref.func $trap) (ref.null any))))
const TRY = new Uint8Array([
  0,
  97,
  115,
  109,
  1,
  0,
  0,
  0,
  1,
  24,
  5,
  96,
  2,
  112,
  110,
  1,
  127,
  96,
  1,
  127,
  0,
  96,
  1,
  127,
  1,
  127,
  96,
  1,
  110,
  0,
  96,
  0,
  1,
  127,
  2,
  51,
  2,
  3,
  101,
  110,
  118,
  8,
  119,
  97,
  115,
  109,
  95,
  116,
  114,
  121,
  0,
  0,
  22,
  119,
  97,
  115,
  105,
  95,
  115,
  110,
  97,
  112,
  115,
  104,
  111,
  116,
  95,
  112,
  114,
  101,
  118,
  105,
  101,
  119,
  49,
  9,
  112,
  114,
  111,
  99,
  95,
  101,
  120,
  105,
  116,
  0,
  1,
  3,
  10,
  9,
  2,
  3,
  3,
  3,
  3,
  4,
  4,
  4,
  4,
  7,
  30,
  4,
  8,
  111,
  118,
  101,
  114,
  102,
  108,
  111,
  119,
  0,
  7,
  2,
  111,
  107,
  0,
  8,
  3,
  98,
  121,
  101,
  0,
  9,
  4,
  116,
  114,
  97,
  112,
  0,
  10,
  9,
  8,
  1,
  3,
  0,
  4,
  3,
  4,
  5,
  6,
  10,
  69,
  9,
  9,
  0,
  65,
  1,
  32,
  0,
  16,
  2,
  106,
  11,
  7,
  0,
  65,
  0,
  16,
  2,
  26,
  11,
  2,
  0,
  11,
  6,
  0,
  65,
  7,
  16,
  1,
  11,
  3,
  0,
  0,
  11,
  8,
  0,
  210,
  3,
  208,
  110,
  16,
  0,
  11,
  8,
  0,
  210,
  4,
  208,
  110,
  16,
  0,
  11,
  8,
  0,
  210,
  5,
  208,
  110,
  16,
  0,
  11,
  8,
  0,
  210,
  6,
  208,
  110,
  16,
  0,
  11,
  0,
  49,
  4,
  110,
  97,
  109,
  101,
  1,
  42,
  7,
  0,
  3,
  116,
  114,
  121,
  1,
  4,
  101,
  120,
  105,
  116,
  2,
  7,
  102,
  111,
  114,
  101,
  118,
  101,
  114,
  3,
  4,
  100,
  101,
  101,
  112,
  4,
  2,
  111,
  107,
  5,
  3,
  98,
  121,
  101,
  6,
  4,
  116,
  114,
  97,
  112,
]);

// Where the test puts things in the engine's memory.
const [BYTES, SLOTS, OUT, NAME, SIG, VALS] = [1024, 64, 96, 128, 160, 192];

function setup() {
  const engine = new WebAssembly.Instance(new WebAssembly.Module(ENGINE));
  const memory = engine.exports.memory as WebAssembly.Memory;
  let stop = false;
  const written: string[] = [];
  const svgs: string[] = [];
  let draw_svg = (p: number, len: number): unknown =>
    svgs.push(
      new TextDecoder().decode(new Uint8Array(host.buffer(), p, len)),
    );
  const host = makeWasmHost({
    engine: () => engine,
    memory: new WasmMemory(() => memory.buffer),
    // fd_write as the engine's WASI does it: on the memory the host says.
    wasi: () => ({
      fd_write: (_fd: number, iovs: number, _n: number, nw: number) => {
        const v = new DataView(host.buffer());
        const [p, len] = [v.getUint32(iovs, true), v.getUint32(iovs + 4, true)];
        written.push(
          new TextDecoder().decode(new Uint8Array(host.buffer(), p, len)),
        );
        v.setUint32(nw, len, true);
        return 0;
      },
    }),
    // draw_svg as the engine's env does it: on the memory the host says.
    env: () => ({
      draw_svg: (p: number, len: number) => draw_svg(p, len),
    }),
    checkInterrupt: () => stop,
  });
  const env = host.env;
  const view = () => new DataView(memory.buffer);
  const put = (at: number, s: string) => {
    const b = new TextEncoder().encode(s);
    new Uint8Array(memory.buffer, at, b.length).set(b);
    return [at, b.length];
  };
  // The guest, its g a constant 100 (or the default, of which there is
  // none); the status.
  const make = (g = 2) => {
    new Uint8Array(memory.buffer, BYTES, GUEST.length).set(GUEST);
    for (let k = 0; k < 4; k++) {
      view().setUint32(SLOTS + 8 * k, k === 3 ? g : 0, true);
      view().setInt32(SLOTS + 8 * k + 4, k === 3 ? 100 : 0, true);
    }
    return env.wasm_instantiate(BYTES, GUEST.length, SLOTS, 4, OUT);
  };
  // The guest's handle.
  const instantiate = () => {
    assertEquals(make(), OK);
    return view().getUint32(OUT, true);
  };
  const exp = (inst: number, name: string) =>
    env.wasm_export(inst, ...put(NAME, name)) as number;
  const call = (f: number, sig: string, args: number[] = []) => {
    args.forEach((a, k) => view().setBigInt64(VALS + 8 * k, BigInt(a), true));
    const st = env.wasm_call(f, ...put(SIG, sig), VALS);
    return [st, Number(view().getBigInt64(VALS, true))];
  };
  const error = () => {
    const n = env.wasm_error(512, 256) as number;
    return new TextDecoder().decode(new Uint8Array(memory.buffer, 512, n));
  };
  // DRAW on the memory of the guest `inst`: its handle.
  const draw = (inst: number) => {
    new Uint8Array(memory.buffer, BYTES, DRAW.length).set(DRAW);
    view().setUint32(SLOTS, 1, true);
    view().setInt32(SLOTS + 4, exp(inst, "memory"), true);
    view().setUint32(SLOTS + 8, 0, true);
    assertEquals(env.wasm_instantiate(BYTES, DRAW.length, SLOTS, 2, OUT), OK);
    return view().getUint32(OUT, true);
  };
  // TRY, with the defaults for its imports: its handle.
  const instantiateTry = () => {
    new Uint8Array(memory.buffer, BYTES, TRY.length).set(TRY);
    for (let k = 0; k < 2; k++) view().setBigUint64(SLOTS + 8 * k, 0n, true);
    assertEquals(env.wasm_instantiate(BYTES, TRY.length, SLOTS, 2, OUT), OK);
    return view().getUint32(OUT, true);
  };
  return {
    env,
    make,
    draw,
    instantiateTry,
    svgs,
    instantiate,
    exp,
    call,
    error,
    written,
    setStop: (s: boolean) => (stop = s),
    setDraw: (f: typeof draw_svg) => (draw_svg = f),
  };
}

Deno.test("an instance runs its exports, with a global the host made", () => {
  const h = setup();
  const inst = h.instantiate();
  assertEquals(h.call(h.exp(inst, "add"), "ii:i", [2, 3]), [OK, 105]);
  assertEquals(h.exp(inst, "nothing"), 0);
});

Deno.test("WASI reads the memory the module exports", () => {
  const h = setup();
  const inst = h.instantiate();
  assertEquals(h.call(h.exp(inst, "say"), ":i"), [OK, 0]);
  assertEquals(h.written, ["hi\n"]);
});

Deno.test("draw_svg reads the memory the module imports", () => {
  const h = setup();
  const d = h.draw(h.instantiate());
  assertEquals(h.call(h.exp(d, "draw"), ""), [OK, 0]);
  assertEquals(h.svgs, ["<svg/>"]);
});

Deno.test("draw_svg traps at an address outside the memory", () => {
  const h = setup();
  const memory = new WasmMemory(() => new ArrayBuffer(4));
  h.setDraw((p, len) => memory.string(p, len));
  const d = h.draw(h.instantiate());
  assertEquals(h.call(h.exp(d, "draw"), ""), [TRAP, 3]);
});

Deno.test("a trap and an exit stop the call with their status", () => {
  const h = setup();
  const inst = h.instantiate();
  assertEquals(h.call(h.exp(inst, "trap"), ""), [TRAP, 10]);
  assertStringIncludes(h.error(), "unreachable");
  assertEquals(h.call(h.exp(inst, "bye"), "i", [7]), [EXIT, 7]);
  // and the instance goes on
  assertEquals(h.call(h.exp(inst, "add"), "ii:i", [1, 1]), [OK, 102]);
});

Deno.test("the module's check_interrupt is the Stop", () => {
  const h = setup();
  const stop = h.exp(h.instantiate(), "stop");
  assertEquals(h.call(stop, ":i"), [OK, 0]);
  h.setStop(true);
  assertEquals(h.call(stop, ":i"), [OK, 1]);
});

Deno.test("a dropped handle is gone, and its number is not reused", () => {
  const h = setup();
  const inst = h.instantiate();
  const add = h.exp(inst, "add");
  h.env.wasm_drop(add);
  assertEquals(h.call(add, "ii:i", [1, 1])[0], ERROR);
  assertEquals(h.exp(inst, "add") > add, true);
});

Deno.test("an import with no default is an error", () => {
  const h = setup();
  assertEquals(h.make(0), ERROR);
  assertEquals(h.error(), "host.g: no default");
});

Deno.test("an address past the module's memory is -1, past the engine's a fault", () => {
  const h = setup();
  const mem = h.exp(h.instantiate(), "memory");
  // 2^31, as it reaches JS from the engine: a negative i32.
  const far = -(2 ** 31);
  assertEquals(h.env.wasm_memory_read(mem, far, BYTES, 4), -1);
  assertEquals(h.env.wasm_memory_write(mem, far, BYTES, 4), -1);
  assertEquals(h.env.wasm_memory_read(mem, 0, BYTES, 4), 0);
  assertThrows(() => h.env.wasm_memory_read(mem, 0, far, 4), MemoryFault);
  assertThrows(() => h.env.wasm_export(0, far, 4), MemoryFault);
});

Deno.test("wasm_try returns 1 after a stack overflow, and the module goes on", () => {
  const h = setup();
  const inst = h.instantiateTry();
  assertEquals(h.call(h.exp(inst, "ok"), ":i"), [OK, 0]);
  assertEquals(h.call(h.exp(inst, "overflow"), ":i"), [OK, 1]);
  assertEquals(h.call(h.exp(inst, "overflow"), ":i"), [OK, 1]);
  assertEquals(h.call(h.exp(inst, "ok"), ":i"), [OK, 0]);
});

Deno.test("an exit and a trap go through wasm_try", () => {
  const h = setup();
  const inst = h.instantiateTry();
  assertEquals(h.call(h.exp(inst, "bye"), ":i"), [EXIT, 7]);
  assertEquals(h.call(h.exp(inst, "trap"), ":i"), [TRAP, 10]);
});

Deno.test("the frames of V8, SpiderMonkey and JavaScriptCore", () => {
  const v8 = [
    "RangeError: Maximum call stack size exceeded",
    "    at main.f (wasm://wasm/main-0a1b2c3d:wasm-function[3]:0xbe)",
    "    at wasm://wasm/main-0a1b2c3d:wasm-function[4]:0xd6",
    "    at run (file:///host.js:9:84)",
  ].join("\n");
  assertEquals(wasmFrames(v8), "be f\nd6 \n");
  // V8 gives a function with no name that of its module.
  const named = [
    "    at a (wasm://wasm/a-0a1b2c3d:wasm-function[3]:0xbe)",
    "    at a.a (wasm://wasm/a-0a1b2c3d:wasm-function[4]:0xd6)",
  ].join("\n");
  assertEquals(wasmFrames(named), "be a\nd6 a\n");
  assertEquals(wasmTrace(named), "3\tbe\ta\t\n4\td6\ta\ta\n");
  const firefox = [
    "f@http://127.0.0.1/host.js line 25 > WebAssembly.Module:wasm-function[3]:0xbe",
    "@http://127.0.0.1/host.js line 25 > WebAssembly.Module:wasm-function[4]:0xd6",
    "run@http://127.0.0.1/host.js:9:84",
  ].join("\n");
  assertEquals(wasmFrames(firefox), "be f\nd6 \n");
  const jsc = ["f@wasm-function[3]", "run@http://127.0.0.1/host.js:9:84"]
    .join("\n");
  assertEquals(wasmFrames(jsc), "- f\n");
});

Deno.test("the trace of V8, SpiderMonkey and JavaScriptCore", () => {
  const trace = (...stack: string[]) => wasmTrace(stack.join("\n"));
  assertEquals(
    trace(
      "RuntimeError: unreachable",
      "    at input 3.g h.i (wasm://wasm/input 3-6afe592e:wasm-function[2]:0x2c)",
      "    at a-b (wasm://wasm/a-b-bfb3eb72:wasm-function[1]:0x27)",
      "    at a:b.f\tg (wasm://wasm/a:b-2229bf92:wasm-function[0]:0x22)",
      "    at f.g (wasm://wasm/677c63ce:wasm-function[4]:0x2c)",
      "    at wasm://wasm/677c63ce:wasm-function[5]:0x27",
      "    at run (file:///host.js:9:84)",
    ),
    "2\t2c\tinput 3\tg h.i\n1\t27\ta-b\t\n0\t22\ta:b\tf g\n" +
      "4\t2c\t\tf.g\n5\t27\t\t\n",
  );
  const at = "http://127.0.0.1/host.js line 25 > WebAssembly.Module";
  assertEquals(
    trace(
      `input 3.g h.i@${at}:wasm-function[2]:0x2c`,
      `a-b.@${at}:wasm-function[1]:0x27`,
      `f@${at}:wasm-function[4]:0x2c`,
      `@${at}:wasm-function[5]:0x27`,
      "run@http://127.0.0.1/host.js:9:84",
    ),
    "2\t2c\tinput 3\tg h.i\n1\t27\ta-b\t\n4\t2c\t\tf\n5\t27\t\t\n",
  );
  assertEquals(
    trace("f@wasm-function[3]", "run@http://127.0.0.1/host.js:9:84"),
    "3\t\t\tf\n",
  );
});
