import { report } from "../../web/tests/script.ts";
import { cases } from "./exports.ts";

report(cases(await WebAssembly.compileStreaming(fetch("/page.wasm"))));
