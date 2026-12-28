import { test } from "../../web/tests/chromium.ts";
import { cases } from "./cells.ts";

const wasm = Deno.readFileSync(
  `${Deno.env.get("TOY_EXAMPLES")}/cells.wasm`,
);
// `make test-web` gives a debug build, and `make test-web-release` the other.
const lost = Deno.env.get("TOY_RELEASE") ? 0 : 16;

test(
  cases(new WebAssembly.Module(wasm), lost),
  new URL("./cells_page.ts", import.meta.url),
  (path) => path === "/cells.wasm" ? wasm : path === "/lost" ? `${lost}` : null,
);
