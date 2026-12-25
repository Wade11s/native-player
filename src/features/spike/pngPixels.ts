// A minimal PNG decoder for the P0.4 pixel assertions (issue #5, review M6).
//
// `nsh test --target macos --headless` hands `app.screenshot()` back as PNG
// bytes. Asserting only `bytes.length > 10_000` proves nothing about the
// picture (the overlay UI alone is larger than that). This module inflates
// the PNG with the runtime's `zlib` (`inflateSync`, declared in
// `.nsh/types/standard/index.d.ts`), unfilters the scanlines and exposes
// luminance statistics of a rectangular region, so a test can prove that each
// cell's video area really contains non-black, non-uniform pixels that change
// between two frames.
//
// The decode is **chunked** on purpose: NSH's runtime interrupts a single call
// into JS after 2000 ms ("a call into JS exceeded its budget of 2000 ms",
// measured), and a 2× 1280×800 screenshot is ~4 M pixels of filter
// reconstruction in a QuickJS-class engine. `startPngDecode` returns a
// resumable scan, and the test yields to the host between chunks
// (`await app.wait(1)`), so each chunk is its own call. `decodePng` is the
// one-shot form for small images (the unit tests).
//
// Supported: bit depth 8, colour types 0 (grey), 2 (RGB) and 6 (RGBA), no
// interlacing — what every macOS host screenshot and every encoder used here
// writes. Anything else throws a `TypeError` naming the field instead of
// guessing. Pure: no app, no file I/O, no shell.

import { inflateSync } from "zlib";

const SIGNATURE = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];

/** Decoded pixels: RGBA, 4 bytes per pixel, row-major from the top left. */
export interface ImagePixels {
  width: number;
  height: number;
  data: Uint8Array;
}

