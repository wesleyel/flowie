// The installed app's icons, drawn at build time from the same shapes as scripts/assets/make-icon.swift
// (three outline rows on a blue-to-violet gradient), so they stay sharp at any size without an
// image library: each shape is a signed distance, antialiased by its pixel coverage, and the
// result is written as PNG with node:zlib. Written to public/icons/ (git-ignored).
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { deflateSync } from "node:zlib";

type Rgb = [number, number, number];
/** Signed distance in pixels from (x, y) to a shape's edge, negative inside. */
type Shape = (x: number, y: number) => number;

const BLUE: Rgb = [0.27, 0.51, 0.98];
const VIOLET: Rgb = [0.42, 0.33, 0.93];
const WHITE: Rgb = [1, 1, 1];

class Canvas {
  /** Premultiplied RGBA, 0–1. */
  readonly size: number;
  readonly data: Float64Array;
  constructor(size: number) {
    this.size = size;
    this.data = new Float64Array(size * size * 4);
  }

  /** Paint `shape` with `color` (per pixel) at `alpha`, over what is there. */
  fill(shape: Shape, color: (x: number, y: number) => Rgb, alpha = 1, soft = 0): void {
    const { size, data } = this;
    for (let py = 0; py < size; py++) {
      for (let px = 0; px < size; px++) {
        const x = px + 0.5;
        const y = py + 0.5;
        const d = shape(x, y);
        // Coverage of the pixel (a one-pixel ramp), or a wider ramp for a soft shadow.
        const cover = soft > 0 ? 1 - smoothstep(-soft, soft, d) : Math.min(1, Math.max(0, 0.5 - d));
        if (cover <= 0) continue;
        const a = cover * alpha;
        const [r, g, b] = color(x, y);
        const i = (py * size + px) * 4;
        data[i] = r * a + data[i] * (1 - a);
        data[i + 1] = g * a + data[i + 1] * (1 - a);
        data[i + 2] = b * a + data[i + 2] * (1 - a);
        data[i + 3] = a + data[i + 3] * (1 - a);
      }
    }
  }

  png(): Buffer {
    const { size, data } = this;
    const raw = Buffer.alloc(size * (size * 4 + 1));
    for (let y = 0; y < size; y++) {
      raw[y * (size * 4 + 1)] = 0; // filter: none
      for (let x = 0; x < size; x++) {
        const i = (y * size + x) * 4;
        const a = data[i + 3];
        const o = y * (size * 4 + 1) + 1 + x * 4;
        for (let c = 0; c < 3; c++) raw[o + c] = a > 0 ? Math.round(Math.min(1, data[i + c] / a) * 255) : 0;
        raw[o + 3] = Math.round(a * 255);
      }
    }
    const header = Buffer.alloc(13);
    header.writeUInt32BE(size, 0);
    header.writeUInt32BE(size, 4);
    header.set([8, 6, 0, 0, 0], 8); // 8-bit RGBA
    return Buffer.concat([
      Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
      chunk("IHDR", header),
      chunk("IDAT", deflateSync(raw, { level: 9 })),
      chunk("IEND", Buffer.alloc(0)),
    ]);
  }
}

function smoothstep(a: number, b: number, x: number): number {
  const t = Math.min(1, Math.max(0, (x - a) / (b - a)));
  return t * t * (3 - 2 * t);
}

const CRC = Array.from({ length: 256 }, (_, n) => {
  let c = n;
  for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});

