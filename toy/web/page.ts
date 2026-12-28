// The page that measure.ts opens in a browser.

import { ask, done } from "../../web/tests/script.ts";
import { measure } from "./session.ts";

try {
  const module = await WebAssembly.compileStreaming(fetch("/toy.wasm"));
  const inputs = ask("/inputs").trim().split("\n");
  const measured = measure(module, inputs, () => Number(ask("/resident")));
  done(JSON.stringify(measured));
} catch (e) {
  done(`${e}`);
}
