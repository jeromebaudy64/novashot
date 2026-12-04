// Icône de marque — oracle : .claude/specs/icone-marque.md · CA-a…e
// Zone de notification — oracle : .claude/specs/fix_tray_icon_and_menu.md (remplace CA-d).
import { inflateSync } from "node:zlib";
import { createHash } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const fail = (msg) => {
  console.error(msg);
  process.exit(1);
};
const read = (p) => readFileSync(join(root, p));
const readText = (p) => readFileSync(join(root, p), "utf8");
const sha256 = (buf) => createHash("sha256").update(buf).digest("hex");
const prod = (p) =>
  readText(p)
    .replace(/\r\n/g, "\n")
    .split("#[cfg(test)]")[0];

const FORBIDDEN = {
  "src-tauri/icons/icon.ico":
    "392206b573a809997f3ff16fe68f456a52e931c372107eade9572b329bbe3321",
  "src-tauri/icons/icon.png":
    "273cd669e07c455ad1c7c095890a37984652157cee73128a867300067dfb80e7",
  "src-tauri/icons/32x32.png":
    "1c6782dc65c8111c12cbc1882a0fea5e71ab8e51b18da2ce9580f5c88860ed02",
  "maquette/exports/novashot.svg":
    "f8d6872f6ca8f703d6e22c47f7466d3d4b1f8aa2f2439a15ee0ff40a67f0af28",
};
const OFFICIAL_SVG =
  "bbfc064e3e1e4b9cf216aff14ececd471e7a44ed870c172bc60eec34e554a5bd";
