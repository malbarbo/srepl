import { ask, report } from "../../web/tests/script.ts";
import { cases } from "./cells.ts";

const module = await WebAssembly.compileStreaming(fetch("/cells.wasm"));
report(cases(module, Number(ask("/lost"))));
