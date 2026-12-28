// Runs a script in a page of Chromium, for the tests and `make measure`.

// The processes of the browser with the profile `profile`, and their commands.
export function processesOf(
  profile: string,
): { pid: number; command: string }[] {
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

const SCRIPT = "/script.js";
const DONE = "/done";

// Runs the module `entry` in a worker of a page, as a page runs an engine, and
// returns the text that it gives to `done` of script.ts. `answer` has the
// answers to its other requests, by their path.
export async function inChromium(
  browser: string,
  entry: URL,
  answer: (path: string, profile: string) => BodyInit | null,
): Promise<string> {
  const built = await new Deno.Command(Deno.execPath(), {
    args: [
      "bundle",
      "--config",
      new URL("../deno.json", import.meta.url).pathname,
      entry.pathname,
    ],
  }).output();
  if (!built.success) throw new Error(new TextDecoder().decode(built.stderr));
  const profile = Deno.makeTempDirSync();
  const done = Promise.withResolvers<string>();
  const page = `<!DOCTYPE html><script>
    new Worker("${SCRIPT}", { type: "module" }).onerror = (e) =>
      fetch("${DONE}", { method: "POST", body: "the worker failed: " + e.message });
  </script>`;
  const send = (body: BodyInit, type: string) =>
    new Response(body, { headers: { "content-type": type } });
  const server = Deno.serve(
    { port: 0, hostname: "127.0.0.1", onListen: () => {} },
    async (request) => {
      const path = new URL(request.url).pathname;
      if (path === "/") return send(page, "text/html");
      if (path === SCRIPT) return send(built.stdout, "text/javascript");
      if (path === DONE) {
        done.resolve(await request.text());
        return new Response();
      }
      const body = answer(path, profile);
      if (body === null) return new Response(null, { status: 404 });
      return send(
        body,
        path.endsWith(".wasm") ? "application/wasm" : "text/plain",
      );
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

// Registers `cases` as tests, and one test more, which runs `entry` in the
// browser that CHROMIUM names. `entry` gives the cases to `report` of script.ts.
export function test(
  cases: Record<string, () => void>,
  entry: URL,
  answer: (path: string) => BodyInit | null = () => null,
): void {
  for (const [name, run] of Object.entries(cases)) Deno.test(name, run);
  const browser = Deno.env.get("CHROMIUM");
  const name = `${entry.pathname.split("/").at(-1)} in Chromium`;
  if (!browser) console.log(`${name}: skipped, since CHROMIUM is not set`);
  Deno.test({
    name,
    ignore: !browser,
    fn: async () => {
      const said = await inChromium(browser!, entry, answer);
      const passed = `${Object.keys(cases).length} passed`;
      if (said !== passed) throw new Error(said);
    },
  });
}
