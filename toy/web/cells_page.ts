import { report } from "../../web/tests/script.ts";
import { cases } from "./cells.ts";

report(cases(await WebAssembly.compileStreaming(fetch("/cells.wasm"))));
