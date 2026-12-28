// The exports of `page!`, over the toy (toy/examples/page.rs), as a page calls
// them.

import {
  assert,
  assertEquals,
  assertStringIncludes,
  assertThrows,
} from "@std/assert";
import { load, type Options } from "./engine.ts";

const encoder = new TextEncoder();
const [RAN, FAILED, QUIT] = [0, 1, 2];

type Export = (...args: number[]) => number;

// The engine, with a text where an export takes or gives an address.
export class Page {
  private readonly loaded;

  constructor(module: WebAssembly.Module, options: Options = {}) {
    this.loaded = load(module, [], options);
    (this.loaded.exports._initialize as (() => void) | undefined)?.();
  }

  // Calls the export `name`. A text goes as its address and its length.
  call(name: string, ...args: (number | string | Uint8Array)[]): number {
    const { exports, memory } = this.loaded;
    const buffers: [number, number][] = [];
    const numbers = args.flatMap((arg) => {
      if (typeof arg === "number") return [arg];
      const bytes = typeof arg === "string" ? encoder.encode(arg) : arg;
      const at = (exports.string_allocate as Export)(bytes.length);
      memory.bytes(at, bytes.length).set(bytes);
      buffers.push([at, bytes.length]);
      return [at, bytes.length];
    });
    const answer = (exports[name] as Export)(...numbers);
    for (const buffer of buffers) {
      (exports.string_deallocate as Export)(...buffer);
    }
    return answer;
  }

  // The text that the export answers, or null for 0.
  text(name: string, ...args: (number | string)[]): string | null {
    const at = this.call(name, ...args);
    if (at === 0) return null;
    const text = this.loaded.memory.cstr(at);
    (this.loaded.exports.cstr_deallocate as Export)(at);
    return text;
  }

  // What the engine wrote since the last call.
  written(): { out: string; err: string } {
    const { out, err } = this.loaded.ran;
    this.loaded.ran.out = this.loaded.ran.err = "";
    return { out, err };
  }

  u32(at: number): number {
    return this.loaded.memory.u32(at);
  }

  get size(): number {
    return (this.loaded.exports.memory as WebAssembly.Memory).buffer.byteLength;
  }
}

