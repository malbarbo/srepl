// The memory of the engine, as the host reads and writes it. This is the only
// place in the host that touches it. The WASI and env imports and the code of
// the page get a WasmMemory, never the buffer.
//
// wasm32 only. An address, a length or a count is a u32 in the engine, and it
// reaches JS as an i32, whether as an argument of an import, a result of an
// export, or a value in the memory. Past 2 GiB that is a negative number, and a
// typed array takes a negative offset from the end of the buffer. So every
// method here takes the number as it arrived and makes it a u32 itself, and the
// callers never do arithmetic on an address. An offset goes on the u32, not on
// the signed number, which past 2 GiB could point back inside the memory, at
// the wrong place, without an error.
//
// An access outside the memory throws a MemoryFault. A WASI import answers it
// with EFAULT. Anywhere else it ends the engine call like a trap.

export class MemoryFault extends Error {
  override name = "MemoryFault";
}

export interface Iovec {
  ptr: number;
  len: number;
}

const IOVEC_BYTES = 8;

// Reads an i32 as the u32 that the engine meant. Not `>>> 0`, which wraps. A
// size that the host computed, such as 2^31 iovecs of 8 bytes, can be past 2^32
// and must stay there, or a count that cannot fit becomes an empty range.
function unsigned(n: number): number {
  return n < 0 ? n + 2 ** 32 : n;
}

const decoder = new TextDecoder();

export class WasmMemory {
  // Called again on every access, because a memory.grow detaches the old
  // buffer, and the engine can grow the memory during a call from the host.
  constructor(private readonly buffer: () => ArrayBufferLike) {}

  // Checks that `size` bytes at `off` past `ptr` lie inside the memory, and
  // returns their index into the buffer.
  private at(ptr: number, off: number, size: number): number {
    const addr = unsigned(ptr) + off;
    const end = addr + size;
    if (end > this.buffer().byteLength) {
      throw new MemoryFault(`${addr}..${end} is outside the memory`);
    }
    return addr;
  }

  // A view of `len` bytes. A call into the engine that grows the memory
  // detaches the view, so slice() whatever has to outlive such a call.
  bytes(ptr: number, len: number, off = 0): Uint8Array {
    const size = unsigned(len);
    return new Uint8Array(this.buffer(), this.at(ptr, off, size), size);
  }

  // A DataView of `len` bytes, for a record of several fields. Offsets in it
  // start at 0, and one check covers the whole record.
  view(ptr: number, len: number, off = 0): DataView {
    const size = unsigned(len);
    return new DataView(this.buffer(), this.at(ptr, off, size), size);
  }

  u32(ptr: number, off = 0): number {
    return this.view(ptr, 4, off).getUint32(0, true);
  }

  setU32(ptr: number, value: number, off = 0): void {
    this.view(ptr, 4, off).setUint32(0, value >>> 0, true);
  }

  setU64(ptr: number, value: bigint, off = 0): void {
    this.view(ptr, 8, off).setBigUint64(0, value, true);
  }

  // UTF-8, decoded from a copy, because TextDecoder refuses a view of a shared
  // buffer.
  string(ptr: number, len: number): string {
    return decoder.decode(this.bytes(ptr, len).slice());
  }

  // The string up to the NUL. A missing NUL throws a MemoryFault, so the scan
  // never runs past the end of the memory.
  cstr(ptr: number): string {
    const start = this.at(ptr, 0, 0);
    const memory = new Uint8Array(this.buffer());
    const end = memory.indexOf(0, start);
    if (end < 0) throw new MemoryFault(`no NUL after ${start}`);
    return decoder.decode(memory.slice(start, end));
  }

  // Reads the `count` iovecs at `ptr` and checks that each buffer lies inside
  // the memory. A count of 0 reads no memory.
  iovecs(ptr: number, count: number): Iovec[] {
    const n = unsigned(count);
    if (n === 0) return [];
    const array = this.view(ptr, n * IOVEC_BYTES);
    const iovecs: Iovec[] = [];
    for (let i = 0; i < n; i++) {
      const iov = {
        ptr: array.getUint32(i * IOVEC_BYTES, true),
        len: array.getUint32(i * IOVEC_BYTES + 4, true),
      };
      this.at(iov.ptr, 0, iov.len);
      iovecs.push(iov);
    }
    return iovecs;
  }
}
