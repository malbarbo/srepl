// WASI preview1 polyfill.
// Provides the wasi_snapshot_preview1 import namespace for WASM modules.

import { MemoryFault, type WasmMemory } from "./wasm_memory.ts";

const STDIN = 0;
export const STDOUT = 1;
export const STDERR = 2;
// The session of sinteract. The engine reads from the host on 3 and writes to
// it on 4, the descriptors that sinteract::session uses. Nothing opens them.
// They exist from the start, like a pipe that a process inherits.
const SESSION_IN = 3;
const SESSION_OUT = 4;

const WASI_ESUCCESS = 0;
const WASI_EBADF = 8;
const WASI_EFAULT = 21;
const WASI_EINVAL = 28;
const WASI_EIO = 29;
const WASI_ENOSYS = 52;
const WASI_EPIPE = 64;

// The kinds of a subscription and of an event of poll_oneoff.
const EVENTTYPE_CLOCK = 0;
const EVENTTYPE_FD_READ = 1;
const EVENTTYPE_FD_WRITE = 2;
const SUBSCRIPTION_CLOCK_ABSTIME = 1;
const EVENT_FD_READWRITE_HANGUP = 1;
const SUBSCRIPTION_BYTES = 48;
const EVENT_BYTES = 32;

// The most bytes that crypto.getRandomValues gives at once. It throws for more.
const RANDOM_MAX = 65536;

export interface WasiOptions {
  // The memory of the engine. Every address that an import gets goes through
  // it. See wasm_memory.ts.
  memory: WasmMemory;
  write(fd: number, text: string): void;
  readStdin(): string;
  session: SessionPipe;
  args?: string[];
  env?: string[];
  // Reports a host import that threw something it should not have, a bug of
  // the host and not of the engine. The engine gets EIO and goes on.
  bug(detail: string): void;
}

// fd 3 and fd 4, and the waits of poll_oneoff. The page implements it.
export interface SessionPipe {
  // Reads up to `max` bytes of fd 3, and blocks until at least one byte is
  // there. An empty result is the end of the stream.
  read(max: number): Uint8Array;
  // Readies fd 4 for a write, before fd_write reads the bytes from the memory
  // of the engine. The first write of a session sends the fonts here, which
  // calls back into the engine and may grow its memory. Returns `false` if the
  // write would be a broken pipe, `true` otherwise.
  begin(): boolean;
  // Writes as many of `bytes` as fit on fd 4, and blocks while none fit.
  // Returns -1 for a broken pipe.
  write(bytes: Uint8Array): number;
  // The engine closed fd 4.
  close(): void;
  // Returns `true` if a read of fd 3 would not block, `false` otherwise.
  // `waiting` returns how many bytes the read would return.
  readable(): boolean;
  waiting(): number;
  // Returns `true` if a write to fd 4 would not block, `false` otherwise.
  writable(): boolean;
  // Returns `true` if the session is over for the engine, `false` otherwise.
  hungUp(): boolean;
  // Returns `true` if the user stopped the run, `false` otherwise. Every wait
  // then returns at once.
  stopped(): boolean;
  // A counter that moves on any change of the above, and a wait for it to move.
  // Callers read the counter before the checks, so no change goes unseen.
  seen(): number;
  wait(seen: number, ms: number): void;
}

// Returns `true` if `e` is what a JavaScript engine throws when the stack runs
// out, `false` otherwise. V8 and JavaScriptCore throw a RangeError, and
// SpiderMonkey an InternalError. The message matters too, since a RangeError
// also comes from an array of a bad length, which is a bug of the host and not
// a program that recursed too deep.
export function isStackOverflow(e: unknown): boolean {
  if (!(e instanceof Error)) return false;
  return (e instanceof RangeError && /call stack/i.test(e.message)) ||
    (e.name === "InternalError" && /recursion/i.test(e.message));
}

// Returns `true` if `e` came from the engine, `false` otherwise. A trap and a
// bad address from the engine both count. A MemoryFault thrown inside an import
// goes through the engine unchanged and does not become a trap.
export function isEngineFault(e: unknown): boolean {
  return e instanceof WebAssembly.RuntimeError || e instanceof MemoryFault ||
    isStackOverflow(e);
}

