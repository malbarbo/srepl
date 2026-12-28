// The toy as a page runs it: its binary is an engine, and the host of `web/`
// runs the cells it makes.

import { makeWasi } from "../../web/wasi.ts";
import { makeWasmHost } from "../../web/wasm_host.ts";
import { WasmMemory } from "../../web/wasm_memory.ts";

// deno-lint-ignore no-explicit-any
type Env = Record<string, (...args: any[]) => any>;

export interface Options {
  // The input that is about to run, counted from 1, and how many times the
  // cells asked for a Stop since it was read. Returns `true` for a Stop.
  stop?(input: number, asked: number): boolean;
  // Changes the imports of the engine, whose memory is `memory`.
  wrap?(env: Env, memory: WasmMemory): Env;
  // Called before each input is read.
  before?(input: number): void;
}

// Counts the handles that the engine got from the host and did not drop.
export function countHandles(): { live(): number; wrap(env: Env): Env } {
  let live = 0;
  return {
    live: () => live,
    wrap: (env) => ({
      ...env,
      wasm_instantiate: (p, len, slots, n, out) => {
        const status = env.wasm_instantiate(p, len, slots, n, out);
        if (status === 0) live++;
        return status;
      },
      wasm_export: (instance, p, len) => {
        const handle = env.wasm_export(instance, p, len);
        if (handle !== 0) live++;
        return handle;
      },
      wasm_drop: (handle) => {
        live--;
        env.wasm_drop(handle);
      },
    }),
  };
}

export interface Ran {
  out: string;
  err: string;
  code: number;
}

export interface Loaded {
  exports: WebAssembly.Exports;
  memory: WasmMemory;
  // What the engine wrote so far, which the caller may take.
  ran: Ran;
}

// An instance of the engine, with a line of stdin for each input.
export function load(
  module: WebAssembly.Module,
  inputs: string[] = [],
  options: Options = {},
): Loaded {
  const ran: Ran = { out: "", err: "", code: 0 };
  let read = 0;
  let asked = 0;
  const checkInterrupt = () => options.stop?.(read, ++asked) ?? false;
  const none = () => {
    throw new Error("the toy has no scene");
  };
  const memory = new WasmMemory(() =>
    (instance.exports.memory as WebAssembly.Memory).buffer
  );
  const host = makeWasmHost({
    engine: () => instance,
    memory,
    wasi: () => wasi as unknown as Env,
    env: () => ({ draw_svg: none }),
    checkInterrupt,
  });
  const wasi = makeWasi({
    // The memory of the cell while one of its calls runs.
    memory: new WasmMemory(host.buffer),
    write: (fd, text) => {
      if (fd === 1) ran.out += text;
      else ran.err += text;
    },
    readStdin: () => {
      options.before?.(read + 1);
      asked = 0;
      return read < inputs.length ? inputs[read++] + "\n" : "";
    },
    session: {
      read: none,
      begin: none,
      write: none,
      close: none,
      readable: none,
      waiting: none,
      writable: none,
      hungUp: none,
      stopped: none,
      seen: none,
      wait: none,
    },
    bug: (detail) => {
      throw new Error(detail);
    },
  });
  const env: Env = {
    ...host.env,
    check_interrupt: () => checkInterrupt() ? 1 : 0,
  };
  const instance: WebAssembly.Instance = new WebAssembly.Instance(module, {
    env: options.wrap?.(env, memory) ?? env,
    wasi_snapshot_preview1: wasi,
  });
  return { exports: instance.exports, memory, ran };
}

// Runs the engine with a line of stdin for each input.
export function run(
  module: WebAssembly.Module,
  inputs: string[],
  options: Options = {},
): Ran {
  const { exports, ran } = load(module, inputs, options);
  try {
    (exports._start as () => void)();
  } catch (e) {
    const exit = /^proc_exit\((\d+)\)$/.exec((e as Error).message);
    if (!exit) throw e;
    ran.code = Number(exit[1]);
  }
  return ran;
}
