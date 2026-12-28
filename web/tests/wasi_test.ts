// The WASI polyfill, driven the way a WASM module drives it. The tests lay out
// the memory by hand, write the pointers in, and read the return codes back.
// `makeWasi` is a plain factory over an options record, so none of this needs
// an engine.

import { assert, assertEquals, assertThrows } from "@std/assert";
import {
  isEngineFault,
  makeWasi,
  type SessionPipe,
  STDERR,
  STDOUT,
} from "../wasi.ts";
import { MemoryFault, WasmMemory } from "../wasm_memory.ts";

const STDIN = 0;
const ESUCCESS = 0;
const EBADF = 8;
const EINVAL = 28;
const EFAULT = 21;
const EIO = 29;

// Memory map for these tests: the iovec array, then the count of bytes that
// fd_read read, then the buffers of the iovecs.
const IOVS = 0;
const NREAD = 256;
const NWRITTEN = 260;
const DATA = 512;

const decoder = new TextDecoder();

// fd 3 and fd 4 as the worker has them, with nothing shared. The fake holds
// what the room wrote, how much space fd 4 has, and the two ways a session
// ends.
function fakeSession() {
  const state = {
    in: [] as number[],
    out: [] as number[],
    room: 1 << 20,
    stopped: false,
    hungUp: false,
    closes: 0,
  };
  const over = () => state.stopped || state.hungUp;
  const pipe: SessionPipe = {
    read: (max) => new Uint8Array(over() ? [] : state.in.splice(0, max)),
    begin: () => !over(),
    write: (bytes) => {
      if (over()) return -1;
      const n = Math.min(bytes.length, state.room);
      state.out.push(...bytes.subarray(0, n));
      state.room -= n;
      return n;
    },
    close: () => state.closes++,
    readable: () => over() || state.in.length > 0,
    waiting: () => over() ? 0 : state.in.length,
    writable: () => over() || state.room > 0,
    hungUp: over,
    stopped: () => state.stopped,
    seen: () => 0,
    // Nothing else runs on this thread, so a wait only lets time pass.
    wait: () => {},
  };
  return { state, pipe };
}

// A wasi over 1KB of memory that answers readStdin from `lines`, and with ""
// once they run out, as a Stop does.
function harness(
  lines: string[],
  size = 1024,
  extra: { args?: string[]; env?: string[] } = {},
) {
  const memory = new ArrayBuffer(size);
  const pending = [...lines];
  const wrote: { fd: number; text: string }[] = [];
  let asked = 0;
  const session = fakeSession();
  const wasi = makeWasi({
    bug: () => {},
    memory: new WasmMemory(() => memory),
    write: (fd, text) => wrote.push({ fd, text }),
    readStdin: () => {
      asked++;
      return pending.shift() ?? "";
    },
    session: session.pipe,
    ...extra,
  });

  // One fd_read over buffers of the given sizes; returns the bytes it filled.
  const read = (sizes: number[]): Uint8Array => {
    const view = new DataView(memory);
    let ptr = DATA;
    sizes.forEach((size, i) => {
      view.setInt32(IOVS + i * 8, ptr, true);
      view.setInt32(IOVS + i * 8 + 4, size, true);
      ptr += size;
    });
    new Uint8Array(memory, DATA, ptr - DATA).fill(0);
    view.setInt32(NREAD, -1, true);
    const rc = wasi.fd_read(STDIN, IOVS, sizes.length, NREAD);
    assertEquals(rc, ESUCCESS);
    // The buffers lie end to end, so the bytes read are the nread bytes
    // that start at DATA.
    return new Uint8Array(
      memory.slice(DATA, DATA + view.getInt32(NREAD, true)),
    );
  };

  // One fd_write over the given byte runs, an iovec each; returns nwritten.
  const write = (fd: number, chunks: Uint8Array[]): number => {
    const view = new DataView(memory);
    let ptr = DATA;
    chunks.forEach((chunk, i) => {
      view.setInt32(IOVS + i * 8, ptr, true);
      view.setInt32(IOVS + i * 8 + 4, chunk.length, true);
      new Uint8Array(memory, ptr, chunk.length).set(chunk);
      ptr += chunk.length;
    });
    view.setInt32(NWRITTEN, -1, true);
    assertEquals(wasi.fd_write(fd, IOVS, chunks.length, NWRITTEN), ESUCCESS);
    return view.getInt32(NWRITTEN, true);
  };

  return {
    wasi,
    memory,
    session: session.state,
    read,
    write,
    wrote,
    out: () => wrote.filter((w) => w.fd === STDOUT).map((w) => w.text).join(""),
    text: (s: number[]) => decoder.decode(read(s)),
    asked: () => asked,
  };
}

Deno.test("a line the buffers cannot hold is read in pieces, not lost", () => {
  // The engine offers the space it has, and the next read takes what does
  // not fit. A drop would lose the tail of the line, and the program would
  // ask the user for another line.
  const t = harness(["abcdefghij\n"]);
  assertEquals(t.text([4]), "abcd");
  assertEquals(t.text([4]), "efgh");
  assertEquals(t.text([4]), "ij\n");
  assertEquals(t.asked(), 1);
});