// A throw out of an import traps the instance, and the worker takes that for a
// crash of the engine. So every import answers with an errno instead. EFAULT
// means an address outside the memory, a mistake of the engine that it can
// report. EIO means any other failure of the host. This wraps the whole set at
// once, so it also covers an import added later.
//
// A stack overflow is not a failure of the host either. A program that recursed
// too deep runs out of stack wherever it is, an import included.
//
// A trap is the other exception. The first write of a session calls back into
// the engine for its fonts, and an engine that trapped there is dead. An errno
// would let it go on.
//
// Both stay throws, and the worker reads them as a crash.
function guarded<T extends Record<string, (...args: never[]) => unknown>>(
  imports: T,
  bug: (detail: string) => void,
): T {
  const out: Record<string, unknown> = {};
  for (const [name, fn] of Object.entries(imports)) {
    out[name] = (...args: never[]) => {
      try {
        return fn(...args);
      } catch (e) {
        if (e instanceof MemoryFault) return WASI_EFAULT;
        if (e instanceof WebAssembly.RuntimeError) throw e;
        if (isStackOverflow(e)) throw e;
        console.error(`${name} failed:`, e);
        bug(`${name}: ${e}`);
        return WASI_EIO;
      }
    };
  }
  return out as T;
}

export function makeWasi(options: WasiOptions) {
  const args = options.args ?? [];
  const env = options.env ?? [];
  const mem = options.memory;
  const encoder = new TextEncoder();
  // One decoder per stream, kept between calls. The output buffer of an engine
  // fills up anywhere, not only where a character ends, so the bytes of one
  // character can arrive in two writes. A decoder for each write alone would
  // turn the halves into replacement characters. The two streams interleave, so
  // a byte held back from one must not go to the other.
  const streams = new Map<number, TextDecoder>();
  const decode = (fd: number, chunk: Uint8Array): string => {
    let stream = streams.get(fd);
    if (!stream) streams.set(fd, stream = new TextDecoder());
    return stream.decode(chunk, { stream: true });
  };
  // What the last line has left over. readStdin gives a whole line, the module
  // offers whatever room it has, and the two sizes are unrelated, so the next
  // read takes the remainder. Dropping it would lose the tail of the line and
  // make the program ask the user for another line.
  let stdinLeft = new Uint8Array(0);

  // Writes `strings`, NUL-terminated, one after another at `bufPtr`, and a
  // pointer to each into the array at `ptrsPtr`, exactly as many as the sizes
  // call counted. The caller writes the terminator of the array. wasi-libc
  // allocates count + 1 pointers and writes the null into the last one itself,
  // so a host that writes it too writes outside the array. An engine may pass
  // argv = 4, the dangling pointer of an empty Rust Vec, so that write would
  // put four bytes into memory that the module never gave out.
  const writeList = (strings: string[], ptrsPtr: number, bufPtr: number) => {
    if (strings.length === 0) return WASI_ESUCCESS;
    const encoded = strings.map((x) => encoder.encode(x));
    const size = encoded.reduce((n, e) => n + e.length + 1, 0);
    const out = mem.bytes(bufPtr, size);
    const ptrs = mem.view(ptrsPtr, strings.length * 4);
    let offset = 0;
    encoded.forEach((e, i) => {
      ptrs.setUint32(i * 4, (bufPtr >>> 0) + offset, true);
      out.set(e, offset);
      out[offset + e.length] = 0;
      offset += e.length + 1;
    });
    return WASI_ESUCCESS;
  };
  const writeSizes = (
    strings: string[],
    countPtr: number,
    sizePtr: number,
  ) => {
    const size = strings.reduce((n, x) => n + encoder.encode(x).length + 1, 0);
    mem.setU32(countPtr, strings.length);
    mem.setU32(sizePtr, size);
    return WASI_ESUCCESS;
  };

  const imports = guarded({
    clock_time_get: (
      clockId: number,
      _precision: bigint,
      timePtr: number,
    ): number => {
      let timestamp: bigint;
      switch (clockId) {
        case 0: // CLOCK_REALTIME
          timestamp = BigInt(Date.now()) * 1_000_000n;
          break;
        case 1:
        case 2:
        case 3:
          if (
            typeof performance !== "undefined" &&
            typeof performance.now === "function"
          ) {
            timestamp = BigInt(Math.round(performance.now() * 1_000_000));
          } else {
            timestamp = BigInt(Date.now()) * 1_000_000n;
          }
          break;
        default:
          return WASI_EINVAL;
      }
      mem.setU64(timePtr, timestamp);
      return WASI_ESUCCESS;
    },
    // The clocks of clock_time_get. Date.now counts whole milliseconds, and a
    // browser coarsens performance.now to about as much.
    clock_res_get: (clockId: number, resolutionPtr: number): number => {
      if (clockId < 0 || clockId > 3) return WASI_EINVAL;
      mem.setU64(resolutionPtr, 1_000_000n);
      return WASI_ESUCCESS;
    },
    environ_get: (environPtr: number, environBufPtr: number): number =>
      writeList(env, environPtr, environBufPtr),
    environ_sizes_get: (countPtr: number, bufSizePtr: number): number =>
      writeSizes(env, countPtr, bufSizePtr),
    fd_write: (
      fd: number,
      iovsPtr: number,
      iovsLen: number,
      nwrittenPtr: number,
    ): number => {
      // A pipe. What fits goes, and the caller writes the rest again. A broken
      // pipe after some bytes went out is a short write, and the next write
      // reports it.
      if (fd === SESSION_OUT) {
        // Check every address before the session begins, so a bad address
        // begins no session, and before a byte goes out, so the engine never
        // writes the same bytes twice. The memory only grows, so the addresses
        // stay inside it.
        const checked = mem.iovecs(iovsPtr, iovsLen);
        mem.setU32(nwrittenPtr, 0);
        // A write of no bytes does nothing, as on a pipe. The UI learns of a
        // session at its first bytes, so a session with none would stay open
        // on the worker alone.
        if (checked.every((iov) => iov.len === 0)) return WASI_ESUCCESS;
        // begin may call back into the engine and grow the memory, which
        // detaches the views, so this reads the iovecs again.
        if (!options.session.begin()) return WASI_EPIPE;
        const iovs = mem.iovecs(iovsPtr, iovsLen);
        let total = 0;
        for (const iov of iovs) {
          if (iov.len === 0) continue;
          const n = options.session.write(mem.bytes(iov.ptr, iov.len));
          if (n < 0) {
            if (total === 0) return WASI_EPIPE;
            break;
          }
          total += n;
          if (n < iov.len) break;
        }
        mem.setU32(nwrittenPtr, total);
        return WASI_ESUCCESS;
      }
      if (fd !== STDOUT && fd !== STDERR) {
        console.error("fd_write: unsupported file descriptor:", fd);
        return WASI_EBADF;
      }
      const iovs = mem.iovecs(iovsPtr, iovsLen);
      const total = iovs.reduce((n, iov) => n + iov.len, 0);
      // Only buffers that overlap can add up past what nwritten holds.
      if (total > 0xFFFFFFFF) return WASI_EINVAL;
      mem.setU32(nwrittenPtr, 0);
      for (const iov of iovs) {
        // Take all the bytes, whether or not they finish a character. Decode a
        // copy, since TextDecoder refuses a view of a shared buffer.
        const text = decode(fd, mem.bytes(iov.ptr, iov.len).slice());
        if (text) options.write(fd, text);
      }
      mem.setU32(nwrittenPtr, total);
      return WASI_ESUCCESS;
    },
    fd_seek: (): number => WASI_ENOSYS,
    // No descriptor here is a file: a libc imports it, and reads nothing.
    fd_pread: (): number => WASI_EBADF,
    fd_read: (
      fd: number,
      iovsPtr: number,
      iovsLen: number,
      nreadPtr: number,
    ): number => {
      // Check every address before taking anything. A fault after the read
      // would lose the bytes, or the line the user typed.
      if (fd === SESSION_IN) {
        // Read into the first buffer with room. A read may return less than the
        // caller asked for, and the next read takes the rest. Reading into an
        // empty buffer before it would return 0 bytes, which is the end of the
        // session.
        const iov = mem.iovecs(iovsPtr, iovsLen).find((iov) => iov.len > 0);
        mem.setU32(nreadPtr, 0);
        if (!iov) return WASI_ESUCCESS;
        const bytes = options.session.read(iov.len);
        mem.bytes(iov.ptr, bytes.length).set(bytes);
        mem.setU32(nreadPtr, bytes.length);
        return WASI_ESUCCESS;
      }
      if (fd !== STDIN) return WASI_EBADF;
      const iovs = mem.iovecs(iovsPtr, iovsLen);
      mem.setU32(nreadPtr, 0);
      if (stdinLeft.length === 0) {
        stdinLeft = encoder.encode(options.readStdin());
      }
      const input = stdinLeft;
      let totalRead = 0;
      for (const iov of iovs) {
        if (totalRead >= input.length) break;
        const chunk = input.subarray(totalRead, totalRead + iov.len);
        mem.bytes(iov.ptr, chunk.length).set(chunk);
        totalRead += chunk.length;
      }
      stdinLeft = input.subarray(totalRead);
      mem.setU32(nreadPtr, totalRead);
      return WASI_ESUCCESS;
    },
    // fd 3 and fd 4 stay open after a close, for the next session of the
    // instance. The close of fd 4 ends a session.
    fd_close: (fd: number): number => {
      if (fd === SESSION_OUT) options.session.close();
      return WASI_ESUCCESS;
    },
    fd_fdstat_get: (fd: number, statPtr: number): number => {
      // fcntl(F_GETFD) of wasi-libc asks here whether a descriptor is open, and
      // the Stage of sinteract asks that about fd 3 and fd 4 before it uses
      // them. To WASI a pipe has filetype 0, unknown.
      if (fd === SESSION_IN || fd === SESSION_OUT) {
        mem.bytes(statPtr, 24).fill(0);
        return WASI_ESUCCESS;
      }
      if (fd !== STDIN && fd !== STDOUT && fd !== STDERR) {
        return WASI_EBADF;
      }
      // isatty() checks fs_filetype == 2 and (fs_rights_base[0] & 0x24) == 0,
      // so leftover stack memory in fs_rights_base would make it return false.
      const stat = mem.bytes(statPtr, 24);
      stat.fill(0);
      stat[0] = 2; // WASI_FILETYPE_CHARACTER_DEVICE
      return WASI_ESUCCESS;
    },
    args_sizes_get: (argcPtr: number, argvBufSizePtr: number): number =>
      writeSizes(args, argcPtr, argvBufSizePtr),
    args_get: (argvPtr: number, argvBuf: number): number =>
      writeList(args, argvPtr, argvBuf),
    random_get: (ptr: number, len: number): number => {
      const out = mem.bytes(ptr, len);
      // The module decides the size of the request, so a request bigger than
      // one draw of getRandomValues takes several draws. Each draw goes into a
      // buffer of our own and then into the memory, since getRandomValues
      // refuses a view of a shared memory.
      for (let done = 0; done < out.length; done += RANDOM_MAX) {
        const draw = new Uint8Array(Math.min(RANDOM_MAX, out.length - done));
        crypto.getRandomValues(draw);
        out.set(draw, done);
      }
      return WASI_ESUCCESS;
    },
    // Calls that some engine imports but never uses, since the page has no
    // files. A call that no engine imports is absent, so an engine that starts
    // to import one fails to instantiate instead of getting ENOSYS from a stub
    // that nobody checked.
    path_open: (): number => {
      console.error("path_open");
      return WASI_ENOSYS;
    },
    path_filestat_get: (): number => WASI_ENOSYS,
    fd_filestat_get: (): number => WASI_ENOSYS,
    fd_prestat_get: (): number => WASI_EBADF,
    fd_prestat_dir_name: (): number => WASI_ENOSYS,
    fd_fdstat_set_flags: (): number => WASI_ENOSYS,
    fd_readdir: (): number => WASI_ENOSYS,
    // What a libc links in to change files. No descriptor here is a
    // directory, since there are no preopens, or a file, so each answer is
    // EBADF. The libc gives up on a path before it calls one of these, and a
    // program has no descriptor of a file to truncate.
    fd_filestat_set_size: (): number => WASI_EBADF,
    path_create_directory: (): number => WASI_EBADF,
    path_link: (): number => WASI_EBADF,
    path_readlink: (): number => WASI_EBADF,
    path_remove_directory: (): number => WASI_EBADF,
    path_rename: (): number => WASI_EBADF,
    path_symlink: (): number => WASI_EBADF,
    path_unlink_file: (): number => WASI_EBADF,
    // What `poll` and `std::thread::sleep` become. A clock subscription is a
    // deadline, and an fd subscription names a descriptor, usually fd 3 or fd 4
    // of the session. The call waits until a subscription is ready and reports
    // every ready one.
    poll_oneoff: (
      inPtr: number,
      outPtr: number,
      nsubscriptions: number,
      neventsPtr: number,
    ): number => {
      const count = nsubscriptions >>> 0;
      if (count === 0) return WASI_EINVAL;
      const subscriptions = readSubscriptions(mem, inPtr, count);
      // Check where the answer goes before the wait. A fault after the wait
      // would lose a clock that fired.
      mem.bytes(outPtr, count * EVENT_BYTES);
      mem.setU32(neventsPtr, 0);
      const session = options.session;
      for (;;) {
        const seen = session.seen();
        const now = performance.now();
        const events = subscriptions.flatMap((sub) =>
          pollEvent(sub, now, session)
        );
        if (events.length > 0) {
          writeEvents(mem, outPtr, events);
          mem.setU32(neventsPtr, events.length);
          return WASI_ESUCCESS;
        }
        const deadline = Math.min(
          ...subscriptions.map((sub) => sub.deadline ?? Infinity),
        );
        session.wait(seen, deadline - now);
      }
    },
    sched_yield: (): number => WASI_ESUCCESS,
  }, options.bug);

  return {
    ...imports,
    // Outside `guarded`, because it throws on purpose and ends the instance.
    proc_exit: (code: number): void => {
      throw new Error(`proc_exit(${code})`);
    },
    // Not an import. Before a run, this drops what the last run left half done.
    // The instance outlives the run when the engine is not rebuilt. A half-read
    // line would then answer the first input() of the next program with the
    // typing for the last one, and a half-written character would join the
    // output of the next program.
    discardPending: (): void => {
      stdinLeft = new Uint8Array(0);
      streams.clear();
    },
  };
}

