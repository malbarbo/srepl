// The runtime of the browser on cells written by hand (toy/examples/cells.rs).

import { assert, assertEquals } from "@std/assert";
import { Page } from "./exports.ts";

const [RAN, FAILED] = [0, 1];

// A session, whose cells are in the text format.
class Session {
  private readonly page;
  private readonly repl;

  constructor(module: WebAssembly.Module) {
    this.page = new Page(module);
    this.repl = this.page.call("repl_new", "", "");
  }

  // Runs a cell that returns, and gives what it wrote.
  run(cell: string): string {
    const status = this.page.call("repl_run", this.repl, cell);
    const { out, err } = this.page.written();
    assertEquals([status, err], [RAN, ""]);
    return out;
  }

  // Runs a cell that does not return, and gives the lines that say why.
  fail(cell: string): string[] {
    const status = this.page.call("repl_run", this.repl, cell);
    const { err } = this.page.written();
    assertEquals(status, FAILED);
    return err.trimEnd().split("\n");
  }
}

export function cases(module: WebAssembly.Module): Record<string, () => void> {
  return {
    "a trap says the cell, the function and the offset of each frame": () => {
      const session = new Session(module);
      session.run(`;; g
        (module $"input 1"
          (func $"g h" (export "g") unreachable)
          (func (export "run")))`);
      const [kind, ...frames] = session.fail(`
        (module $"a-b"
          (import "repl" "g" (func $g))
          (func (call $g))
          (func $run (export "run") (call 1)))`);
      assertEquals(kind, "Unreachable");
      assertEquals(
        frames.slice(0, 3).map((frame) => frame.replace(/\d+\)$/, "_)")),
        [
          'Some("input 1") Some("g h") Some(0) Some(_)',
          'Some("a-b") None Some(1) Some(_)',
          'Some("a-b") Some("run") Some(2) Some(_)',
        ],
      );
    },

    "a stack overflow says more frames than a browser does by itself": () => {
      const [kind, ...frames] = new Session(module).fail(`
        (module $deep (func $down (export "run") (call $down)))`);
      assertEquals(kind, "StackOverflow");
      assert(frames.length > 100, `${frames.length} frames`);
      assert(frames[0].startsWith('Some("deep") Some("down") Some(0) '));
    },
  };
}