Deno.test("the next line is only asked for once the last one is used up", () => {
  const t = harness(["ab\n", "cd\n"]);
  assertEquals(t.text([2]), "ab");
  assertEquals(t.asked(), 1);
  assertEquals(t.text([2]), "\n");
  assertEquals(t.asked(), 1);
  assertEquals(t.text([8]), "cd\n");
  assertEquals(t.asked(), 2);
});

Deno.test("several buffers in one read are filled in order", () => {
  const t = harness(["abcdef\n"]);
  assertEquals(t.text([2, 2, 3]), "abcdef\n");
  assertEquals(t.asked(), 1);
});

Deno.test("a buffer bigger than the line takes the whole line and no more", () => {
  // A read is at most one line, so the program sees the input of the user one
  // line at a time.
  const t = harness(["ab\n", "cd\n"]);
  assertEquals(t.text([64]), "ab\n");
  assertEquals(t.asked(), 1);
});

Deno.test("a character split across two reads comes back whole", () => {
  // The split is in bytes, and "ç" is two bytes. The tail has to keep the
  // second half of the character, in order.
  const t = harness(["ação\n"]);
  const first = t.read([3]);
  const rest = t.read([64]);
  const all = new Uint8Array(first.length + rest.length);
  all.set(first);
  all.set(rest, first.length);
  assertEquals(decoder.decode(all), "ação\n");
});

Deno.test("nothing to read is an end of input", () => {
  // A Stop makes waitForInput return empty. The program gets zero bytes,
  // which it reads as EOF and not as an interruption.
  const t = harness([]);
  assertEquals(t.text([64]), "");
  assertEquals(t.asked(), 1);
});

Deno.test("only stdin can be read", () => {
  const t = harness(["ab\n"]);
  assertEquals(t.wasi.fd_read(1, IOVS, 1, NREAD), EBADF);
  assertEquals(t.asked(), 0);
});

Deno.test("a run that ends mid-line does not feed the next one", () => {
  // The WASM instance outlives a run when the engine is not rebuilt, so the
  // leftover of a line goes away with its run.
  const t = harness(["abcdefghij\n", "xy\n"]);
  assertEquals(t.text([4]), "abcd");
  t.wasi.discardPending();
  assertEquals(t.text([64]), "xy\n");
  assertEquals(t.asked(), 2);
});

// --- random_get ---

Deno.test("a small request is filled with random bytes", () => {
  const t = harness([], 4096);
  assertEquals(t.wasi.random_get(64, 32), ESUCCESS);
  const bytes = new Uint8Array(t.memory, 64, 32);
  // Thirty-two zeros are a one in 2^256 draw, so they mean nothing was
  // written.
  assert(bytes.some((b) => b !== 0));
});

Deno.test("a request past the crypto quota is still filled", () => {
  // getRandomValues refuses more than 65536 bytes at a time, so the polyfill
  // fills a larger span in blocks.
  const t = harness([], 200_000);
  const len = 150_000;
  assertEquals(t.wasi.random_get(8, len), ESUCCESS);
  const bytes = new Uint8Array(t.memory, 8, len);
  // Every 64KB block has to get its own draw, not a copy of the first.
  const block = (i: number) => bytes.slice(i * 65536, i * 65536 + 64).join();
  assert(block(0) !== block(1));
  assert(bytes.subarray(len - 64).some((b) => b !== 0));
});

Deno.test("random_get writes only where it was told to", () => {
  const t = harness([], 200_000);
  new Uint8Array(t.memory).fill(7);
  assertEquals(t.wasi.random_get(8, 100_000), ESUCCESS);
  assertEquals(new Uint8Array(t.memory, 0, 8).join(), "7,7,7,7,7,7,7,7");
  assertEquals(new Uint8Array(t.memory, 100_008, 8).join(), "7,7,7,7,7,7,7,7");
});

Deno.test("asking for nothing is not a failure", () => {
  const t = harness([], 4096);
  assertEquals(t.wasi.random_get(64, 0), ESUCCESS);
});

// --- fd_write ---

const encoder = new TextEncoder();

Deno.test("what is written comes back out on the fd it was written to", () => {
  const t = harness([], 4096);
  t.write(STDOUT, [encoder.encode("oi\n")]);
  t.write(STDERR, [encoder.encode("erro\n")]);
  assertEquals(t.wrote, [
    { fd: STDOUT, text: "oi\n" },
    { fd: STDERR, text: "erro\n" },
  ]);
});

Deno.test("nwritten counts every byte it was given", () => {
  const t = harness([], 4096);
  assertEquals(
    t.write(STDOUT, [encoder.encode("abc"), encoder.encode("de")]),
    5,
  );
});

Deno.test("a character split across two writes is put back together", () => {
  // The output buffer of an engine fills up anywhere, not only where a
  // character ends. A decode of each write alone would turn the halves into
  // two replacement characters, and nothing can rejoin those.
  const t = harness([], 4096);
  const c = encoder.encode("ç");
  t.write(STDOUT, [c.subarray(0, 1)]);
  t.write(STDOUT, [c.subarray(1)]);
  assertEquals(t.out(), "ç");
});

