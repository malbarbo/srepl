// The `env.wasm_*` imports: an engine that compiles the user's code to
// WebAssembly hands the modules it makes to the host, which instantiates and
// runs them with the JS API. Nothing here knows a language; docs/host.md says
// what each primitive does.
//
// The modules use the engine's own WASI and env.draw_svg: the same
// descriptors, the same stdin, the same session of a scene, the same images.
// Only the memory differs, so `buffer` is the memory of the module whose
// call of these is running, and the engine's otherwise. The WasmMemory that
// the WASI and the env get reads it.
//
// The imports here read and write the engine's memory only through
// `memory`, which checks every address (see wasm_memory.ts), and a module's
// through a WasmMemory of its own.

import { MemoryFault, WasmMemory } from "./wasm_memory.ts";

// The status of a call or an instantiation. STOP is for a host that stops a
// call itself; this one leaves the Stop to the module's check_interrupt.
export const [OK, TRAP, EXIT, STOP, ERROR] = [0, 1, 3, 4, 5];
const ENOSYS = 52;
const encoder = new TextEncoder();

// The code of a trap (docs/host.md) by the message of V8, then of SpiderMonkey.
const TRAPS: [RegExp, number][] = [
  [/^Maximum call stack size exceeded|^too much recursion/, 2],
  [/^memory access out of bounds|^index out of bounds/, 3],
  [/^(divide|remainder) by zero|^integer divide by zero/, 4],
  [/^(integer overflow|divide result unrepresentable)/, 5],
  [/^(float unrepresentable|invalid conversion to integer)/, 6],
  [
    /^null function or function signature mismatch|^indirect call signature mismatch/,
    7,
  ],
  [/^indirect call to null/, 8],
  [/^table index is out of bounds/, 9],
  [/^unreachable/, 10],
];

// A wasm frame of a stack of V8, SpiderMonkey and JavaScriptCore: its name,
// its index, and the offset in the module of the first two.
const V8_FRAME =
  /^\s*at (?:(.+) \()?wasm:\/\/wasm\/(.*):wasm-function\[(\d+)\]:0x([0-9a-f]+)\)?$/;
const FIREFOX_FRAME =
  /^(.*?)@.* > WebAssembly\.Module:wasm-function\[(\d+)\]:0x([0-9a-f]+)$/;
const JSC_FRAME = /^(.*?)@wasm-function\[(\d+)\]$/;

interface WasmFrame {
  index: string;
  // In hex. JavaScriptCore does not say it.
  offset: string;
  // The name of the module, and that of the function. Each is empty when the
  // module does not give it, or the browser does not say it.
  module: string;
  func: string;
  // The name as wasm_frames writes it: in SpiderMonkey with the module, and in
  // V8 that of the module for a function with no name.
  name: string;
}

function parseFrame(line: string): WasmFrame | null {
  const v8 = V8_FRAME.exec(line);
  if (v8) {
    const [, full = "", url, index, offset] = v8;
    // The hash comes after the name of the module, and alone if it has none.
    const module = /^(.*)-[0-9a-f]+$/.exec(url)?.[1] ?? "";
    const name = module !== "" && full.startsWith(`${module}.`)
      ? full.slice(module.length + 1)
      : full;
    return { index, offset, module, func: full === module ? "" : name, name };
  }
  const firefox = FIREFOX_FRAME.exec(line);
  if (firefox) {
    const [, name, index, offset] = firefox;
    // The name of a module has no `.`, which docs/host.md asks of it.
    const dot = name.indexOf(".");
    const module = name.slice(0, Math.max(dot, 0));
    return { index, offset, module, func: name.slice(dot + 1), name };
  }
  const jsc = JSC_FRAME.exec(line);
  if (!jsc) return null;
  const [, name, index] = jsc;
  return { index, offset: "", module: "", func: name, name };
}

const parseStack = (stack: string | undefined): WasmFrame[] =>
  (stack ?? "").split("\n").flatMap((line) => parseFrame(line) ?? []);

// The wasm frames of a stack, a line each: the offset, or a `-`, and the name.
export function wasmFrames(stack: string | undefined): string {
  return parseStack(stack)
    .map(({ offset, name }) => `${offset || "-"} ${name}\n`)
    .join("");
}