function crc32(bytes: Buffer): number {
  let c = 0xffffffff;
  for (const byte of bytes) c = CRC[(c ^ byte) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

function chunk(type: string, body: Buffer): Buffer {
  const head = Buffer.alloc(8);
  head.writeUInt32BE(body.length, 0);
  head.write(type, 4, "ascii");
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(Buffer.concat([head.subarray(4), body])), 0);
  return Buffer.concat([head, body, crc]);
}

function roundRect(x: number, y: number, w: number, h: number, r: number): Shape {
  const cx = x + w / 2;
  const cy = y + h / 2;
  return (px, py) => {
    const qx = Math.abs(px - cx) - (w / 2 - r);
    const qy = Math.abs(py - cy) - (h / 2 - r);
    return Math.hypot(Math.max(qx, 0), Math.max(qy, 0)) + Math.min(Math.max(qx, qy), 0) - r;
  };
}

function circle(cx: number, cy: number, r: number): Shape {
  return (px, py) => Math.hypot(px - cx, py - cy) - r;
}

/** The gradient over the square at (x, y) of side w: blue at the top left, violet at the bottom right. */
function gradient(x: number, y: number, w: number): (px: number, py: number) => Rgb {
  return (px, py) => {
    const t = Math.min(1, Math.max(0, (px - x + (py - y)) / (2 * w)));
    return [0, 1, 2].map((c) => BLUE[c] + (VIOLET[c] - BLUE[c]) * t) as Rgb;
  };
}

/** The three rows and the children's guide line inside the square at (x, y) of side w (as make-icon.swift). */
function rows(canvas: Canvas, x: number, y: number, w: number, color: (px: number, py: number) => Rgb): void {
  const spec: [number, number, number][] = [
    [0.0, 0.3, 1.0],
    [0.13, 0.5, 0.85],
    [0.13, 0.7, 0.85],
  ];
  spec.forEach(([indent, yFrac, alpha], i) => {
    const cx = x + w * (0.2 + indent);
    const cy = y + w * yFrac;
    canvas.fill(circle(cx, cy, w * 0.045), color, alpha);
    const bar = w * (i === 0 ? 0.5 : 0.38);
    canvas.fill(roundRect(cx + w * 0.09, cy - w * 0.03, bar, w * 0.06, w * 0.03), color, alpha);
  });
  canvas.fill(roundRect(x + w * 0.192, y + w * 0.37, w * 0.016, w * 0.36, 0), color, 0.45);
}

const white = () => WHITE;
const black = (): Rgb => [0, 0, 0];

/** The everyday icon: a rounded square with the macOS margin and a soft shadow, transparent around it. */
function standard(px: number): Buffer {
  const c = new Canvas(px);
  const inset = px * 0.1;
  const w = px - 2 * inset;
  const r = w * 0.225;
  c.fill(roundRect(inset, inset + px * 0.012, w, w, r), black, 0.25, px * 0.03);
  c.fill(roundRect(inset, inset, w, w, r), gradient(inset, inset, w));
  rows(c, inset, inset, w, white);
  return c.png();
}

/**
 * A full-bleed square for platforms that cut their own shape: the gradient to the edges and the
 * rows scaled by `scale` about the centre (0.8 keeps them inside a maskable icon's safe circle).
 */
function fullBleed(px: number, scale: number): Buffer {
  const c = new Canvas(px);
  c.fill(() => -1, gradient(0, 0, px));
  const w = px * scale;
  rows(c, (px - w) / 2, (px - w) / 2, w, white);
  return c.png();
}

/** The rows alone, white on transparent, inside the safe circle: for a monochrome icon (only alpha counts). */
function monochrome(px: number): Buffer {
  const c = new Canvas(px);
  const w = px * 0.8;
  rows(c, (px - w) / 2, (px - w) / 2, w, white);
  return c.png();
}

/** Write every icon the manifest and index.html name into `dir`. */
export function writeIcons(dir: string): void {
  mkdirSync(dir, { recursive: true });
  const icons: Record<string, Buffer> = {
    "icon-192.png": standard(192),
    "icon-512.png": standard(512),
    "maskable-192.png": fullBleed(192, 0.8),
    "maskable-512.png": fullBleed(512, 0.8),
    "monochrome-512.png": monochrome(512),
    // iOS rounds the corners itself and shows transparency as black: opaque, full bleed.
    "apple-touch-icon.png": fullBleed(180, 1),
  };
  for (const [name, png] of Object.entries(icons)) writeFileSync(join(dir, name), png);
}