Deno.test("a character split across two buffers of one write", () => {
  const t = harness([], 4096);
  const c = encoder.encode("ação");
  t.write(STDOUT, [c.subarray(0, 2), c.subarray(2)]);
  assertEquals(t.out(), "ação");
});

Deno.test("the two streams do not eat each other's half characters", () => {
  // stdout and stderr interleave, and a byte held back from one must not go
  // to the other.
  const t = harness([], 4096);
  const c = encoder.encode("ç");
  t.write(STDOUT, [c.subarray(0, 1)]);
  t.write(STDERR, [encoder.encode("erro\n")]);
  t.write(STDOUT, [c.subarray(1)]);
  assertEquals(t.wrote.filter((w) => w.fd === STDERR)[0].text, "erro\n");
  assertEquals(t.out(), "ç");
});

Deno.test("half a character does not survive the run that wrote it", () => {
  // The instance outlives the run, as with the half-read line, and the byte
  // would join whatever the next program prints.
  const t = harness([], 4096);
  t.write(STDOUT, [encoder.encode("ç").subarray(0, 1)]);
  t.wasi.discardPending();
  t.write(STDOUT, [encoder.encode("ok")]);
  assertEquals(t.out(), "ok");
});

Deno.test("only stdout and stderr can be written to", () => {
  const t = harness([], 4096);
  assertEquals(t.wasi.fd_write(5, IOVS, 0, NWRITTEN), EBADF);
  assertEquals(t.wrote.length, 0);
});

// --- args_get / environ_get ---

// Reads back `n` pointers of the array and their strings, as a libc does. It
// looks for no terminator, since the polyfill writes none.
function readList(memory: ArrayBuffer, ptr: number, n: number): string[] {
  const view = new DataView(memory);
  const bytes = new Uint8Array(memory);
  const out: string[] = [];
  for (let i = 0; i < n; i++) {
    let p = view.getInt32(ptr + i * 4, true);
    const start = p;
    while (bytes[p] !== 0) p++;
    out.push(decoder.decode(bytes.slice(start, p)));
  }
  return out;
}

Deno.test("the arguments come back the size they were counted", () => {
  const t = harness([], 4096, { args: ["prog", "ação"] });
  const view = new DataView(t.memory);
  assertEquals(t.wasi.args_sizes_get(0, 4), ESUCCESS);
  assertEquals(view.getInt32(0, true), 2);
  // Bytes, not characters. "ação" is six bytes, and each string has a
  // terminator.
  assertEquals(view.getInt32(4, true), 5 + 7);
});

Deno.test("the arguments are written where they were asked for", () => {
  const t = harness([], 4096, { args: ["prog", "ação"] });
  assertEquals(t.wasi.args_get(64, 512), ESUCCESS);
  assertEquals(readList(t.memory, 64, 2), ["prog", "ação"]);
});

Deno.test("args_get writes no pointer past the ones it was counted for", () => {
  // A module allocates exactly argc pointers, as Rust's std does with
  // `Vec::with_capacity(argc)`, so an extra terminator would go outside its
  // buffer. The spec asks for argc pointers and says nothing about a
  // terminator.
  const t = harness([], 4096, { args: ["prog"] });
  new Uint8Array(t.memory).fill(7);
  assertEquals(t.wasi.args_get(64, 512), ESUCCESS);
  assertEquals(readList(t.memory, 64, 1), ["prog"]);
  // The module asked for one pointer, so the next four bytes stay as they
  // were.
  assertEquals(new Uint8Array(t.memory, 68, 4).join(), "7,7,7,7");
});

Deno.test("no arguments writes nothing at all", () => {
  // This happens on every load. argc is 0, and an engine may pass argv = 4,
  // the dangling pointer of an empty Vec, which points at memory the module
  // does not own.
  const t = harness([], 4096, { args: [] });
  new Uint8Array(t.memory).fill(7);
  assertEquals(t.wasi.args_get(4, 1), ESUCCESS);
  assertEquals(
    new Uint8Array(t.memory, 0, 16).join(),
    Array(16).fill(7).join(),
  );
});

Deno.test("the environment comes back the size it was counted", () => {
  const t = harness([], 4096, { env: ["HOME=/", "LANG=pt_BR"] });
  const view = new DataView(t.memory);
  assertEquals(t.wasi.environ_sizes_get(0, 4), ESUCCESS);
  assertEquals(view.getInt32(0, true), 2);
  assertEquals(view.getInt32(4, true), 7 + 11);
});

Deno.test("the environment is written where it was asked for", () => {
  const t = harness([], 4096, { env: ["HOME=/", "LANG=pt_BR"] });
  assertEquals(t.wasi.environ_get(64, 512), ESUCCESS);
  assertEquals(readList(t.memory, 64, 2), ["HOME=/", "LANG=pt_BR"]);
});