const LIGHTNING = "M 28,38 L 52,62 L 52,48 L 68,58 L 44,34 L 44,48 Z";
const ROTATE = "rotate(90 48 48)";
const RAMP = [
  [0xbd, 0x5a, 0x35],
  [0xe9, 0x82, 0x54],
  [0xef, 0xac, 0x83],
  [0xff, 0xc1, 0x8c],
];
const TRAY_PLASMA = [
  [255, 138, 61],
  [255, 94, 58],
  [255, 184, 136],
  [209, 74, 16],
];
const BUNDLE_ICON = [
  "icons/32x32.png",
  "icons/128x128.png",
  "icons/128x128@2x.png",
  "icons/icon.icns",
  "icons/icon.ico",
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

const decodePng = (buf, label) => {
  if (buf.length < 8 || buf[0] !== 0x89 || buf.slice(1, 4).toString() !== "PNG") {
    fail(`${label} is not a PNG`);
  }
  let offset = 8;
  let width = 0;
  let height = 0;
  let bitDepth = 0;
  let colorType = 0;
  let interlace = 0;
  const idat = [];
  while (offset + 8 <= buf.length) {
    const len = buf.readUInt32BE(offset);
    const type = buf.slice(offset + 4, offset + 8).toString("ascii");
    const data = buf.slice(offset + 8, offset + 8 + len);
    if (type === "IHDR") {
      width = data.readUInt32BE(0);
      height = data.readUInt32BE(4);
      bitDepth = data[8];
      colorType = data[9];
      interlace = data[12];
    } else if (type === "IDAT") {
      idat.push(data);
    } else if (type === "IEND") {
      break;
    }
    offset += 12 + len;
  }
  if (interlace !== 0) fail(`${label} must not be interlaced`);
  if (bitDepth !== 8 || (colorType !== 6 && colorType !== 2)) {
    fail(`${label} must be 8-bit RGB/RGBA, got depth=${bitDepth} type=${colorType}`);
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
      else fail(`${label} unsupported PNG filter ${filter}`);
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

const near = (r, g, b, [pr, pg, pb], tol) =>
  Math.abs(r - pr) <= tol && Math.abs(g - pg) <= tol && Math.abs(b - pb) <= tol;

const confPath = join(root, "src-tauri/tauri.conf.json");
if (!existsSync(confPath)) fail("src-tauri/tauri.conf.json missing");
const conf = JSON.parse(readText("src-tauri/tauri.conf.json").replace(/\r\n/g, "\n"));
const listed = conf.bundle && conf.bundle.icon;
if (!Array.isArray(listed)) fail("tauri.conf.json bundle.icon must be an array");
if (JSON.stringify(listed) !== JSON.stringify(BUNDLE_ICON)) {
  fail(
    `bundle.icon paths must stay ${JSON.stringify(BUNDLE_ICON)}\n  got ${JSON.stringify(listed)}`,
  );
}
for (const rel of BUNDLE_ICON) {
  const p = join(root, "src-tauri", rel);
  if (!existsSync(p)) fail(`bundle.icon missing src-tauri/${rel}`);
}

for (const [rel, banned] of Object.entries(FORBIDDEN)) {
  const p = join(root, rel);
  if (!existsSync(p)) fail(`${rel} missing`);
  const got = sha256(read(rel));
  if (got === banned) {
    fail(`${rel} is still the scaffold/brouillon (SHA-256 ${banned})`);
  }
}

const svgPath = "maquette/exports/novashot.svg";
const svgBuf = read(svgPath);
const svg = svgBuf.toString("utf8");
if (!svg.includes(ROTATE)) {
  fail(`${svgPath} must contain ${ROTATE}`);
}
if (!svg.includes(LIGHTNING)) {
  fail(`${svgPath} must contain the lightning path ${LIGHTNING}`);
}
const svgHash = sha256(svgBuf);
if (svgHash !== OFFICIAL_SVG) {
  fail(
    `${svgPath} SHA-256 must be the official mark ${OFFICIAL_SVG}\n  got ${svgHash}`,
  );
}

// La planche NovaShot porte le mark d'un autre produit de la famille : elle n'est pas exportée
// vers le dépôt public. Sa présence au dépôt privé est gardée par `scripts/check-export.mjs`.

const iconPng = decodePng(read("src-tauri/icons/icon.png"), "icon.png");
let rampHits = 0;
let cyanHits = 0;
let goldHits = 0;
for (let i = 0; i < iconPng.rgba.length; i += 4) {
  const r = iconPng.rgba[i];
  const g = iconPng.rgba[i + 1];
  const b = iconPng.rgba[i + 2];
  const a = iconPng.rgba[i + 3];
  if (a < 250) continue;
  for (const stop of RAMP) {
    if (near(r, g, b, stop, 2)) rampHits += 1;
  }
  if (r <= 50 && g >= 180 && b >= 180) cyanHits += 1;
  if (r === 255 && g >= 180 && g <= 220 && b <= 80) goldHits += 1;
}
if (rampHits < 1) {
  fail(
    "icon.png must contain at least one opaque pixel of a planche ramp stop #bd5a35 #e98254 #efac83 #ffc18c (±2/channel)",
  );
}
if (cyanHits > 0) {
  fail(`icon.png must not contain Tauri cyan pixels, found ${cyanHits}`);
}
if (goldHits > 0) {
  fail(`icon.png must not contain Tauri gold pixels, found ${goldHits}`);
}

// Zone de notification — oracle : .claude/specs/fix_tray_icon_and_menu.md.
// Deux variantes couleur de la planche selon le thème de la barre des tâches, cinq trames
// (16/20/24/28/32 px = échelle 100 → 200 %). L'encre blanche `tray-16.png` est retirée : sur la
// barre claire de l'opérateur (#d5d6d9 mesuré sur sa capture) elle ne rendait aucun pixel lisible.
const TRAY_SIZES = [16, 20, 24, 28, 32];
const TRAY_VARIANTS = [
  {
    theme: "on-dark",
    source: "maquette/exports/novashot.png",
    // Barre / panneau sombres de Windows 11.
    backgrounds: [
      [0x20, 0x20, 0x20],
      [0x2b, 0x2b, 0x2b],
    ],
  },
  {
    theme: "on-light",
    source: "maquette/exports/novashot-clair.png",
    // Panneau de débordement clair mesuré sur la capture opérateur, et barre claire.
    backgrounds: [
      [0xd5, 0xd6, 0xd9],
      [0xf3, 0xf3, 0xf3],
    ],
  },
];
// Part minimale des pixels couvrants (alpha ≥ 128) à contraste ≥ 3:1 sur chaque fond du thème.
// Borne balayée : min mesuré 0,50 (on-light-16 sur #d5d6d9) ; la variante croisée plafonne à
// 0,25 et l'ancienne encre à 0,00 sur fond clair.
const LEGIBLE_SHARE = 0.45;
const CONTRAST = 3;
// Écart toléré, par canal, entre un asset et la réduction par aire de sa source planche.
const SOURCE_TOLERANCE = 2;

const channel = (v) => {
  const c = v / 255;
  return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
};
const luminance = ([r, g, b]) =>
  0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b);
const contrast = (a, b) => {
  const la = luminance(a);
  const lb = luminance(b);
  return (Math.max(la, lb) + 0.05) / (Math.min(la, lb) + 0.05);
};
const legibleShare = (img, bg) => {
  let covering = 0;
  let legible = 0;
  for (let i = 0; i < img.rgba.length; i += 4) {
    const a = img.rgba[i + 3];
    if (a < 128) continue;
    const al = a / 255;
    const seen = [0, 1, 2].map((k) => Math.round(img.rgba[i + k] * al + bg[k] * (1 - al)));
    covering += 1;
    if (contrast(seen, bg) >= CONTRAST) legible += 1;
  }
  return covering === 0 ? 0 : legible / covering;
};
// Réduction par couverture d'aire exacte, alpha prémultiplié — oracle indépendant du générateur.
const areaDownsample = (src, size) => {
  const k = src.width / size;
  const cells = (d) => {
    const out = [];
    for (let s = Math.floor(d * k); s < Math.ceil((d + 1) * k); s += 1) {
      const w = Math.min((d + 1) * k, s + 1) - Math.max(d * k, s);
      if (w > 0) out.push([s, w]);
    }
    return out;
  };
  const rgba = new Float64Array(size * size * 4);
  for (let dy = 0; dy < size; dy += 1) {
    for (let dx = 0; dx < size; dx += 1) {
      let r = 0;
      let g = 0;
      let b = 0;
      let a = 0;
      let area = 0;
      for (const [sy, wy] of cells(dy)) {
        for (const [sx, wx] of cells(dx)) {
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
      if (a > 0) {
        rgba[o] = r / a;
        rgba[o + 1] = g / a;
        rgba[o + 2] = b / a;
        rgba[o + 3] = (a / area) * 255;
      }
    }
  }
  return rgba;
};

const trayRs = prod("src-tauri/src/tray.rs");
if (trayRs.includes("tray-16.png")) {
  fail("tray.rs must not load the retired white ink tray-16.png");
}
for (const { theme, source, backgrounds } of TRAY_VARIANTS) {
  const planche = decodePng(read(source), source);
  for (const size of TRAY_SIZES) {
    const rel = `src-tauri/icons/tray-${theme}-${size}.png`;
    if (!existsSync(join(root, rel))) fail(`${rel} missing`);
    const include = `include_bytes!("../icons/tray-${theme}-${size}.png")`;
    if (!trayRs.includes(include)) fail(`tray.rs must ${include}`);
    const img = decodePng(read(rel), rel);
    if (img.width !== size || img.height !== size) {
      fail(`${rel} must be ${size}×${size}, got ${img.width}×${img.height}`);
    }
    const expected = areaDownsample(planche, size);
    for (let i = 0; i < img.rgba.length; i += 4) {
      const ea = expected[i + 3];
      if (Math.abs(img.rgba[i + 3] - ea) > SOURCE_TOLERANCE) {
        fail(`${rel} pixel ${i / 4} alpha ${img.rgba[i + 3]} ≠ ${source} reduced ${ea.toFixed(1)}`);
      }
      if (ea < 8) continue;
      for (let k = 0; k < 3; k += 1) {
        if (Math.abs(img.rgba[i + k] - expected[i + k]) > SOURCE_TOLERANCE) {
          fail(`${rel} pixel ${i / 4} does not descend from ${source} (channel ${k})`);
        }
      }
    }
    for (let i = 0; i < img.rgba.length; i += 4) {
      if (img.rgba[i + 3] === 0) continue;
      for (const stop of TRAY_PLASMA) {
        if (img.rgba[i] === stop[0] && img.rgba[i + 1] === stop[1] && img.rgba[i + 2] === stop[2]) {
          fail(`${rel} carries a plasma pixel — the plasma stays reserved to the active state`);
        }
      }
    }
    for (const bg of backgrounds) {
      const share = legibleShare(img, bg);
      if (share < LEGIBLE_SHARE) {
        const hex = bg.map((v) => v.toString(16).padStart(2, "0")).join("");
        fail(
          `${rel} unreadable on #${hex}: ${share.toFixed(2)} of its pixels reach ${CONTRAST}:1 (need ${LEGIBLE_SHARE})`,
        );
      }
    }
  }
}
// Le menu lit ses libellés au catalogue Rust (`novashot-core/src/i18n.rs`) : l'ordre se lit
// dans tray.rs par clé, les valeurs fr / en se lisent au catalogue, par ligne exacte.
const settingsAt = trayRs.indexOf("Text::MenuSettings");
const stackAt = trayRs.indexOf("Text::MenuStack");
const quitAt = trayRs.indexOf("Text::MenuQuit");
if (settingsAt < 0 || stackAt < 0 || quitAt < 0 || !(settingsAt < stackAt && stackAt < quitAt)) {
  fail("tray menu must be Réglages…, Les 10 dernières, then Quitter NovaShot (Text::MenuSettings, MenuStack, MenuQuit)");
}
const i18nRs = readText("src-tauri/crates/novashot-core/src/i18n.rs");
for (const line of [
  'MenuSettings => "Réglages…", "Settings…";',
  'MenuStack => "Les 10 dernières", "Last 10";',
  'MenuQuit => "Quitter NovaShot", "Quit NovaShot";',
]) {
  if (!i18nRs.includes(line)) fail(`the Rust catalogue must carry the tray item ${line}`);
}

const overlay = prod("src-tauri/src/overlay.rs");
const widget = prod("src-tauri/src/widget.rs");
const settings = prod("src-tauri/src/settings.rs");
const editor = prod("src-tauri/src/editor.rs");
const stack = prod("src-tauri/src/stack.rs");
if (!overlay.includes("decorations(false)")) {
  fail("overlay must stay decorations(false) — no title-bar icon");
}
if (!widget.includes("decorations(false)")) {
  fail("widget must stay decorations(false) — no title-bar icon");
}
if (!settings.includes("decorations(true)")) {
  fail("settings must stay decorations(true) — native title-bar carries icon.ico");
}
if (!editor.includes("decorations(true)")) {
  fail("editor must stay decorations(true) — native title-bar carries icon.ico");
}
if (!stack.includes("decorations(true)")) {
  fail("stack must stay decorations(true) — native title-bar carries icon.ico");
}

console.log("ok icons");