/** A rectangle in image pixels (`x`, `y` of its top left corner). */
export interface PixelRegion {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** What a region holds: how bright it is and how much it varies. */
export interface RegionStats {
  /** How many pixels were sampled. */
  pixels: number;
  /** Mean luminance, 0 (black) to 255 (white). */
  meanLuma: number;
  /** The darkest sampled pixel's luminance. */
  minLuma: number;
  /** The brightest sampled pixel's luminance. */
  maxLuma: number;
  /** `maxLuma - minLuma`: a flat patch is 0. */
  spread: number;
  /** The fraction of sampled pixels darker than 8 (near black). */
  darkFraction: number;
  /** Distinct 4-bit luminance buckets (1 to 16): 1 is a flat patch. */
  lumaBuckets: number;
}

function u32(bytes: Uint8Array, at: number): number {
  return (
    ((bytes[at] << 24) | (bytes[at + 1] << 16) | (bytes[at + 2] << 8) | bytes[at + 3]) >>> 0
  );
}

function paeth(a: number, b: number, c: number): number {
  const p = a + b - c;
  const pa = Math.abs(p - a);
  const pb = Math.abs(p - b);
  const pc = Math.abs(p - c);
  if (pa <= pb && pa <= pc) return a;
  return pb <= pc ? b : c;
}

/** The channels of a PNG colour type, or a `TypeError` for the unsupported. */
function channelsOf(colorType: number): number {
  switch (colorType) {
    case 0:
      return 1;
    case 2:
      return 3;
    case 6:
      return 4;
    default:
      throw new TypeError(`png: unsupported colour type ${colorType} (8-bit grey/RGB/RGBA only)`);
  }
}

/** A decoded PNG header. */
interface PngHeader {
  width: number;
  height: number;
  /** Source channels per pixel (3 for RGB, 4 for RGBA, 1 for grey). */
  channels: number;
  /** The inflated scanlines: a filter byte then `width * channels` bytes. */
  raw: Uint8Array;
}

/** Reads the chunks and inflates the pixel data (fast: `inflateSync` is
 * native; the per-pixel work is what `startPngDecode` spreads over calls). */
function readPng(bytes: Uint8Array): PngHeader {
  if (bytes.length < 8) throw new TypeError("png: too short");
  for (let index = 0; index < SIGNATURE.length; index++) {
    if (bytes[index] !== SIGNATURE[index]) throw new TypeError("png: bad signature");
  }
  let width = 0;
  let height = 0;
  let channels = 0;
  let sawHeader = false;
  const parts: Uint8Array[] = [];
  let at = 8;
  while (at + 8 <= bytes.length) {
    const length = u32(bytes, at);
    const type = String.fromCharCode(bytes[at + 4], bytes[at + 5], bytes[at + 6], bytes[at + 7]);
    const data = bytes.subarray(at + 8, at + 8 + length);
    if (data.length !== length) throw new TypeError(`png: truncated ${type} chunk`);
    if (type === "IHDR") {
      width = u32(data, 0);
      height = u32(data, 4);
      const bitDepth = data[8];
      const colorType = data[9];
      const interlace = data[12];
      if (bitDepth !== 8) throw new TypeError(`png: unsupported bit depth ${bitDepth}`);
      if (interlace !== 0) throw new TypeError("png: interlaced images are unsupported");
      channels = channelsOf(colorType);
      sawHeader = true;
    } else if (type === "IDAT") {
      parts.push(data);
    } else if (type === "IEND") {
      break;
    }
    at += 12 + length;
  }
  if (!sawHeader) throw new TypeError("png: no IHDR chunk");
  if (width <= 0 || height <= 0) throw new TypeError(`png: bad size ${width}x${height}`);
  if (parts.length === 0) throw new TypeError("png: no IDAT chunk");
  const inflated = inflateSync(Buffer.concat(parts.map((part) => Buffer.from(part))));
  const raw = new Uint8Array(inflated.buffer, inflated.byteOffset, inflated.byteLength);
  const stride = width * channels;
  const expected = height * (stride + 1);
  if (raw.length < expected) {
    throw new TypeError(`png: inflate gave ${raw.length} bytes, expected ${expected}`);
  }
  return { width, height, channels, raw };
}

/** A resumable PNG decode: unfilters rows in chunks so no single JS call can
 * exceed the runtime's budget. */
export interface PngDecode {
  readonly width: number;
  readonly height: number;
  /** Every row is decoded. */
  readonly done: boolean;
  /** Decodes up to `rows` more rows (the whole image when omitted). */
  step(rows?: number): void;
  /** The decoded image (rows not decoded yet stay black). */
  image(): ImagePixels;
}

/** Starts decoding `bytes`; call `step` until `done`. */
export function startPngDecode(bytes: Uint8Array): PngDecode {
  const header = readPng(bytes);
  const { width, height, channels, raw } = header;
  const stride = width * channels;
  const data = new Uint8Array(width * height * 4);
  let previous = new Uint8Array(stride);
  let current = new Uint8Array(stride);
  let row = 0;
  let cursor = 0;

  const decodeRow = () => {
    const filter = raw[cursor];
    cursor += 1;
    for (let index = 0; index < stride; index++) {
      const left = index >= channels ? current[index - channels] : 0;
      const up = previous[index];
      const upLeft = index >= channels ? previous[index - channels] : 0;
      let value = raw[cursor + index];
      if (filter === 1) value = (value + left) & 0xff;
      else if (filter === 2) value = (value + up) & 0xff;
      else if (filter === 3) value = (value + ((left + up) >> 1)) & 0xff;
      else if (filter === 4) value = (value + paeth(left, up, upLeft)) & 0xff;
      else if (filter !== 0) throw new TypeError(`png: unknown filter ${filter} on row ${row}`);
      current[index] = value;
    }
    cursor += stride;
    // RGBA out (alpha is opaque for colour types 0 and 2).
    let target = row * width * 4;
    if (channels === 1) {
      for (let pixel = 0; pixel < width; pixel++) {
        const grey = current[pixel];
        data[target] = grey;
        data[target + 1] = grey;
        data[target + 2] = grey;
        data[target + 3] = 255;
        target += 4;
      }
    } else if (channels === 3) {
      for (let pixel = 0; pixel < width; pixel++) {
        const source = pixel * 3;
        data[target] = current[source];
        data[target + 1] = current[source + 1];
        data[target + 2] = current[source + 2];
        data[target + 3] = 255;
        target += 4;
      }
    } else {
      for (let pixel = 0; pixel < width; pixel++) {
        const source = pixel * 4;
        data[target] = current[source];
        data[target + 1] = current[source + 1];
        data[target + 2] = current[source + 2];
        data[target + 3] = current[source + 3];
        target += 4;
      }
    }
    const swap = previous;
    previous = current;
    current = swap;
    row += 1;
  };

  return {
    width,
    height,
    get done() {
      return row >= height;
    },
    step(rows?: number) {
      const until = rows === undefined ? height : Math.min(height, row + Math.max(1, rows));
      while (row < until) decodeRow();
    },
    image() {
      return { width, height, data };
    },
  };
}

/** Decodes the whole PNG in one call: for small images (unit tests). A large
 * screenshot needs `startPngDecode` + chunks (see the module comment). */
export function decodePng(bytes: Uint8Array): ImagePixels {
  const decode = startPngDecode(bytes);
  decode.step();
  return decode.image();
}

/** The image's region clipped to its bounds (an off-image region is empty). */
export function clampRegion(image: ImagePixels, region: PixelRegion): PixelRegion {
  const x = Math.max(0, Math.min(Math.round(region.x), image.width));
  const y = Math.max(0, Math.min(Math.round(region.y), image.height));
  const width = Math.max(0, Math.min(Math.round(region.width), image.width - x));
  const height = Math.max(0, Math.min(Math.round(region.height), image.height - y));
  return { x, y, width, height };
}

/** Luminance (0–255) of the pixel at `x`, `y` (Rec. 601 weights). */
function lumaAt(image: ImagePixels, x: number, y: number): number {
  const at = (y * image.width + x) * 4;
  return (299 * image.data[at] + 587 * image.data[at + 1] + 114 * image.data[at + 2]) / 1000;
}

/** What a region holds (an empty region reports zero pixels, not an error). */
export function regionStats(image: ImagePixels, region: PixelRegion): RegionStats {
  const rect = clampRegion(image, region);
  if (rect.width <= 0 || rect.height <= 0) {
    return { pixels: 0, meanLuma: 0, minLuma: 0, maxLuma: 0, spread: 0, darkFraction: 0, lumaBuckets: 0 };
  }
  let total = 0;
  let min = 255;
  let max = 0;
  let dark = 0;
  let buckets = 0;
  let pixels = 0;
  for (let y = rect.y; y < rect.y + rect.height; y++) {
    for (let x = rect.x; x < rect.x + rect.width; x++) {
      const luma = lumaAt(image, x, y);
      total += luma;
      if (luma < min) min = luma;
      if (luma > max) max = luma;
      if (luma < 8) dark += 1;
      buckets |= 1 << Math.min(15, Math.floor(luma / 16));
      pixels += 1;
    }
  }
  let bucketCount = 0;
  for (let index = 0; index < 16; index++) {
    if ((buckets & (1 << index)) !== 0) bucketCount += 1;
  }
  return {
    pixels,
    meanLuma: total / pixels,
    minLuma: min,
    maxLuma: max,
    spread: max - min,
    darkFraction: dark / pixels,
    lumaBuckets: bucketCount,
  };
}

/**
 * The fraction of the region's pixels that differ between two images of the
 * same size by more than `threshold` in any channel (0 to 1): a moving test
 * pattern gives a large share, a frozen or blank picture ~0.
 */
export function regionDiffRatio(
  before: ImagePixels,
  after: ImagePixels,
  region: PixelRegion,
  threshold = 24,
): number {
  if (before.width !== after.width || before.height !== after.height) {
    throw new TypeError(
      `png: image sizes differ (${before.width}x${before.height} vs ${after.width}x${after.height})`,
    );
  }
  const rect = clampRegion(before, region);
  if (rect.width <= 0 || rect.height <= 0) return 0;
  let changed = 0;
  let pixels = 0;
  for (let y = rect.y; y < rect.y + rect.height; y++) {
    for (let x = rect.x; x < rect.x + rect.width; x++) {
      const at = (y * before.width + x) * 4;
      const delta = Math.max(
        Math.abs(before.data[at] - after.data[at]),
        Math.abs(before.data[at + 1] - after.data[at + 1]),
        Math.abs(before.data[at + 2] - after.data[at + 2]),
      );
      if (delta > threshold) changed += 1;
      pixels += 1;
    }
  }
  return changed / pixels;
}