interface Subscription {
  userdata: bigint;
  type: number;
  // The time of a clock, in the milliseconds of performance.now().
  deadline?: number;
  fd?: number;
}

interface PollEvent {
  userdata: bigint;
  error: number;
  type: number;
  nbytes: number;
  hangup: boolean;
}

// `count` is a u32. The check covers the whole array before this reads any
// field, so 2^31 subscriptions are a fault, not a loop.
function readSubscriptions(
  mem: WasmMemory,
  at: number,
  count: number,
): Subscription[] {
  const dv = mem.view(at, count * SUBSCRIPTION_BYTES);
  const now = performance.now();
  const subscriptions: Subscription[] = [];
  for (let i = 0; i < count; i++) {
    const o = i * SUBSCRIPTION_BYTES;
    const userdata = dv.getBigUint64(o, true);
    const type = dv.getUint8(o + 8);
    if (type === EVENTTYPE_CLOCK) {
      const id = dv.getUint32(o + 16, true);
      const timeout = Number(dv.getBigUint64(o + 24, true)) / 1e6;
      const flags = dv.getUint16(o + 40, true);
      let deadline = now + timeout;
      if (flags & SUBSCRIPTION_CLOCK_ABSTIME) {
        // The realtime clock is Date.now(), and the others performance.now(),
        // as in clock_time_get.
        deadline = id === 0 ? now + (timeout - Date.now()) : timeout;
      }
      subscriptions.push({ userdata, type, deadline });
    } else {
      subscriptions.push({ userdata, type, fd: dv.getUint32(o + 16, true) });
    }
  }
  return subscriptions;
}

