// A wasm32 address is a u32, and JS receives it as an i32, so an address past
// 2 GiB is a negative number. Every accessor takes the number as JS received
// it. An access outside the memory is a MemoryFault, and never a read from
// the end of the buffer, a read from the wrong place, or an endless loop.

import { assertEquals, assertThrows } from "@std/assert";
import { MemoryFault, WasmMemory } from "../wasm_memory.ts";

const encoder = new TextEncoder();

function small(size = 64): [WasmMemory, ArrayBuffer] {
  const buffer = new ArrayBuffer(size);
  return [new WasmMemory(() => buffer), buffer];
}

// The number JS receives from WebAssembly for the i32 whose bits are `n`.
const asI32 = (n: number) => n | 0;

Deno.test("bytes is a view of the memory at the address", () => {
  const [mem, buffer] = small();
  new Uint8Array(buffer).set([1, 2, 3], 8);
  assertEquals([...mem.bytes(8, 3)], [1, 2, 3]);
  assertEquals([...mem.bytes(4, 2, 4)], [1, 2]);
  mem.bytes(8, 1)[0] = 9;
  assertEquals(new Uint8Array(buffer)[8], 9);
});

Deno.test("a range that ends past the memory is a fault", () => {
  const [mem] = small();
  assertThrows(() => mem.bytes(60, 5), MemoryFault);
  assertThrows(() => mem.bytes(64, 1), MemoryFault);
  assertEquals(mem.bytes(64, 0).length, 0);
});

Deno.test("an address past 2 GiB is not read from the end of the memory", () => {
  // -8 is 0xFFFFFFF8, which is 4 GiB less 8, far past a small memory.
  // A typed array fill or slice counts a negative offset from the end.
  const [mem] = small();
  assertThrows(() => mem.bytes(-8, 4), MemoryFault);
  assertThrows(() => mem.u32(-8), MemoryFault);
  assertThrows(() => mem.string(-8, 4), MemoryFault);
  assertThrows(() => mem.cstr(-8), MemoryFault);
});

Deno.test("the offset is added to the address, not to the signed number", () => {
  // The address is 0xFFFFFFF8 + 16, past the memory. The sum of the signed
  // numbers is 8, which is inside the memory.
  const [mem] = small();
  assertThrows(() => mem.u32(-8, 16), MemoryFault);
  assertThrows(() => mem.bytes(-8, 4, 16), MemoryFault);
});

Deno.test("a length past 2 GiB is not a negative length", () => {
  const [mem] = small();
  assertThrows(() => mem.bytes(0, asI32(2 ** 31)), MemoryFault);
});

Deno.test("u32 and setU32 are unsigned and little-endian", () => {
  const [mem, buffer] = small();
  mem.setU32(4, 0xFFFFFFF0);
  assertEquals(mem.u32(4), 0xFFFFFFF0);
  assertEquals([...new Uint8Array(buffer, 4, 4)], [0xF0, 0xFF, 0xFF, 0xFF]);
  mem.setU32(0, -1);
  assertEquals(mem.u32(0), 0xFFFFFFFF);
  assertThrows(() => mem.setU32(62, 1), MemoryFault);
});

Deno.test("setU64 writes eight bytes, little-endian", () => {
  const [mem, buffer] = small();
  mem.setU64(8, 0x0102030405060708n);
  assertEquals(
    [...new Uint8Array(buffer, 8, 8)],
    [8, 7, 6, 5, 4, 3, 2, 1],
  );
  assertThrows(() => mem.setU64(60, 1n), MemoryFault);
});

Deno.test("view is a window of the memory, checked once", () => {
  const [mem, buffer] = small();
  new Uint8Array(buffer)[17] = 5;
  assertEquals(mem.view(16, 8).getUint8(1), 5);
  assertThrows(() => mem.view(60, 8), MemoryFault);
});

Deno.test("string decodes UTF-8 from the memory", () => {
  const [mem, buffer] = small();
  const text = encoder.encode("ação");
  new Uint8Array(buffer).set(text, 10);
  assertEquals(mem.string(10, text.length), "ação");
});

Deno.test("cstr reads up to the NUL, and a string with none is a fault", () => {
  const [mem, buffer] = small(16);
  new Uint8Array(buffer).set(encoder.encode("abc\0"), 2);
  assertEquals(mem.cstr(2), "abc");
  // No NUL before the end of the memory.
  new Uint8Array(buffer).fill(1);
  assertThrows(() => mem.cstr(0), MemoryFault);
  assertThrows(() => mem.cstr(16), MemoryFault);
});

Deno.test("iovecs reads the array and checks every buffer", () => {
  const [mem] = small(128);
  mem.setU32(0, 64);
  mem.setU32(4, 8);
  mem.setU32(8, 72);
  mem.setU32(12, 0);
  assertEquals(mem.iovecs(0, 2), [{ ptr: 64, len: 8 }, { ptr: 72, len: 0 }]);
  mem.setU32(12, 100); // 72 + 100 is past 128
  assertThrows(() => mem.iovecs(0, 2), MemoryFault);
});

Deno.test("iovecs with no entries reads nothing at all", () => {
  const [mem] = small();
  assertEquals(mem.iovecs(1 << 20, 0), []);
});

Deno.test("a count past 2 GiB is a fault, not a loop", () => {
  const [mem] = small();
  assertThrows(() => mem.iovecs(0, asI32(2 ** 31)), MemoryFault);
});

Deno.test("the memory is read again after it grows", () => {
  let buffer = new ArrayBuffer(16);
  const mem = new WasmMemory(() => buffer);
  assertThrows(() => mem.u32(32), MemoryFault);
  buffer = buffer.transfer(64);
  mem.setU32(32, 7);
  assertEquals(mem.u32(32), 7);
});

Deno.test("memory past 2 GiB is read at its address", () => {
  // Pages are committed as they are touched, so this costs a few pages.
  const HI = 2 ** 31;
  const buffer = new ArrayBuffer(HI + 4096);
  const mem = new WasmMemory(() => buffer);
  new Uint8Array(buffer, HI + 64, 3).set(encoder.encode("hi\0"));
  assertEquals(mem.string(asI32(HI + 64), 2), "hi");
  assertEquals(mem.cstr(asI32(HI + 64)), "hi");
  mem.setU32(asI32(HI + 16), asI32(HI + 64));
  mem.setU32(asI32(HI + 20), 2);
  assertEquals(mem.iovecs(asI32(HI + 16), 1), [{ ptr: HI + 64, len: 2 }]);
});
