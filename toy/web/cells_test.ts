import { test } from "../../web/tests/chromium.ts";
import { cases } from "./cells.ts";

const wasm = Deno.readFileSync(
  `${Deno.env.get("TOY_EXAMPLES")}/cells.wasm`,
);

test(
  cases(new WebAssembly.Module(wasm)),
  new URL("./cells_page.ts", import.meta.url),
  (path) => path === "/cells.wasm" ? wasm : null,
);