export function cases(module: WebAssembly.Module): Record<string, () => void> {
  // A page with a session.
  const open = (code = "", config = ""): [Page, number] => {
    const page = new Page(module);
    return [page, page.call("repl_new", code, config)];
  };

  return {
    "a session has the code of the page": () => {
      const [page, repl] = open("let x = 20; x + 1");
      assertEquals(page.written(), { out: "21\n", err: "" });
      assertEquals(page.call("repl_run", repl, "x + 22"), RAN);
      assertEquals(page.written(), { out: "42\n", err: "" });
      page.call("repl_destroy", repl);
    },

    "a code that is refused gives no session": () => {
      const [page, repl] = open("z");
      assertEquals(repl, 0);
      assertEquals(page.written(), {
        out: "",
        err: "error: there is no `z`\n",
      });
      // The page gives the 0 back, and opens a session with no code.
      page.call("repl_destroy", repl);
      const empty = page.call("repl_new", "", "");
      assertEquals(page.call("repl_run", empty, "1"), RAN);
      assertEquals(page.written().out, "1\n");
    },

    "an input runs, fails or ends the session": () => {
      const [page, repl] = open();
      assertEquals(page.call("repl_run", repl, "let é = 1"), FAILED);
      page.written();
      assertEquals(page.call("repl_run", repl, "fail"), FAILED);
      assertEquals(page.written(), { out: "", err: "failed\n" });
      assertEquals(page.call("repl_run", repl, ":quit"), QUIT);
    },

    "a command shows its text on stdout and its error on stderr": () => {
      const [page, repl] = open("let x = 1");
      assertEquals(page.call("repl_run", repl, ":type x"), RAN);
      assertEquals(page.written(), { out: "Int\n", err: "" });
      assertEquals(page.call("repl_run", repl, ":type"), FAILED);
      assertEquals(page.written(), {
        out: "",
        err: "The :type command takes an expression.\n",
      });
    },

    "Enter runs the input or opens a line": () => {
      const [page, repl] = open();
      assertEquals(page.call("repl_ready", repl, "(1", 2), 2);
      assertEquals(page.call("repl_ready", repl, "(1", 0), 0);
      assertEquals(page.call("repl_ready", repl, "(1)", 3), -1);
    },

    "Tab gives the candidates and where they start": () => {
      const [page, repl] = open("let abc = 1; let abd = 2");
      assertEquals(
        page.text("repl_complete", repl, "1 + ab", 6),
        "c 4\nabc\nabd",
      );
      assertEquals(page.text("repl_complete", repl, ":ty", 3), "c 0\n:type ");
      assertEquals(page.text("repl_complete", repl, "zz", 2), null);
      // Byte 2 is inside the `é`, so the cursor is before it.
      assertEquals(page.text("repl_complete", repl, "1éab", 2), null);
      assertEquals(page.text("repl_complete", repl, "éab", 4), "c 2\nabc\nabd");
    },

    "Tab gives the spaces of an indentation": () => {
      const [page, repl] = open();
      assertEquals(page.text("repl_complete", repl, "", 0), "i 2");
    },

    "a format is a text, or none after its error": () => {
      const page = new Page(module);
      assertEquals(page.text("format", " 1 + ação \n\n"), "1 + ação\n");
      assertEquals(page.text("format", "(1"), null);
      assertEquals(page.written().err, "error: a parenthesis is open\n");
    },

    "a text with a NUL is an error": () => {
      const page = new Page(module);
      assertEquals(page.text("format", "a\0b"), null);
      assertStringIncludes(page.written().err, "NUL");
    },

    "a text that is not UTF-8 runs with the replacement character": () => {
      const [page, repl] = open();
      const status = page.call("repl_run", repl, new Uint8Array([0xff]));
      assertEquals(status, FAILED);
      assertStringIncludes(page.written().err, "\ufffd");
    },

    "the coverage is empty when all ran, and none when nothing was measured":
      () => {
        const coverage = (code: string, config: string) => {
          const [page, repl] = open(code, config);
          return page.text("repl_coverage", repl);
        };
        assertEquals(coverage("1", "level=3 coverage=true"), "");
        assertEquals(coverage("1", "coverage=false"), null);
        assertEquals(coverage("1", "coverage uncoverage=true"), null);
        assertEquals(coverage(" ", "coverage=true"), null);
      },

    "the version and the fonts need no session": () => {
      const page = new Page(module);
      assertEquals(page.text("version"), "toy 0.1.0");
      const face = page.call("font_face", 0);
      assertEquals([page.u32(face + 16), page.u32(face + 20)], [700, 1]);
      assertEquals(page.call("font_face", 1), 0);
    },

    "the language starts before the first export runs": () => {
      const page = new Page(module);
      assertThrows(
        () => page.call("repl_run", 0, "1"),
        WebAssembly.RuntimeError,
      );
      assertStringIncludes(page.written().err, "the toy broke: ");
    },

    "the end of a session drops what the host kept for it": () => {
      let live = 0;
      const page = new Page(module, {
        wrap: (env) => ({
          ...env,
          wasm_export: (instance, name, len) => {
            const handle = env.wasm_export(instance, name, len);
            if (handle !== 0) live++;
            return handle;
          },
          wasm_instantiate: (p, len, slots, n, out) => {
            const status = env.wasm_instantiate(p, len, slots, n, out);
            if (status === 0) live++;
            return status;
          },
          wasm_drop: (handle) => {
            live--;
            env.wasm_drop(handle);
          },
        }),
      });
      const repl = page.call("repl_new", "let x = 1", "");
      assert(live > 0);
      page.call("repl_destroy", repl);
      assertEquals(live, 0);
    },

    "the memory of a text is given back": () => {
      const page = new Page(module);
      const text = "1".padStart(100_000);
      const round = () => {
        page.text("format", text + ")");
        page.text("format", ")" + text);
      };
      round();
      const before = page.size;
      for (let i = 0; i < 50; i++) round();
      assertEquals(page.size, before);
    },
  };
}
