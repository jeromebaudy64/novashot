// Rasterise les deux variantes couleur de la planche vers les icônes de la zone de notification.
//   maquette/exports/novashot.png       (référence sur foncé) → src-tauri/icons/tray-on-dark-<px>.png
//   maquette/exports/novashot-clair.png (variante sur clair)  → src-tauri/icons/tray-on-light-<px>.png
// Tailles : 16 / 20 / 24 / 28 / 32 px (échelle d'affichage 100 → 200 %).
// Réduction par couverture d'aire exacte, alpha prémultiplié : aucune couleur n'est inventée,
// chaque pixel est la moyenne pondérée des pixels de la planche qu'il recouvre.
// PNG RGBA 8 bits, filtre 0. Déterministe : relancer ne change aucun octet.
import { deflateSync, inflateSync } from "node:zlib";
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
export const TRAY_SIZES = [16, 20, 24, 28, 32];
export const TRAY_VARIANTS = [
  { theme: "on-dark", source: "maquette/exports/novashot.png" },
  { theme: "on-light", source: "maquette/exports/novashot-clair.png" },
];

const paeth = (a, b, c) => {
  const p = a + b - c;
  const pa = Math.abs(p - a);
  const pb = Math.abs(p - b);
  const pc = Math.abs(p - c);
  if (pa <= pb && pa <= pc) return a;
  if (pb <= pc) return b;
  return c;
};

const decodePng = (buf) => {
  let offset = 8;
  let width = 0;
  let height = 0;
  let colorType = 0;
  const idat = [];
  while (offset + 8 <= buf.length) {
    const len = buf.readUInt32BE(offset);
    const type = buf.slice(offset + 4, offset + 8).toString("ascii");
    const data = buf.slice(offset + 8, offset + 8 + len);
    if (type === "IHDR") {
      width = data.readUInt32BE(0);
      height = data.readUInt32BE(4);
      colorType = data[9];
    } else if (type === "IDAT") {
      idat.push(data);
    } else if (type === "IEND") {
      break;
    }
    offset += 12 + len;
  }
  const bpp = colorType === 6 ? 4 : 3;
  const stride = width * bpp;
  const inflated = inflateSync(Buffer.concat(idat));
  const rgba = Buffer.alloc(width * height * 4);
  let src = 0;
  let prev = Buffer.alloc(stride);
  for (let y = 0; y < height; y += 1) {
    const filter = inflated[src];
    src += 1;
    const row = Buffer.alloc(stride);
    for (let i = 0; i < stride; i += 1) {
      const x = inflated[src];
      src += 1;
      const a = i >= bpp ? row[i - bpp] : 0;
      const b = prev[i];
      const c = i >= bpp ? prev[i - bpp] : 0;
      let recon;
      if (filter === 0) recon = x;
      else if (filter === 1) recon = (x + a) & 255;
      else if (filter === 2) recon = (x + b) & 255;
      else if (filter === 3) recon = (x + ((a + b) >> 1)) & 255;
      else if (filter === 4) recon = (x + paeth(a, b, c)) & 255;
      else throw new Error(`filter ${filter}`);
      row[i] = recon;
    }
    for (let x = 0; x < width; x += 1) {
      const dst = (y * width + x) * 4;
      const p = x * bpp;
      rgba[dst] = row[p];
      rgba[dst + 1] = row[p + 1];
      rgba[dst + 2] = row[p + 2];
      rgba[dst + 3] = bpp === 4 ? row[p + 3] : 255;
    }
    prev = row;
  }
  return { width, height, rgba };
};

const crcTable = new Uint32Array(256);
for (let n = 0; n < 256; n += 1) {
  let c = n;
  for (let k = 0; k < 8; k += 1) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  crcTable[n] = c >>> 0;
}
const crc32 = (buf) => {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i += 1) c = crcTable[(c ^ buf[i]) & 255] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
};

const chunk = (type, data) => {
  const out = Buffer.alloc(12 + data.length);
  out.writeUInt32BE(data.length, 0);
  out.write(type, 4, 4, "ascii");
  data.copy(out, 8);
  const crcBuf = Buffer.alloc(4 + data.length);
  crcBuf.write(type, 0, 4, "ascii");
  data.copy(crcBuf, 4);
  out.writeUInt32BE(crc32(crcBuf), 8 + data.length);
  return out;
};

const encodePngRgba = (width, height, rgba) => {
  const stride = width * 4;
  const raw = Buffer.alloc((stride + 1) * height);
  for (let y = 0; y < height; y += 1) {
    raw[y * (stride + 1)] = 0;
    rgba.copy(raw, y * (stride + 1) + 1, y * stride, (y + 1) * stride);
  }
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8;
  ihdr[9] = 6;
  const sig = Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]);
  return Buffer.concat([
    sig,
    chunk("IHDR", ihdr),
    chunk("IDAT", deflateSync(raw, { level: 9 })),
    chunk("IEND", Buffer.alloc(0)),
  ]);
};

// Couverture d'aire exacte : le pixel cible [d, d+1) recouvre [d·k, (d+1)·k) de la source.
const spans = (srcSize, dstSize) => {
  const k = srcSize / dstSize;
  const out = [];
  for (let d = 0; d < dstSize; d += 1) {
    const lo = d * k;
    const hi = (d + 1) * k;
    const cells = [];
    for (let s = Math.floor(lo); s < Math.ceil(hi); s += 1) {
      const w = Math.min(hi, s + 1) - Math.max(lo, s);
      if (w > 0) cells.push([s, w]);
    }
    out.push(cells);
  }
  return out;
};

export const downsample = (src, size) => {
  if (src.width !== src.height) {
    throw new Error(`source must be square, got ${src.width}×${src.height}`);
  }
  const map = spans(src.width, size);
  const dst = Buffer.alloc(size * size * 4);
  for (let dy = 0; dy < size; dy += 1) {
    for (let dx = 0; dx < size; dx += 1) {
      let r = 0;
      let g = 0;
      let b = 0;
      let a = 0;
      let area = 0;
      for (const [sy, wy] of map[dy]) {
        for (const [sx, wx] of map[dx]) {
          const w = wx * wy;
          const i = (sy * src.width + sx) * 4;
          const pa = src.rgba[i + 3] / 255;
          r += src.rgba[i] * pa * w;
          g += src.rgba[i + 1] * pa * w;
          b += src.rgba[i + 2] * pa * w;
          a += pa * w;
          area += w;
        }
      }
      const o = (dy * size + dx) * 4;
      if (a <= 0) continue;
      dst[o] = Math.min(255, Math.round(r / a));
      dst[o + 1] = Math.min(255, Math.round(g / a));
      dst[o + 2] = Math.min(255, Math.round(b / a));
      dst[o + 3] = Math.min(255, Math.round((a / area) * 255));
    }
  }
  return dst;
};

const main = () => {
  for (const { theme, source } of TRAY_VARIANTS) {
    const src = decodePng(readFileSync(join(root, source)));
    for (const size of TRAY_SIZES) {
      const rel = `src-tauri/icons/tray-${theme}-${size}.png`;
      writeFileSync(join(root, rel), encodePngRgba(size, size, downsample(src, size)));
      console.log(`wrote ${rel} from ${source} (${src.width}×${src.height} → ${size}×${size})`);
    }
  }
};

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) main();