Deno.test("environ_get writes no pointer past the ones it was counted for", () => {
  // The same rule as args_get. An engine in Rust runs with
  // RUST_BACKTRACE=1, so it calls environ_get with one variable on every load.
  // wasi-libc asks for count + 1 pointers and zeroes the last one itself, but
  // another module may allocate exactly count.
  const t = harness([], 4096, { env: ["HOME=/"] });
  new Uint8Array(t.memory).fill(7);
  assertEquals(t.wasi.environ_get(64, 512), ESUCCESS);
  assertEquals(readList(t.memory, 64, 1), ["HOME=/"]);
  assertEquals(new Uint8Array(t.memory, 68, 4).join(), "7,7,7,7");
});

Deno.test("no environment is a count of zero, not a failure", () => {
  const t = harness([], 4096);
  const view = new DataView(t.memory);
  assertEquals(t.wasi.environ_sizes_get(0, 4), ESUCCESS);
  assertEquals(view.getInt32(0, true), 0);
  assertEquals(view.getInt32(4, true), 0);
});

// --- clock_time_get ---

const TIME = 64;

Deno.test("the wall clock is the wall clock, in nanoseconds", () => {
  const t = harness([], 4096);
  const before = BigInt(Date.now()) * 1_000_000n;
  assertEquals(t.wasi.clock_time_get(0, 0n, TIME), ESUCCESS);
  const got = new DataView(t.memory).getBigUint64(TIME, true);
  assert(got >= before && got <= BigInt(Date.now() + 1) * 1_000_000n);
});

Deno.test("the monotonic clock does not go backwards", () => {
  const t = harness([], 4096);
  const view = new DataView(t.memory);
  assertEquals(t.wasi.clock_time_get(1, 0n, TIME), ESUCCESS);
  const first = view.getBigUint64(TIME, true);
  assertEquals(t.wasi.clock_time_get(1, 0n, TIME), ESUCCESS);
  assert(view.getBigUint64(TIME, true) >= first);
});

Deno.test("an unknown clock is refused, not answered with a guess", () => {
  const t = harness([], 4096);
  new Uint8Array(t.memory).fill(7);
  assertEquals(t.wasi.clock_time_get(9, 0n, TIME), EINVAL);
  // Nothing is written, so a module that ignores the code sees no time.
  assertEquals(new Uint8Array(t.memory, TIME, 8).join(), "7,7,7,7,7,7,7,7");
});

// --- clock_res_get ---

Deno.test("every clock ticks in milliseconds", () => {
  // Date.now counts whole milliseconds, and a browser coarsens
  // performance.now.
  const t = harness([], 4096);
  const view = new DataView(t.memory);
  for (const clock of [0, 1, 2, 3]) {
    view.setBigUint64(TIME, 0n, true);
    assertEquals(t.wasi.clock_res_get(clock, TIME), ESUCCESS);
    assertEquals(view.getBigUint64(TIME, true), 1_000_000n);
  }
});

Deno.test("an unknown clock has no resolution", () => {
  const t = harness([], 4096);
  new Uint8Array(t.memory).fill(7);
  assertEquals(t.wasi.clock_res_get(9, TIME), EINVAL);
  assertEquals(new Uint8Array(t.memory, TIME, 8).join(), "7,7,7,7,7,7,7,7");
});

// --- fd_fdstat_get ---

Deno.test("the standard streams are terminals", () => {
  // isatty() checks fs_filetype == CHARACTER_DEVICE *and* no seek or tell in
  // fs_rights_base. The struct sits on the module's stack, so the polyfill
  // writes all 24 bytes. Otherwise isatty would read fs_rights_base from
  // whatever the last call left there.
  for (const fd of [STDIN, STDOUT, STDERR]) {
    const t = harness([], 4096);
    new Uint8Array(t.memory).fill(0xff);
    assertEquals(t.wasi.fd_fdstat_get(fd, 64), ESUCCESS);
    const mem = new Uint8Array(t.memory, 64, 24);
    assertEquals(mem[0], 2); // CHARACTER_DEVICE
    assertEquals(mem.slice(1).join(), Array(23).fill(0).join());
    // The next byte is outside the struct and stays as it was.
    assertEquals(new Uint8Array(t.memory, 88, 1)[0], 0xff);
  }
});

Deno.test("the fds of the session have a stat, for fcntl", () => {
  // sinteract's Stage asks fcntl(F_GETFD) whether fd 3 and fd 4 are open,
  // and wasi-libc asks this.
  const t = harness([], 4096);
  new Uint8Array(t.memory).fill(0xff);
  assertEquals(t.wasi.fd_fdstat_get(3, 64), ESUCCESS);
  assertEquals(t.wasi.fd_fdstat_get(4, 64), ESUCCESS);
  assertEquals(
    new Uint8Array(t.memory, 64, 24).join(),
    Array(24).fill(0).join(),
  );
});

Deno.test("no descriptor is a file or a directory to change", () => {
  const t = harness([]);
  const calls = [
    "fd_filestat_set_size",
    "path_create_directory",
    "path_link",
    "path_readlink",
    "path_remove_directory",
    "path_rename",
    "path_symlink",
    "path_unlink_file",
  ] as const;
  for (const name of calls) {
    assertEquals((t.wasi[name] as () => number)(), EBADF, name);
  }
});

