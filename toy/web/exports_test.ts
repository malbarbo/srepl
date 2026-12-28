import { test } from "../../web/tests/chromium.ts";
import { cases } from "./exports.ts";

const wasm = Deno.readFileSync(
  `${Deno.env.get("TOY_EXAMPLES")}/page.wasm`,
);

test(
  cases(new WebAssembly.Module(wasm)),
  new URL("./exports_page.ts", import.meta.url),
  (path) => path === "/page.wasm" ? wasm : null,
);
