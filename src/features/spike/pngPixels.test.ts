// Unit tests for the P0.4 PNG decoder (issue #5, review M6).
//
// The native-video test decodes two real off-screen screenshots and asserts
// what is inside each cell's video region. Those assertions are only worth
// something if the decoder is right, so this file drives it with PNGs built
// here: every scanline filter the decoder implements, RGB and RGBA colour
// types, the region statistics and the two-frame difference.
import { expect, test } from "nsh/test";
import { deflateSync } from "zlib";
import { decodePng, regionDiffRatio, regionStats, startPngDecode, type ImagePixels } from "./pngPixels";

/** One PNG chunk (the decoder does not read CRCs, so they are zero). */
function chunk(type: string, data: Uint8Array): Uint8Array {
  const out = new Uint8Array(12 + data.length);
  const view = new DataView(out.buffer);
  view.setUint32(0, data.length);
  for (let index = 0; index < 4; index++) out[4 + index] = type.charCodeAt(index);
  out.set(data, 8);
  return out;
}

function concat(parts: Uint8Array[]): Uint8Array {
  const length = parts.reduce((total, part) => total + part.length, 0);
  const out = new Uint8Array(length);
  let at = 0;
  for (const part of parts) {
    out.set(part, at);
    at += part.length;
  }
  return out;
}

function paeth(a: number, b: number, c: number): number {
  const p = a + b - c;
  const pa = Math.abs(p - a);
  const pb = Math.abs(p - b);
  const pc = Math.abs(p - c);
  if (pa <= pb && pa <= pc) return a;
  return pb <= pc ? b : c;
}

/** Builds a PNG from RGBA rows, applying `filter` per row (0–4). */
function pngOf(width: number, height: number, rgba: Uint8Array, colorType: 2 | 6, filter = 0): Uint8Array {
  const channels = colorType === 6 ? 4 : 3;
  const stride = width * channels;
  const raw = new Uint8Array(height * (stride + 1));
  const previous = new Uint8Array(stride);
  for (let row = 0; row < height; row++) {
    const source = rgba.subarray(row * width * 4, (row + 1) * width * 4);
    const line = new Uint8Array(stride);
    for (let pixel = 0; pixel < width; pixel++) {
      for (let channel = 0; channel < channels; channel++) {
        line[pixel * channels + channel] = source[pixel * 4 + channel];
      }
    }
    const at = row * (stride + 1);
    raw[at] = filter;
    for (let index = 0; index < stride; index++) {
      const left = index >= channels ? line[index - channels] : 0;
      const up = previous[index];
      const upLeft = index >= channels ? previous[index - channels] : 0;
      let value = line[index];
      if (filter === 1) value = (value - left) & 0xff;
      else if (filter === 2) value = (value - up) & 0xff;
      else if (filter === 3) value = (value - ((left + up) >> 1)) & 0xff;
      else if (filter === 4) value = (value - paeth(left, up, upLeft)) & 0xff;
      raw[at + 1 + index] = value;
    }
    previous.set(line);
  }

  const header = new Uint8Array(13);
  const view = new DataView(header.buffer);
  view.setUint32(0, width);
  view.setUint32(4, height);
  header[8] = 8; // bit depth
  header[9] = colorType;
  header[10] = 0; // deflate
  header[11] = 0; // adaptive filtering
  header[12] = 0; // no interlace
  const inflated = deflateSync(Buffer.from(raw));
  return concat([
    new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk("IHDR", header),
    chunk("IDAT", new Uint8Array(inflated.buffer, inflated.byteOffset, inflated.byteLength)),
    chunk("IEND", new Uint8Array(0)),
  ]);
}

/** A 2×2 RGBA fixture: red, green, blue, white. */
const QUAD = new Uint8Array([
  255, 0, 0, 255, 0, 255, 0, 255,
  0, 0, 255, 255, 255, 255, 255, 255,
]);

function rgbaAt(image: ImagePixels, x: number, y: number): number[] {
  const at = (y * image.width + x) * 4;
  return [image.data[at], image.data[at + 1], image.data[at + 2], image.data[at + 3]];
}

test("the png decoder reverses every scanline filter it implements", () => {
  for (const filter of [0, 1, 2, 3, 4]) {
    const image = decodePng(pngOf(2, 2, QUAD, 6, filter));
    expect(image.width).toBe(2);
    expect(image.height).toBe(2);
    expect(rgbaAt(image, 0, 0)).toEqual([255, 0, 0, 255]);
    expect(rgbaAt(image, 1, 0)).toEqual([0, 255, 0, 255]);
    expect(rgbaAt(image, 0, 1)).toEqual([0, 0, 255, 255]);
    expect(rgbaAt(image, 1, 1)).toEqual([255, 255, 255, 255]);
  }
});