// The wasm frames of a stack, a line each, with its fields between tabs: the
// index of the function, the offset, the module and the function.
export function wasmTrace(stack: string | undefined): string {
  return parseStack(stack)
    .map(({ index, offset, module, func }) =>
      [index, offset, module, func]
        .map((field) => field.replaceAll("\t", " "))
        .join("\t") + "\n"
    )
    .join("");
}

// Firefox and Chromium read these, and Safari the first.
// deno-lint-ignore no-explicit-any
const E = Error as any;

// Runs `f`, whose errors keep up to 1,000 frames. Chromium keeps 10 by itself,
// and Firefox at most 128.
function withFrames<T>(f: () => T): T {
  const limit = E.stackTraceLimit;
  E.stackTraceLimit = 1000;
  try {
    return f();
  } finally {
    E.stackTraceLimit = limit;
  }
}

// The stack of `e`, as V8 writes it. Deno writes it in its own way, with the
// index 0 in each wasm frame.
function stackOf(e: unknown): string | undefined {
  const before = E.prepareStackTrace;
  E.prepareStackTrace = (error: unknown, sites: unknown[]) =>
    [String(error), ...sites.map((site) => `    at ${site}`)].join("\n");
  try {
    return (e as Error | undefined)?.stack;
  } finally {
    E.prepareStackTrace = before;
  }
}

// Returns `true` if `e` is the stack overflow of V8 or of SpiderMonkey,
// `false` otherwise.
const isOverflow = (e: unknown) =>
  (e instanceof RangeError || e?.constructor?.name === "InternalError") &&
  /^(Maximum call stack|too much recursion)/.test((e as Error).message);

// A function whose only instruction is `unreachable`. A trap of its own
// stops the module's code without a JS exception, which the code could
// catch, or which would run its C++ cleanups. It is made once, as a
// compilation near the end of the stack would overflow it.
const unreachable = new WebAssembly.Instance(
  new WebAssembly.Module(
    new Uint8Array([
      0,
      0x61,
      0x73,
      0x6d,
      1,
      0,
      0,
      0,
      1,
      4,
      1,
      0x60,
      0,
      0,
      3,
      2,
      1,
      0,
      7,
      5,
      1,
      1,
      0x66,
      0,
      0,
      10,
      5,
      1,
      3,
      0,
      0,
      0x0b,
    ]),
  ),
).exports.f as () => void;

// deno-lint-ignore no-explicit-any
type Fn = (...args: any[]) => any;

export interface WasmHostOptions {
  // The engine: its instance, once there is one.
  engine(): WebAssembly.Instance;
  // The engine's memory. Never the one that `buffer` names, which is a
  // module's while one of its calls runs.
  memory: WasmMemory;
  // The engine's WASI imports, which the modules share.
  wasi(): Record<string, Fn>;
  // The engine's env imports: draw_svg, which the modules share too.
  env(): Record<string, Fn>;
  checkInterrupt(): boolean;
}

