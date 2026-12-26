// The page that measure.ts opens in a browser.

import { measure } from "./session.ts";

// The engine runs without a pause, so the page asks its server while it waits.
function ask(path: string, body = ""): string {
  const request = new XMLHttpRequest();
  request.open("POST", path, false);
  request.send(body);
  return request.responseText;
}

try {
  const module = await WebAssembly.compileStreaming(fetch("/toy.wasm"));
  const inputs = ask("/inputs").trim().split("\n");
  const measured = measure(module, inputs, () => Number(ask("/resident")));
  ask("/done", JSON.stringify(measured));
} catch (e) {
  ask("/done", `${e}`);
}
