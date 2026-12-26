// A session of many inputs, for measure.ts to run in Deno and in a page.

import { run } from "./engine.ts";

export interface Measured {
  // The milliseconds of an input, from its text to the end of its cell, and
  // the part of them in the instantiation and in the call of the cell.
  each: number;
  instantiate: number;
  call: number;
  // The KiB that an input adds to the memory of the process.
  memory: number;
}

const COUNT = 1000;

// Measures the session. `resident` answers the memory of the process, in KiB.
export function measure(
  module: WebAssembly.Module,
  lines: string[],
  resident: () => number,
): Measured {
  const inputs = Array.from(
    { length: COUNT },
    (_, i) => lines[i % lines.length],
  );
  let start = 0;
  let end = 0;
  let before = 0;
  let after = 0;
  const spent = { wasm_instantiate: 0, wasm_call: 0 };
  const { err } = run(module, inputs, {
    before: (input) => {
      if (input === 1) {
        spent.wasm_instantiate = spent.wasm_call = 0;
        before = resident();
        start = performance.now();
      } else if (input === COUNT + 1) {
        end = performance.now();
        after = resident();
      }
    },
    wrap: (env) => {
      const timed = (name: keyof typeof spent) => (...args: number[]) => {
        const start = performance.now();
        const status = env[name](...args);
        spent[name] += performance.now() - start;
        return status;
      };
      return {
        ...env,
        wasm_instantiate: timed("wasm_instantiate"),
        wasm_call: timed("wasm_call"),
      };
    },
  });
  if (err !== "") throw new Error(err);
  return {
    each: (end - start) / COUNT,
    instantiate: spent.wasm_instantiate / COUNT,
    call: spent.wasm_call / COUNT,
    memory: (after - before) / COUNT,
  };
}
