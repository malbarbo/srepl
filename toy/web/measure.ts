// Measures a session of the toy in Deno and, if CHROMIUM names a browser, in a
// page of it. `make measure` runs it.

import { inChromium, processesOf } from "../../web/tests/chromium.ts";
import { measure } from "./session.ts";

const wasm = Deno.readFileSync(Deno.env.get("TOY_WASM")!);
const inputs = Deno.readTextFileSync(
  new URL("../examples/measure.txt", import.meta.url),
);

// The resident memory of a process, in KiB.
function residentOf(pid: number): number {
  const status = Deno.readTextFileSync(`/proc/${pid}/status`);
  return Number(/^VmRSS:\s*(\d+)/m.exec(status)?.[1] ?? 0);
}

// The memory of the processes that run pages, in KiB.
function residentOfPages(profile: string): number {
  return processesOf(profile)
    .filter(({ command }) => command.includes("--type=renderer"))
    .reduce((total, { pid }) => total + residentOf(pid), 0);
}

function answer(path: string, profile: string): BodyInit | null {
  switch (path) {
    case "/toy.wasm":
      return wasm;
    case "/inputs":
      return inputs;
    case "/resident":
      return `${residentOfPages(profile)}`;
    default:
      return null;
  }
}

const module = new WebAssembly.Module(wasm);
const lines = inputs.trim().split("\n");
console.log(
  "deno",
  JSON.stringify(measure(module, lines, () => residentOf(Deno.pid))),
);
const browser = Deno.env.get("CHROMIUM");
if (browser) {
  const page = new URL("./page.ts", import.meta.url);
  console.log("chromium", await inChromium(browser, page, answer));
} else console.log("chromium: skipped, since CHROMIUM is not set");