export function makeWasmHost(options: WasmHostOptions) {
  // Handles count from 1 and are never reused; 0 is nothing, and the
  // instance 0 is the engine.
  const handles: unknown[] = [null];
  let current: WebAssembly.Memory | null = null; // of the WASI call running
  let error = "";
  // What the last trap threw. Its frames are written only when the engine asks,
  // which costs more than the trap.
  let trap: { thrown: unknown } | { stack: string | undefined } = {
    stack: undefined,
  };
  // The stack of the last trap. The text takes the place of the error, which
  // keeps the instance that threw it and the memory of its session.
  const trapStack = (): string | undefined => {
    if ("thrown" in trap) trap = { stack: stackOf(trap.thrown) };
    return trap.stack;
  };
  let exit: number | null = null;
  const stacks: string[] = [];
  const ids = new Map<string, number>();

  const { memory } = options;
  const engineMemory = () =>
    options.engine().exports.memory as WebAssembly.Memory;
  const put = (x: unknown) => handles.push(x) - 1;
  const get = (h: number) => (h > 0 ? handles[h] : undefined);
  // Writes `t` to buf, cap bytes at most; its whole length.
  const text = (t: string, buf: number, cap: number) => {
    const b = encoder.encode(t);
    memory.bytes(buf, Math.min(cap, b.length)).set(b.subarray(0, cap));
    return b.length;
  };
  // `len` bytes of the module memory `mem` at `addr`, or null when `mem` is
  // not a memory or the range is outside it.
  const moduleBytes = (mem: number, addr: number, len: number) => {
    const m = get(mem);
    if (!(m instanceof WebAssembly.Memory)) return null;
    try {
      return new WasmMemory(() => m.buffer).bytes(addr, len);
    } catch (e) {
      if (e instanceof MemoryFault) return null;
      throw e;
    }
  };

  // The status and the detail of what a call or an instantiation threw.
  function failure(e: unknown): [number, number] {
    if (exit !== null) {
      const code = exit;
      exit = null;
      return [EXIT, code];
    }
    const err = e as Error | undefined;
    error = err?.message ?? String(e);
    trap = { thrown: e };
    if (e instanceof WebAssembly.RuntimeError || isOverflow(e)) {
      return [TRAP, TRAPS.find(([re]) => re.test(error))?.[1] ?? 0];
    }
    // The module gave an address outside its memory to a function of the host.
    if (e instanceof MemoryFault) return [TRAP, 3];
    if (e instanceof WebAssembly.Exception) {
      error = "uncaught wasm exception";
      return [TRAP, 0];
    }
    return [ERROR, 0];
  }

  // The engine's function `f` on `mem`, or on the memory the instance
  // `own()` exports.
  function onMemory(
    f: Fn,
    mem: WebAssembly.Memory | null,
    own: () => WebAssembly.Instance | null,
  ): Fn {
    return (...args) => {
      const before = current;
      current = mem ?? (own()?.exports.memory as WebAssembly.Memory);
      try {
        return f(...args);
      } finally {
        current = before;
      }
    };
  }

  // The engine's WASI function `name`, as onMemory.
  function wasi(
    name: string,
    mem: WebAssembly.Memory | null,
    own: () => WebAssembly.Instance | null,
  ): Fn {
    if (name === "proc_exit") {
      return (code: number) => {
        exit = code;
        unreachable();
      };
    }
    // One the engine's WASI lacks answers ENOSYS: a module's libc imports
    // what it may call, and most programs call none of it.
    return onMemory(options.wasi()[name] ?? (() => ENOSYS), mem, own);
  }

  function wasm_stack(): number {
    const key = wasmFrames(withFrames(() => new Error()).stack);
    let id = ids.get(key);
    if (id === undefined) {
      id = stacks.push(key);
      ids.set(key, id);
    }
    return id;
  }

  // Calls `f` with `x`, and returns 0, or 1 when a stack overflow ended the
  // call, so the module goes on after it. An exit, a Stop or any other
  // error goes on to the call of the module. An exit comes first, as the
  // unreachable of proc_exit can overflow the stack. The overflow is the last
  // trap, so a function that the module calls next can read its frames.
  function wasm_try(f: Fn, x: unknown): number {
    try {
      f(x);
      return 0;
    } catch (e) {
      if (exit === null && isOverflow(e)) {
        trap = { thrown: e };
        return 1;
      }
      throw e;
    }
  }

  const env: Record<string, Fn> = {
    wasm_instantiate(
      p: number,
      len: number,
      slots: number,
      n: number,
      out: number,
    ): number {
      let module: WebAssembly.Module;
      try {
        module = new WebAssembly.Module(memory.bytes(p, len).slice());
      } catch (e) {
        error = (e as Error).message;
        return ERROR;
      }
      const decl = WebAssembly.Module.imports(module);
      if (decl.length !== n) {
        error = `${n} imports for ${decl.length}`;
        return ERROR;
      }
      const slot = (k: number) => {
        const v = memory.view(slots, 8, 8 * k);
        return [v.getUint32(0, true), v.getInt32(4, true)];
      };
      const mem = decl.map((d, k) =>
        d.kind === "memory" && slot(k)[0] === 1 ? get(slot(k)[1]) : undefined
      ).find((m) => m instanceof WebAssembly.Memory) as
        | WebAssembly.Memory
        | undefined;
      let own: WebAssembly.Instance | null = null;
      // With no prototype, or a name such as `toString` would be there already.
      const imports: Record<string, Record<string, unknown>> = Object.create(
        null,
      );
      for (const [k, d] of decl.entries()) {
        const [kind, value] = slot(k);
        let x: unknown;
        if (kind === 0) {
          if (d.module === "wasi_snapshot_preview1") {
            x = wasi(d.name, mem ?? null, () => own);
          } else if (d.module === "env" && d.name === "check_interrupt") {
            x = () => (options.checkInterrupt() ? 1 : 0);
          } else if (d.module === "env" && d.name === "wasm_stack") {
            x = wasm_stack;
          } else if (d.module === "env" && d.name === "wasm_try") {
            x = wasm_try;
          } else if (d.module === "env" && d.name === "draw_svg") {
            x = onMemory(options.env().draw_svg, mem ?? null, () => own);
          }
        } else if (kind === 1) x = get(value);
        else {
          x = new WebAssembly.Global(
            { value: "i32", mutable: kind === 3 },
            value,
          );
          memory.setU32(slots, put(x), 8 * k + 4);
        }
        if (x === undefined) {
          error = `${d.module}.${d.name}: ${
            kind ? `no handle ${value}` : "no default"
          }`;
          return ERROR;
        }
        const m = (imports[d.module] ??= Object.create(null));
        if (d.name in m && m[d.name] !== x) {
          error = `${d.module}.${d.name}: two values`;
          return ERROR;
        }
        m[d.name] = x;
      }
      try {
        own = withFrames(() =>
          new WebAssembly.Instance(module, imports as WebAssembly.Imports)
        );
        memory.setU32(out, put(own));
        return OK;
      } catch (e) {
        const [st, d] = failure(e);
        memory.setU32(out, d);
        return st;
      }
    },

    wasm_export(inst: number, p: number, len: number): number {
      const i = inst === 0 ? options.engine() : get(inst);
      const x = i instanceof WebAssembly.Instance
        ? i.exports[memory.string(p, len)]
        : undefined;
      return x === undefined ? 0 : put(x);
    },

    wasm_call(func: number, sp: number, slen: number, vals: number): number {
      const f = get(func);
      if (typeof f !== "function") {
        error = `no function ${func}`;
        return ERROR;
      }
      const [ps, rs = ""] = memory.string(sp, slen).split(":");
      // The call can grow the engine's memory, which detaches a view, so the
      // results get a view of their own.
      const size = 8 * Math.max(ps.length, rs.length, 1);
      let v = memory.view(vals, size);
      const args = [...ps].map((c, k) => {
        const at = 8 * k;
        if (c === "i") return v.getInt32(at, true);
        if (c === "j") return v.getBigInt64(at, true);
        if (c === "f") return v.getFloat32(at, true);
        if (c === "d") return v.getFloat64(at, true);
        return get(v.getUint32(at, true)) ?? null;
      });
      let r;
      try {
        r = withFrames(() => f(...args));
      } catch (e) {
        const [st, d] = failure(e);
        memory.setU64(vals, BigInt(d >>> 0));
        return st;
      }
      v = memory.view(vals, size);
      [...rs].forEach((c, k) => {
        const x = rs.length > 1 ? r[k] : r;
        const at = 8 * k;
        v.setBigUint64(at, 0n, true);
        if (c === "i") v.setInt32(at, x, true);
        else if (c === "j") v.setBigInt64(at, x, true);
        else if (c === "f") v.setFloat32(at, x, true);
        else if (c === "d") v.setFloat64(at, x, true);
        else v.setUint32(at, x === null ? 0 : put(x), true);
      });
      return OK;
    },

    wasm_error: (buf: number, cap: number) => text(error, buf, cap),
    wasm_frames: (id: number, buf: number, cap: number) =>
      text(id ? (stacks[id - 1] ?? "") : wasmFrames(trapStack()), buf, cap),
    wasm_trace: (buf: number, cap: number) =>
      text(wasmTrace(trapStack()), buf, cap),

    wasm_memory_read(
      mem: number,
      addr: number,
      dst: number,
      len: number,
    ): number {
      const from = moduleBytes(mem, addr, len);
      if (!from) return -1;
      memory.bytes(dst, len).set(from);
      return 0;
    },

    wasm_memory_write(
      mem: number,
      addr: number,
      src: number,
      len: number,
    ): number {
      const to = moduleBytes(mem, addr, len);
      if (!to) return -1;
      to.set(memory.bytes(src, len));
      return 0;
    },

    wasm_drop(h: number): void {
      if (h > 0 && h < handles.length) handles[h] = undefined;
    },
  };

  return {
    env,
    // The memory a WASI call or draw_svg reads: the module's while one of its
    // calls runs.
    buffer: (): ArrayBuffer =>
      (current ?? engineMemory()).buffer as ArrayBuffer,
  };
}