Deno.test("nothing but the standard streams and the session has a stat", () => {
  const t = harness([], 4096);
  new Uint8Array(t.memory).fill(0xff);
  assertEquals(t.wasi.fd_fdstat_get(5, 64), EBADF);
  assertEquals(
    new Uint8Array(t.memory, 64, 24).join(),
    Array(24).fill(255).join(),
  );
});

// --- fd 3 and fd 4 ---

const EPIPE = 64;

Deno.test("fd 3 reads what the room wrote, into the first buffer", () => {
  const t = harness([]);
  t.session.in.push(1, 2, 3, 4);
  const view = new DataView(t.memory);
  view.setInt32(IOVS, DATA, true);
  view.setInt32(IOVS + 4, 3, true);
  assertEquals(t.wasi.fd_read(3, IOVS, 1, NREAD), ESUCCESS);
  assertEquals(view.getInt32(NREAD, true), 3);
  assertEquals([...new Uint8Array(t.memory, DATA, 3)], [1, 2, 3]);
});

Deno.test("fd 4 writes what fits, as a pipe", () => {
  const t = harness([]);
  t.session.room = 3;
  assertEquals(t.write(4, [new Uint8Array([1, 2]), new Uint8Array([3, 4])]), 3);
  assertEquals(t.session.out, [1, 2, 3]);
});

Deno.test("fd 4 takes the bytes from the memory the session began with", () => {
  // The first write of a session sends the fonts of the engine, and the
  // engine may grow its memory to do it. A view taken before the growth is
  // detached and would read zero bytes.
  let memory = new ArrayBuffer(1024);
  const { state, pipe } = fakeSession();
  const wasi = makeWasi({
    bug: () => {},
    memory: new WasmMemory(() => memory),
    write: () => {},
    readStdin: () => "",
    session: {
      ...pipe,
      begin: () => {
        memory = memory.transfer(2048);
        return true;
      },
    },
  });
  const view = new DataView(memory);
  view.setInt32(IOVS, DATA, true);
  view.setInt32(IOVS + 4, 2, true);
  new Uint8Array(memory, DATA, 2).set([7, 8]);
  assertEquals(wasi.fd_write(4, IOVS, 1, NWRITTEN), ESUCCESS);
  assertEquals(state.out, [7, 8]);
  assertEquals(new DataView(memory).getInt32(NWRITTEN, true), 2);
});

Deno.test("a write to an ended session is a broken pipe", () => {
  const t = harness([]);
  t.session.stopped = true;
  const view = new DataView(t.memory);
  view.setInt32(IOVS, DATA, true);
  view.setInt32(IOVS + 4, 2, true);
  assertEquals(t.wasi.fd_write(4, IOVS, 1, NWRITTEN), EPIPE);
});

Deno.test("closing fd 4 ends the session, and other closes do nothing", () => {
  const t = harness([]);
  assertEquals(t.wasi.fd_close(3), ESUCCESS);
  assertEquals(t.wasi.fd_close(4), ESUCCESS);
  assertEquals(t.session.closes, 1);
});

// --- poll_oneoff ---

const SUBS = 1024;
const EVENTS = 2048;
const NEVENTS = 4000;

type Sub =
  | { clock: number; ns: number; abs?: boolean }
  | { read: number }
  | { write: number };

// One poll_oneoff of `subs`, whose userdata is its index. Returns the code
// and the events, in the order the host wrote them.
function poll(t: ReturnType<typeof harness>, subs: Sub[]) {
  const view = new DataView(t.memory);
  subs.forEach((sub, i) => {
    const o = SUBS + i * 48;
    new Uint8Array(t.memory, o, 48).fill(0);
    view.setBigUint64(o, BigInt(i), true);
    if ("clock" in sub) {
      view.setUint8(o + 8, 0);
      view.setUint32(o + 16, sub.clock, true);
      view.setBigUint64(o + 24, BigInt(Math.round(sub.ns)), true);
      view.setUint16(o + 40, sub.abs ? 1 : 0, true);
    } else {
      view.setUint8(o + 8, "read" in sub ? 1 : 2);
      view.setUint32(o + 16, "read" in sub ? sub.read : sub.write, true);
    }
  });
  const rc = t.wasi.poll_oneoff(SUBS, EVENTS, subs.length, NEVENTS);
  const n = rc === ESUCCESS ? view.getInt32(NEVENTS, true) : 0;
  const events = Array.from({ length: n }, (_, i) => {
    const o = EVENTS + i * 32;
    return {
      sub: Number(view.getBigUint64(o, true)),
      error: view.getUint16(o + 8, true),
      type: view.getUint8(o + 10),
      nbytes: Number(view.getBigUint64(o + 16, true)),
      hangup: view.getUint16(o + 24, true) === 1,
    };
  });
  return { rc, events };
}

Deno.test("no subscription is an invalid poll", () => {
  assertEquals(poll(harness([], 8192), []).rc, EINVAL);
});

