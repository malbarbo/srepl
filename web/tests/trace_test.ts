import { test } from "./chromium.ts";
import { cases } from "./trace.ts";

test(cases, new URL("./trace_page.ts", import.meta.url));