// The event of `sub` when it is ready, or none.
function pollEvent(
  sub: Subscription,
  now: number,
  session: SessionPipe,
): PollEvent[] {
  const ready = (nbytes = 0, hangup = false, error = WASI_ESUCCESS) => [{
    userdata: sub.userdata,
    error,
    type: sub.type,
    nbytes,
    hangup,
  }];
  if (sub.type === EVENTTYPE_CLOCK) {
    // A Stop fires a clock at once, as fired and not as an error. The sleep of
    // Rust panics on any answer except its one clock with no error.
    return now >= sub.deadline! || session.stopped() ? ready() : [];
  }
  if (sub.type === EVENTTYPE_FD_READ) {
    // The worker reads stdin on request, and the UI prompts for it, so a poll
    // calls stdin ready and the read blocks as usual. A prompt per poll would
    // fill the transcript with prompts.
    if (sub.fd === STDIN) return ready(1);
    if (sub.fd === SESSION_IN) {
      if (session.hungUp()) return ready(0, true);
      return session.readable() ? ready(session.waiting()) : [];
    }
  }
  if (sub.type === EVENTTYPE_FD_WRITE) {
    if (sub.fd === STDOUT || sub.fd === STDERR) return ready();
    if (sub.fd === SESSION_OUT) return session.writable() ? ready() : [];
  }
  return ready(0, false, WASI_EBADF);
}

function writeEvents(mem: WasmMemory, at: number, events: PollEvent[]) {
  mem.bytes(at, events.length * EVENT_BYTES).fill(0);
  const dv = mem.view(at, events.length * EVENT_BYTES);
  events.forEach((event, i) => {
    const o = i * EVENT_BYTES;
    dv.setBigUint64(o, event.userdata, true);
    dv.setUint16(o + 8, event.error, true);
    dv.setUint8(o + 10, event.type);
    dv.setBigUint64(o + 16, BigInt(event.nbytes), true);
    dv.setUint16(o + 24, event.hangup ? EVENT_FD_READWRITE_HANGUP : 0, true);
  });
}