Deno.test("a pointer outside the memory is an error, not a trap", () => {
  const t = harness([], 8192);
  assertEquals(t.wasi.poll_oneoff(1 << 20, EVENTS, 1, NEVENTS), EFAULT);
  assertEquals(poll(t, [{ clock: 1, ns: 0 }]).rc, ESUCCESS);
  assertEquals(t.wasi.poll_oneoff(SUBS, 1 << 20, 1, NEVENTS), EFAULT);
});

Deno.test("a relative clock fires after its timeout, on either clock", () => {
  for (const clock of [0, 1]) {
    const t = harness([], 8192);
    const start = performance.now();
    const { events } = poll(t, [{ clock, ns: 20e6 }]);
    assert(performance.now() - start >= 19);
    assertEquals(events, [{
      sub: 0,
      error: 0,
      type: 0,
      nbytes: 0,
      hangup: false,
    }]);
  }
});

Deno.test("an absolute clock fires at its time", () => {
  const t = harness([], 8192);
  const start = performance.now();
  poll(t, [{ clock: 1, ns: (start + 20) * 1e6, abs: true }]);
  assert(performance.now() - start >= 19);
  const wall = Date.now();
  poll(t, [{ clock: 0, ns: (wall + 20) * 1e6, abs: true }]);
  assert(Date.now() - wall >= 19);
});

Deno.test("fd 3 is ready with its bytes, before the clock", () => {
  const t = harness([], 8192);
  t.session.in.push(1, 2, 3);
  const { events } = poll(t, [{ clock: 0, ns: 1e9 }, { read: 3 }]);
  assertEquals(events, [{
    sub: 1,
    error: 0,
    type: 1,
    nbytes: 3,
    hangup: false,
  }]);
});

Deno.test("every ready subscription gets an event", () => {
  const t = harness([], 8192);
  t.session.in.push(1);
  const { events } = poll(t, [{ read: 3 }, { write: 4 }, { read: 0 }, {
    write: 1,
  }]);
  assertEquals(events.map((e) => e.sub), [0, 1, 2, 3]);
});

Deno.test("a stop fires the clock at once and hangs up fd 3", () => {
  const t = harness([], 8192);
  t.session.stopped = true;
  const start = performance.now();
  const { events } = poll(t, [{ clock: 1, ns: 10e9 }, { read: 3 }]);
  assert(performance.now() - start < 1000);
  assertEquals(events, [
    { sub: 0, error: 0, type: 0, nbytes: 0, hangup: false },
    { sub: 1, error: 0, type: 1, nbytes: 0, hangup: true },
  ]);
});

Deno.test("a full fd 4 is not ready", () => {
  const t = harness([], 8192);
  t.session.room = 0;
  const { events } = poll(t, [{ clock: 1, ns: 1e6 }, { write: 4 }]);
  assertEquals(events.map((e) => e.sub), [0]);
});

Deno.test("an fd the host does not have is an event with its error", () => {
  const t = harness([], 8192);
  const { rc, events } = poll(t, [{ read: 7 }]);
  assertEquals(rc, ESUCCESS);
  assertEquals(events, [{
    sub: 0,
    error: EBADF,
    type: 1,
    nbytes: 0,
    hangup: false,
  }]);
});

// --- addresses: a wasm32 pointer is a u32 ---

// The number JS receives from WebAssembly for the i32 whose bits are `n`.
// Past 2 GiB it is negative.
const asI32 = (n: number) => n | 0;
// Far outside the 1 KB of the harness, and negative once it is an i32.
const OUTSIDE = asI32(0xFFFFFF00);

function iovec(t: ReturnType<typeof harness>, ptr: number, len: number) {
  const view = new DataView(t.memory);
  view.setUint32(IOVS, ptr, true);
  view.setUint32(IOVS + 4, len, true);
}

Deno.test("stdout is written from memory past 2 GiB", () => {
  const HI = 2 ** 31;
  const memory = new ArrayBuffer(HI + 4096);
  const view = new DataView(memory);
  new Uint8Array(memory, HI + 64, 2).set([104, 105]);
  view.setUint32(HI + 16, HI + 64, true);
  view.setUint32(HI + 20, 2, true);
  const wrote: string[] = [];
  const wasi = makeWasi({
    bug: () => {},
    memory: new WasmMemory(() => memory),
    write: (_fd, text) => wrote.push(text),
    readStdin: () => "",
    session: fakeSession().pipe,
  });
  const rc = wasi.fd_write(STDOUT, asI32(HI + 16), 1, asI32(HI + 32));
  assertEquals({ rc, wrote }, { rc: ESUCCESS, wrote: ["hi"] });
  assertEquals(view.getUint32(HI + 32, true), 2);
});

Deno.test("a buffer outside the memory is EFAULT, and nothing is written", () => {
  const t = harness([]);
  iovec(t, OUTSIDE, 8);
  assertEquals(t.wasi.fd_write(STDOUT, IOVS, 1, NWRITTEN), EFAULT);
  assertEquals(t.wrote, []);
});

