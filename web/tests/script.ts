// What a script that chromium.ts runs uses to talk to it.

// Requests `path` without a pause, since the engine runs without one.
export function ask(path: string, body = ""): string {
  const request = new XMLHttpRequest();
  request.open("POST", path, false);
  request.send(body);
  return request.responseText;
}

// Ends the page, with its text.
export function done(text: string): void {
  ask("/done", text);
}

// Runs the cases, and ends the page with how many passed or with what failed.
export function report(cases: Record<string, () => void>): void {
  const failed = [];
  for (const [name, run] of Object.entries(cases)) {
    try {
      run();
    } catch (e) {
      // Only V8 has the message in the stack.
      failed.push(`${name}: ${e}\n${(e as Error).stack}`);
    }
  }
  done(
    failed.length > 0
      ? failed.join("\n")
      : `${Object.keys(cases).length} passed`,
  );
}
