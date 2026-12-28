// Measures a session of the toy in Deno and, if CHROMIUM names a browser, in a
// page of it. `make measure` runs it.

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

// The processes of the browser with the profile `profile`, and their commands.
function processesOf(profile: string): { pid: number; command: string }[] {
  const found = [];
  for (const { name } of Deno.readDirSync("/proc")) {
    if (!/^\d+$/.test(name)) continue;
    try {
      const command = Deno.readTextFileSync(`/proc/${name}/cmdline`);
      if (command.includes(profile)) found.push({ pid: Number(name), command });
    } catch {
      // The process ended, or is not ours to read.
    }
  }
  return found;
}

// The memory of the processes that run pages, in KiB.
function residentOfPages(profile: string): number {
  return processesOf(profile)
    .filter(({ command }) => command.includes("--type=renderer"))
    .reduce((total, { pid }) => total + residentOf(pid), 0);
}

async function inBrowser(browser: string): Promise<string> {
  const built = await new Deno.Command(Deno.execPath(), {
    args: [
      "bundle",
      "--config",
      new URL("../../web/deno.json", import.meta.url).pathname,
      new URL("./page.ts", import.meta.url).pathname,
    ],
  }).output();
  if (!built.success) throw new Error(new TextDecoder().decode(built.stderr));
  const script = new TextDecoder().decode(built.stdout);
  const profile = Deno.makeTempDirSync();
  const done = Promise.withResolvers<string>();
  const page = `<!DOCTYPE html><script type="module">${
    script.replaceAll("</script", "<\\/script")
  }</script>`;
  const server = Deno.serve(
    { port: 0, hostname: "127.0.0.1", onListen: () => {} },
    async (request) => {
      switch (new URL(request.url).pathname) {
        case "/":
          return new Response(page, {
            headers: { "content-type": "text/html" },
          });
        case "/toy.wasm":
          return new Response(wasm, {
            headers: { "content-type": "application/wasm" },
          });
        case "/inputs":
          return new Response(inputs);
        case "/resident":
          return new Response(`${residentOfPages(profile)}`);
        case "/done":
          done.resolve(await request.text());
          return new Response();
        default:
          return new Response(null, { status: 404 });
      }
    },
  );
  const chromium = new Deno.Command(browser, {
    args: [
      "--headless",
      "--no-first-run",
      `--user-data-dir=${profile}`,
      `http://127.0.0.1:${server.addr.port}/`,
    ],
    stdout: "null",
    stderr: "null",
  }).spawn();
  const late = setTimeout(
    () => done.reject(new Error("the page took too long")),
    60_000,
  );
  try {
    return await done.promise;
  } finally {
    clearTimeout(late);
    chromium.kill();
    await chromium.status;
    // The other processes of the browser end after it, and write to the profile
    // until then.
    while (processesOf(profile).length > 0) {
      await new Promise((resolve) => setTimeout(resolve, 10));
    }
    await server.shutdown();
    Deno.removeSync(profile, { recursive: true });
  }
}

const module = new WebAssembly.Module(wasm);
const lines = inputs.trim().split("\n");
console.log(
  "deno",
  JSON.stringify(measure(module, lines, () => residentOf(Deno.pid))),
);
const browser = Deno.env.get("CHROMIUM");
if (browser) console.log("chromium", await inBrowser(browser));
else console.log("chromium: skipped, since CHROMIUM is not set");