Deno.test("an nwritten outside the memory is EFAULT before a byte goes out", () => {
  // A check after the write would fail after the text went out, and the
  // engine, told that nothing went out, would write it all again.
  const t = harness([]);
  new Uint8Array(t.memory, DATA, 2).set([104, 105]);
  iovec(t, DATA, 2);
  assertEquals(t.wasi.fd_write(STDOUT, IOVS, 1, OUTSIDE), EFAULT);
  assertEquals(t.wrote, []);
  assertEquals(t.wasi.fd_write(4, IOVS, 1, OUTSIDE), EFAULT);
  assertEquals(t.session.out, []);
});

Deno.test("fd 4 with a bad address begins no session", () => {
  // A session that begins and then faults stays open with nothing written,
  // and the worker throws the instance away.
  let begun = 0;
  const memory = new ArrayBuffer(1024);
  const { pipe } = fakeSession();
  const wasi = makeWasi({
    bug: () => {},
    memory: new WasmMemory(() => memory),
    write: () => {},
    readStdin: () => "",
    session: {
      ...pipe,
      begin: () => {
        begun++;
        return true;
      },
    },
  });
  const view = new DataView(memory);
  view.setUint32(IOVS, DATA, true);
  view.setUint32(IOVS + 4, 2, true);
  assertEquals(wasi.fd_write(4, OUTSIDE, 1, NWRITTEN), EFAULT);
  assertEquals(wasi.fd_write(4, IOVS, 1, OUTSIDE), EFAULT);
  view.setUint32(IOVS, OUTSIDE, true);
  assertEquals(wasi.fd_write(4, IOVS, 1, NWRITTEN), EFAULT);
  assertEquals(begun, 0);
});

Deno.test("a write of no bytes to fd 4 begins no session", () => {
  // The UI learns of a session at its first bytes, so a session with none
  // would stay open on the worker alone.
  let begun = 0;
  const memory = new ArrayBuffer(1024);
  const { pipe } = fakeSession();
  const wasi = makeWasi({
    bug: () => {},
    memory: new WasmMemory(() => memory),
    write: () => {},
    readStdin: () => "",
    session: {
      ...pipe,
      begin: () => {
        begun++;
        return true;
      },
    },
  });
  const view = new DataView(memory);
  view.setUint32(NWRITTEN, 7, true);
  assertEquals(wasi.fd_write(4, IOVS, 0, NWRITTEN), ESUCCESS);
  assertEquals(view.getUint32(NWRITTEN, true), 0);
  view.setUint32(IOVS, DATA, true);
  view.setUint32(IOVS + 4, 0, true);
  view.setUint32(IOVS + 8, DATA, true);
  view.setUint32(IOVS + 12, 0, true);
  assertEquals(wasi.fd_write(4, IOVS, 2, NWRITTEN), ESUCCESS);
  assertEquals(begun, 0);
});

Deno.test("a read of stdin into memory it cannot write asks the user nothing", () => {
  const t = harness(["line"]);
  iovec(t, DATA, 8);
  assertEquals(t.wasi.fd_read(STDIN, IOVS, 1, OUTSIDE), EFAULT);
  iovec(t, OUTSIDE, 8);
  assertEquals(t.wasi.fd_read(STDIN, IOVS, 1, NREAD), EFAULT);
  assertEquals(t.asked(), 0);
});

Deno.test("fd 4 with a buffer outside the memory is EFAULT, not a trap", () => {
  const t = harness([]);
  iovec(t, OUTSIDE, 8);
  assertEquals(t.wasi.fd_write(4, IOVS, 1, NWRITTEN), EFAULT);
  assertEquals(t.session.out, []);
});

Deno.test("fd 3 into memory it cannot write is EFAULT, and no byte is lost", () => {
  const t = harness([]);
  t.session.in.push(1, 2, 3, 4);
  iovec(t, OUTSIDE, 8);
  assertEquals(t.wasi.fd_read(3, IOVS, 1, NREAD), EFAULT);
  iovec(t, DATA, 8);
  assertEquals(t.wasi.fd_read(3, IOVS, 1, OUTSIDE), EFAULT);
  assertEquals(t.session.in, [1, 2, 3, 4]);
});

Deno.test("fd 3 reads into the first buffer with room, past an empty one", () => {
  // A read of 0 bytes is the end of the session, so a read into the empty
  // first iovec would make the engine take a live session for a hung-up one.
  const t = harness([]);
  t.session.in.push(1, 2, 3);
  const view = new DataView(t.memory);
  view.setUint32(IOVS, DATA, true);
  view.setUint32(IOVS + 4, 0, true);
  view.setUint32(IOVS + 8, DATA + 16, true);
  view.setUint32(IOVS + 12, 8, true);
  assertEquals(t.wasi.fd_read(3, IOVS, 2, NREAD), ESUCCESS);
  assertEquals(view.getUint32(NREAD, true), 3);
  assertEquals([...new Uint8Array(t.memory, DATA + 16, 3)], [1, 2, 3]);
});

