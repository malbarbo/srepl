// The runtime of the browser, on the host of simplecode. `make test-web` builds
// what TOY_WASM and TOY_LISTS name.

import { deepStrictEqual as assertEquals, ok } from "node:assert/strict";
import { run } from "./engine.ts";

const module = new WebAssembly.Module(
  Deno.readFileSync(Deno.env.get("TOY_WASM")!),
);

interface List {
  inputs: string[];
  output: string;
}

Deno.test("an input means its phrases one after the other", () => {
  const lists: List[] = JSON.parse(
    Deno.readTextFileSync(Deno.env.get("TOY_LISTS")!),
  );
  ok(lists.length > 150, `${lists.length} lists`);
  for (const { inputs, output } of lists) {
    assertEquals(
      run(module, inputs),
      { out: output, err: "", code: 0 },
      inputs.join("\n"),
    );
  }
});

Deno.test("a failure ends the input only", () => {
  const { out, err } = run(module, [
    "var x = 1; let y = 1",
    "x = 2; let y = 2; x; fail; x = 3",
    "def f() -> Int = 1 + f(); f()",
    "x; y",
    "z",
  ]);
  assertEquals(out, "2\n2\n1\n");
  assertEquals(err, "failed\nstack overflow\nerror: there is no `z`\n");
});

// Each function calls the one before it twice, so the last never ends.
const forever = ["fn f() -> Int = 1"].concat(
  Array(60).fill("fn f() -> Int = f() + f()"),
).join("; ");

Deno.test("a Stop ends the input that runs, and the next one runs", () => {
  const { out, err } = run(module, [forever, "1; f()", "2"], {
    stop: (input, asked) => input === 2 && asked > 1000,
  });
  assertEquals(out, "1\n2\n");
  assertEquals(err, "interrupted\n");
});

Deno.test("a Stop ends an input that shows a value", () => {
  // Each record has the one before it twice, so the last shows 2^40 numbers.
  const types = ["type T0(n: Int); let a = T0(1)"];
  for (let i = 0; i < 40; i++) {
    types.push(`type T${i + 1}(l: T${i}, r: T${i}); let a = T${i + 1}(a, a)`);
  }
  const { err } = run(module, [types.join("; "), "a"], {
    stop: (input, asked) => input === 2 && asked > 100,
  });
  assertEquals(err, "interrupted\n");
});

Deno.test("a Stop is one also when the host does not know the trap", () => {
  const { err } = run(module, [forever, "f()"], {
    stop: (input, asked) => input === 2 && asked > 1000,
    wrap: (env, memory) => ({
      ...env,
      wasm_call: (func, sig, len, vals) => {
        const status = env.wasm_call(func, sig, len, vals);
        if (status === 1) memory.setU64(vals, 0n);
        return status;
      },
    }),
  });
  assertEquals(err, "interrupted\n");
});

Deno.test("a trap of the program after no Stop is not one", () => {
  const { err } = run(module, ["fail"], { stop: () => false });
  assertEquals(err, "failed\n");
});

Deno.test("a cell that does not link says why", () => {
  const { err, code } = run(module, ["1"], {
    wrap: (env) => ({
      ...env,
      wasm_instantiate: (p, len, slots, n, out) =>
        env.wasm_instantiate(p, len, slots, n - 1, out),
    }),
  });
  assertEquals(err, 'Error: Broken("0 imports for 1")\n');
  assertEquals(code, 1);
});

Deno.test("the host keeps only what is published", () => {
  let live = 0;
  const counts: number[] = [];
  const inputs = ["var x = 1", ...Array(20).fill("x = x + 1; x"), "let y = 1"];
  run(module, inputs, {
    before: () => counts.push(live),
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
  });
  // The runtime publishes five names, and then come `x` and `y`.
  assertEquals(counts, [5, ...Array(21).fill(6), 7]);
});

Deno.test("the prompt answers its commands and ends", () => {
  const { out, err, code } = run(
    module,
    ["let x = (1", "+ 2)", ":type x", "x"]
      .concat([":quit", "4"]),
  );
  assertEquals({ out, err, code }, { out: "Int\n3\n", err: "", code: 0 });
});