test("the png decoder expands RGB to opaque RGBA", () => {
  const image = decodePng(pngOf(2, 2, QUAD, 2, 4));
  expect(rgbaAt(image, 1, 1)).toEqual([255, 255, 255, 255]);
  expect(image.data.length).toBe(2 * 2 * 4);
});

test("the png decoder rejects what it cannot decode instead of guessing", () => {
  const rgb = pngOf(2, 2, QUAD, 2);
  // A palette PNG (colour type 3) is outside the supported set.
  const palette = Uint8Array.from(rgb);
  palette[8 + 8 + 9] = 3;
  expect(() => decodePng(palette)).toThrow(TypeError);
  const truncated = Uint8Array.from(rgb.subarray(0, 30));
  expect(() => decodePng(truncated)).toThrow(TypeError);
  expect(() => decodePng(new Uint8Array(4))).toThrow(TypeError);
});

test("region statistics separate a black patch, a flat patch and real picture content", () => {
  // 4×4 RGBA: the left half black, the right half a 4-step grey ramp.
  const width = 4;
  const height = 4;
  const pixels = new Uint8Array(width * height * 4);
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const at = (y * width + x) * 4;
      const value = x < 2 ? 0 : 60 + x * 50;
      pixels[at] = value;
      pixels[at + 1] = value;
      pixels[at + 2] = value;
      pixels[at + 3] = 255;
    }
  }
  const image = decodePng(pngOf(width, height, pixels, 6, 2));
  const black = regionStats(image, { x: 0, y: 0, width: 2, height: 4 });
  expect(black.pixels).toBe(8);
  expect(black.meanLuma).toBe(0);
  expect(black.spread).toBe(0);
  expect(black.darkFraction).toBe(1);
  expect(black.lumaBuckets).toBe(1);

  const content = regionStats(image, { x: 2, y: 0, width: 2, height: 4 });
  expect(content.meanLuma).toBeGreaterThan(60);
  expect(content.spread).toBe(50);
  expect(content.darkFraction).toBe(0);
  expect(content.lumaBuckets).toBe(2);

  // A region off the image is empty, not an error.
  const outside = regionStats(image, { x: 40, y: 40, width: 4, height: 4 });
  expect(outside.pixels).toBe(0);
});

test("the two-frame difference reports what changed inside a region", () => {
  const width = 4;
  const height = 2;
  const before = new Uint8Array(width * height * 4).fill(0);
  const after = Uint8Array.from(before);
  // Change one pixel of the left half and both of the right half.
  after[(0 * width + 0) * 4] = 255;
  after[(0 * width + 2) * 4] = 255;
  after[(1 * width + 3) * 4] = 255;
  for (let index = 3; index < after.length; index += 4) after[index] = 255;
  const a = decodePng(pngOf(width, height, before, 6));
  const b = decodePng(pngOf(width, height, after, 6));
  const left = regionDiffRatio(a, b, { x: 0, y: 0, width: 2, height: 2 });
  const right = regionDiffRatio(a, b, { x: 2, y: 0, width: 2, height: 2 });
  expect(left).toBe(0.25);
  expect(right).toBe(0.5);
  const identical = regionDiffRatio(a, a, { x: 0, y: 0, width: 4, height: 2 });
  expect(identical).toBe(0);
});

test("the chunked decode matches the one-shot decode and leaves undecoded rows black", () => {
  const png = pngOf(2, 2, QUAD, 6, 4);
  const oneShot = decodePng(png);
  const chunked = startPngDecode(png);
  expect(chunked.width).toBe(2);
  expect(chunked.height).toBe(2);
  expect(chunked.done).toBe(false);
  chunked.step(1);
  expect(chunked.done).toBe(false);
  // The second row is not decoded yet: black, not garbage.
  expect(rgbaAt(chunked.image(), 0, 1)).toEqual([0, 0, 0, 0]);
  expect(rgbaAt(chunked.image(), 0, 0)).toEqual([255, 0, 0, 255]);
  chunked.step(1);
  expect(chunked.done).toBe(true);
  expect(Array.from(chunked.image().data)).toEqual(Array.from(oneShot.data));
});