Deno.test("fd 3 with no buffer at all reads nothing and does not touch the memory", () => {
  const t = harness([]);
  t.session.in.push(1);
  assertEquals(t.wasi.fd_read(3, OUTSIDE, 0, NREAD), ESUCCESS);
  assertEquals(new DataView(t.memory).getUint32(NREAD, true), 0);
  assertEquals(t.session.in, [1]);
});

Deno.test("a stat outside the memory is EFAULT, and the memory is untouched", () => {
  // fill(0, -8, 16) counts from the end, and would zero the last bytes of
  // the memory of the engine without an error.
  const t = harness([]);
  new Uint8Array(t.memory).fill(7);
  assertEquals(t.wasi.fd_fdstat_get(STDOUT, -8), EFAULT);
  assertEquals(t.wasi.fd_fdstat_get(3, -8), EFAULT);
  assert(new Uint8Array(t.memory).every((b) => b === 7));
});

Deno.test("a poll of 2^31 subscriptions is EFAULT, and does not wait", () => {
  const t = harness([]);
  t.session.stopped = true;
  const rc = t.wasi.poll_oneoff(0, 512, asI32(2 ** 31), 1000);
  assertEquals(rc, EFAULT);
});

Deno.test("a poll that could not report its events does not wait for them", () => {
  // The poll writes the events and their count after the wait, so a clock
  // that fired would be lost along with them.
  const t = harness([], 8192);
  let waits = 0;
  const wasi = makeWasi({
    bug: () => {},
    memory: new WasmMemory(() => t.memory),
    write: () => {},
    readStdin: () => "",
    session: { ...fakeSession().pipe, wait: () => waits++ },
  });
  const view = new DataView(t.memory);
  new Uint8Array(t.memory, SUBS, 48).fill(0);
  view.setBigUint64(SUBS + 24, 10_000_000n, true); // 10 ms, relative
  assertEquals(wasi.poll_oneoff(SUBS, EVENTS, 1, OUTSIDE), EFAULT);
  assertEquals(wasi.poll_oneoff(SUBS, OUTSIDE, 1, NEVENTS), EFAULT);
  assertEquals(waits, 0);
});

Deno.test("an error of the host inside an import is EIO, and a bug", () => {
  // The engine gets an errno it can handle, and the mistake of the host goes
  // to `bug`.
  const memory = new ArrayBuffer(1024);
  const bugs: string[] = [];
  const wasi = makeWasi({
    memory: new WasmMemory(() => memory),
    write: () => {
      throw new Error("the channel broke");
    },
    readStdin: () => "",
    session: fakeSession().pipe,
    bug: (detail) => bugs.push(detail),
  });
  new DataView(memory).setUint32(IOVS, DATA, true);
  new DataView(memory).setUint32(IOVS + 4, 1, true);
  assertEquals(wasi.fd_write(STDOUT, IOVS, 1, NWRITTEN), EIO);
  assertEquals(bugs, ["fd_write: Error: the channel broke"]);
});

Deno.test("a stack overflow inside an import stays a throw", () => {
  // A program that recursed too deep runs out of stack wherever it is, a
  // host import included. That is an error of the program, and the engine
  // is as dead as one that trapped. EIO would let it go on, and a bug would
  // blame the host.
  const memory = new ArrayBuffer(1024);
  const bugs: string[] = [];
  const wasi = makeWasi({
    memory: new WasmMemory(() => memory),
    write: () => {
      throw new RangeError("Maximum call stack size exceeded");
    },
    readStdin: () => "",
    session: fakeSession().pipe,
    bug: (detail) => bugs.push(detail),
  });
  new DataView(memory).setUint32(IOVS, DATA, true);
  new DataView(memory).setUint32(IOVS + 4, 1, true);
  assertThrows(() => wasi.fd_write(STDOUT, IOVS, 1, NWRITTEN), RangeError);
  assertEquals(bugs, []);
});

Deno.test("a trap of the engine inside an import stays a trap", () => {
  // The first write of a session calls back into the engine for its fonts.
  // An engine that traps there is dead, and an errno would let it go on.
  const memory = new ArrayBuffer(1024);
  const wasi = makeWasi({
    bug: () => {},
    memory: new WasmMemory(() => memory),
    write: () => {},
    readStdin: () => "",
    session: {
      ...fakeSession().pipe,
      begin: () => {
        throw new WebAssembly.RuntimeError("unreachable");
      },
    },
  });
  const view = new DataView(memory);
  view.setUint32(IOVS, DATA, true);
  view.setUint32(IOVS + 4, 2, true);
  assertThrows(
    () => wasi.fd_write(4, IOVS, 1, NWRITTEN),
    WebAssembly.RuntimeError,
  );
});

Deno.test("a fault of the engine is not a bug of the worker", () => {
  // A throw inside an import goes through the engine unchanged, so a bad
  // pointer from the engine reaches the worker as a MemoryFault.
  assert(isEngineFault(new MemoryFault("no NUL after 8")));
  assert(isEngineFault(new WebAssembly.RuntimeError("unreachable")));
  assert(isEngineFault(new RangeError("Maximum call stack size exceeded")));
  assert(!isEngineFault(new TypeError("x is undefined")));
});
