// The frames of a trap as this browser gives them, in modules made from the text
// above each one, by `wasm-tools parse`.

import { assert, assertEquals } from "@std/assert";
import { makeWasmHost, OK, TRAP } from "../wasm_host.ts";
import { WasmMemory } from "../wasm_memory.ts";

// (module $"input 1" (func $"g h" (export "g") unreachable))
const INNER = Uint8Array.fromHex(
  "0061736d0100000001040160000003020100070501016700000a05010300000b0017046e61" +
    "6d65000807696e70757420310106010003672068",
);

// (module $"a-b"
//   (import "repl" "g" (func $g))
//   (func (call $g))
//   (func $f (export "run") (call 1)))
const OUTER = Uint8Array.fromHex(
  "0061736d01000000010401600000020a01047265706c016700000303020000070701037275" +
    "6e00020a0b02040010000b040010010b0014046e616d65000403612d620107020001670201" +
    "66",
);

// (module $deep
//   (type $f (func (param anyref)))
//   (import "env" "wasm_try" (func $try (param funcref anyref) (result i32)))
//   (elem declare func $down)
//   (func $down (type $f) (call $down (local.get 0)))
//   (func (export "run") (call $down (ref.null any)))
//   (func (export "caught") (result i32)
//     (call $try (ref.func $down) (ref.null any))))
const DEEP = Uint8Array.fromHex(
  "0061736d0100000001120460016e006002706e017f6000006000017f02100103656e760877" +
    "61736d5f74727900010304030002030710020372756e000206636175676874000309050103" +
    "0001010a18030600200010010b0600d06e10010b0800d201d06e10000b0020046e616d6500" +
    "050464656570010c0200037472790104646f776e040401000166",
);

const [BYTES, SLOTS, OUT, TEXT] = [0, 512, 528, 1024];
const CAP = 1 << 16;

// An engine that is only its memory.
function setup() {
  const buffer = new ArrayBuffer(TEXT + CAP);
  const memory = new WasmMemory(() => buffer);
  const { env } = makeWasmHost({
    engine: () => {
      throw new Error("no engine");
    },
    memory,
    wasi: () => ({}),
    env: () => ({}),
    checkInterrupt: () => false,
  });
  const name = (text: string) => {
    const bytes = new TextEncoder().encode(text);
    memory.bytes(TEXT, bytes.length).set(bytes);
    return [TEXT, bytes.length];
  };
  const lines = (length: number) => {
    assert(length <= CAP);
    return memory.string(TEXT, length).split("\n").slice(0, -1);
  };
  return {
    // The handle of an instance whose import, if it has one, is `value`.
    instantiate: (module: Uint8Array, kind = 0, value = 0): number => {
      memory.bytes(BYTES, module.length).set(module);
      memory.setU32(SLOTS, kind);
      memory.setU32(SLOTS, value, 4);
      const n = WebAssembly.Module.imports(
        new WebAssembly.Module(module.slice()),
      ).length;
      const status = env.wasm_instantiate(BYTES, module.length, SLOTS, n, OUT);
      assertEquals(status, OK);
      return memory.u32(OUT);
    },
    exported: (instance: number, export_: string): number =>
      env.wasm_export(instance, ...name(export_)),
    // The status of the call, and its result or its detail.
    call: (func: number, sig: string): [number, number] => {
      const status = env.wasm_call(func, ...name(sig), OUT);
      return [status, memory.u32(OUT)];
    },
    trace: () =>
      lines(env.wasm_trace(TEXT, CAP)).map((line) => line.split("\t")),
    frames: () => lines(env.wasm_frames(0, TEXT, CAP)),
  };
}

const UNREACHABLE = 0x00;
const CALL = 0x10;

export const cases: Record<string, () => void> = {
  "a trap says the module, the index and the offset of each frame": () => {
    const h = setup();
    const g = h.exported(h.instantiate(INNER), "g");
    const run = h.exported(h.instantiate(OUTER, 1, g), "run");
    assertEquals(h.call(run, ":"), [TRAP, 10]);
    const trace = h.trace();
    assertEquals(
      trace.map(([index, , module, func]) => [index, module, func]),
      [["0", "input 1", "g h"], ["1", "a-b", ""], ["2", "a-b", "f"]],
    );
    const code = [INNER, OUTER, OUTER].map((module, k) =>
      module[parseInt(trace[k][1], 16)]
    );
    assertEquals(code, [UNREACHABLE, CALL, CALL]);
    // The other function has the same frames in its own format. Firefox writes
    // the module there too.
    const [offset, ...name] = h.frames()[0].split(" ");
    assertEquals(offset, trace[0][1]);
    assert(name.join(" ").endsWith("g h"), h.frames()[0]);
  },

  "a stack overflow says more frames than a browser does by itself": () => {
    const h = setup();
    const run = h.exported(h.instantiate(DEEP), "run");
    assertEquals(h.call(run, ":"), [TRAP, 2]);
    const trace = h.trace();
    assert(trace.length > 100, `${trace.length} frames`);
    assertEquals([trace[0][2], trace[0][3]], ["deep", "down"]);
  },

  "an overflow that wasm_try caught is the last trap": () => {
    const h = setup();
    const caught = h.exported(h.instantiate(DEEP), "caught");
    assertEquals(h.trace(), []);
    assertEquals(h.call(caught, ":i"), [OK, 1]);
    const trace = h.trace();
    assert(trace.length > 100, `${trace.length} frames`);
    assertEquals([trace[0][2], trace[0][3]], ["deep", "down"]);
  },

  "the host leaves the way to write a stack as it was": () => {
    // deno-lint-ignore no-explicit-any
    const E = Error as any;
    const before = [E.stackTraceLimit, E.prepareStackTrace];
    const h = setup();
    const run = h.exported(h.instantiate(DEEP), "run");
    assertEquals(h.call(run, ":")[0], TRAP);
    h.trace();
    assertEquals([E.stackTraceLimit, E.prepareStackTrace], before);
  },
};
