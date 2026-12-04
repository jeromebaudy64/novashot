import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const fail = (msg) => {
  console.error(msg);
  process.exit(1);
};
const read = (p) => readFileSync(join(root, p), "utf8");

const selectPath = join(root, "src/select.ts");
if (!existsSync(selectPath)) fail("src/select.ts missing");

const loadSelect = (src) => {
  const stripped = src
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .replace(/\/\/[^\n]*/g, "")
    .replace(/\bexport\s+type\s+\w+\s*=\s*\{[\s\S]*?\};/g, "")
    .replace(/\bexport\s+/g, "")
    .replace(/:\s*(Rect|Bounds|Point|boolean|number|string)(\s*\|\s*null)?\b/g, "");
  try {
    return new Function(
      `${stripped}\nreturn { normalizeRect, isCommitSize, toVirtual, intersectLocal, zoneHud };`,
    )();
  } catch (err) {
    fail(`src/select.ts did not evaluate: ${err}`);
  }
};

const { normalizeRect, isCommitSize, toVirtual, intersectLocal, zoneHud } = loadSelect(
  read("src/select.ts"),
);
if (typeof normalizeRect !== "function") fail("normalizeRect missing");
if (typeof isCommitSize !== "function") fail("isCommitSize missing");
if (typeof toVirtual !== "function") fail("toVirtual missing");
if (typeof intersectLocal !== "function") fail("intersectLocal missing");
if (typeof zoneHud !== "function") fail("zoneHud missing");

const eq = (got, want, label) => {
  if (JSON.stringify(got) !== JSON.stringify(want)) {
    fail(`${label}: got ${JSON.stringify(got)} want ${JSON.stringify(want)}`);
  }
};

eq(normalizeRect(10, 10, 4, 2), { x: 4, y: 2, width: 6, height: 8 }, "normalizeRect(10,10,4,2)");

const tiny = normalizeRect(0, 0, 1, 1);
if (isCommitSize(tiny.width, tiny.height) !== false) {
  fail("(0,0,1,1) → isCommitSize must be false");
}
const ok = normalizeRect(0, 0, 2, 2);
if (isCommitSize(ok.width, ok.height) !== true) {
  fail("(0,0,2,2) → isCommitSize must be true");
}
if (isCommitSize(2, 1) !== false) fail("isCommitSize(2,1) must be false");
if (isCommitSize(1, 2) !== false) fail("isCommitSize(1,2) must be false");

// Lot 2.1 — référentiel virtuel : A primaire, B à droite, C à gauche (origine négative).
const A = { x: 0, y: 0, width: 1920, height: 1080 };
const B = { x: 1920, y: 0, width: 2560, height: 1440 };
const C = { x: -1920, y: 0, width: 1920, height: 1080 };

eq(toVirtual(10, 20, A), { x: 10, y: 20 }, "toVirtual on the primary");
eq(toVirtual(10, 20, B), { x: 1930, y: 20 }, "toVirtual on the right monitor");
eq(toVirtual(10, 20, C), { x: -1910, y: 20 }, "toVirtual on the left monitor");

const onB = { x: 2000, y: 100, width: 50, height: 40 };
eq(
  intersectLocal(onB, B),
  { x: 80, y: 100, width: 50, height: 40 },
  "a zone on B is local to B",
);
if (intersectLocal(onB, A) !== null) {
  fail("a zone entirely on B must not be drawn on A");
}

const straddle = { x: 1900, y: 100, width: 60, height: 40 };
eq(
  intersectLocal(straddle, A),
  { x: 1900, y: 100, width: 20, height: 40 },
  "A keeps the 20 px left of the edge",
);
eq(
  intersectLocal(straddle, B),
  { x: 0, y: 100, width: 40, height: 40 },
  "B keeps the 40 px right of the edge",
);

eq(
  intersectLocal({ x: -100, y: 10, width: 50, height: 60 }, C),
  { x: 1820, y: 10, width: 50, height: 60 },
  "negative virtual origin",
);
eq(
  intersectLocal({ x: -500, y: -200, width: 4000, height: 3000 }, A),
  { x: 0, y: 0, width: 1920, height: 1080 },
  "the drawn rect never leaves the monitor",
);
if (intersectLocal({ x: 10, y: 10, width: 0, height: 40 }, A) !== null) {
  fail("a 0 px wide rect has no intersection");
}
if (intersectLocal({ x: 10, y: 10, width: 40, height: 0 }, A) !== null) {
  fail("a 0 px tall rect has no intersection");
}
if (intersectLocal({ x: 1920, y: 0, width: 10, height: 10 }, A) !== null) {
  fail("x = width is already the next monitor");
}

// ───────── Lot 2.4 — le HUD du tracé porte les cotes de L'ENSEMBLE, pas de l'intersection ────
//
// Balayage de six couples, dont les dégénérés et un couple à quatre chiffres. La borne est
// **déclarée** : ce sont ces six-là qui sont exercés, pas l'ensemble des entiers.
for (const [w, h, want] of [
  [60, 40, "60 × 40"],
  [2, 2, "2 × 2"],
  [1920, 1080, "1920 × 1080"],
  [5120, 1440, "5120 × 1440"],
  [1, 1, "1 × 1"],
  [0, 0, "0 × 0"],
]) {
  if (zoneHud(w, h) !== want) fail(`zoneHud(${w}, ${h}) → "${zoneHud(w, h)}" want "${want}"`);
}
// Le séparateur est le multiplié « × », pas un x latin : c'est ce que la maquette affiche.
if (!zoneHud(4, 5).includes("×")) fail("zoneHud must use the multiplication sign U+00D7");
// Deux nombres en entrée, un libellé en sortie : il n'existe aucun paramètre par lequel un
// nom d'écran pourrait entrer dans le HUD du tracé.
if (zoneHud.length !== 2) {
  fail(
    `zoneHud must take width and height only — a third parameter is how a monitor name would ` +
      `reach the trace HUD (arity ${zoneHud.length})`,
  );
}

const tsx = read("src/overlay.tsx");
const css = read("src/overlay.css");
for (const [rel, hay] of [
  ["src/overlay.tsx", tsx],
  ["src/overlay.css", css],
]) {
  if (/--ns-plasma/.test(hay)) fail(`${rel} must not use --ns-plasma`);
  if (/#ff8a3d/i.test(hay)) fail(`${rel} must not use plasma hex`);
}

if (!/from\s+["']\.\/select["']/.test(tsx)) {
  fail('src/overlay.tsx must import from "./select"');
}
if (!/\bnormalizeRect\b/.test(tsx)) fail("src/overlay.tsx must call normalizeRect");
if (!/\bisCommitSize\b/.test(tsx)) fail("src/overlay.tsx must call isCommitSize");
if (!/\bsetPointerCapture\b/.test(tsx)) {
  fail("src/overlay.tsx must setPointerCapture on pointerdown");
}
if (!/\bcancel_session\b/.test(tsx)) fail("src/overlay.tsx must invoke cancel_session on Esc");
if (!/invoke\(\s*["']commit_zone["']/.test(tsx)) {
  fail('src/overlay.tsx must invoke("commit_zone") when isCommitSize');
}
if (!/overlay-frozen/.test(tsx)) {
  fail("src/overlay.tsx must listen to overlay-frozen to reload a reused webview");
}

// Lot 2.4 — le HUD du tracé est alimenté par les cotes que le backend a DIFFUSÉES, jamais par
// l'intersection locale. C'est la limite connue du lot 2.1 (« le HUD affiche les cotes de
// l'intersection ») et c'est ce guard qui l'empêche de revenir. Niveau ② de l'escalier : il
// attrape le débranchement, pas l'indirection. Le niveau ③ du calcul est en Rust
// (`stitch_size`), et celui du câblage est le banc CDP, qui n'est pas un gate.
if (!/\bzoneHud\b/.test(tsx)) fail("src/overlay.tsx must render the trace HUD through zoneHud");
const zoneHudCall = tsx.match(/zoneHud\(([^)]*)\)/);
if (!zoneHudCall) fail("src/overlay.tsx must call zoneHud with arguments");
if (/\blocal\b/.test(zoneHudCall[1])) {
  fail(
    `the trace HUD must show the size of the WHOLE zone, served by the backend — never the ` +
      `local intersection (lot 2.1 limit, lifted by 2.4): zoneHud(${zoneHudCall[1]})`,
  );
}
// Les cotes HUD sont painted.width / painted.height (échelle de sortie), jamais
// painted.rect.width / painted.rect.height (rectangle virtuel). `\bpainted\b` seul
// laissait passer ce second appel — sonde différentielle du 2026-08-24.
const hudArgs = zoneHudCall[1].replace(/\s+/g, "");
if (hudArgs !== "painted.width,painted.height") {
  fail(
    `the trace HUD must call zoneHud(painted.width, painted.height) — the composed size ` +
      `the backend broadcast, never painted.rect.* (the virtual rect): zoneHud(${zoneHudCall[1]})`,
  );
}
// La part dessinée sur CET écran reste, elle, l'intersection locale du rectangle diffusé.
if (!/intersectLocal\(\s*painted\.rect/.test(tsx)) {
  fail("each overlay must draw intersectLocal(painted.rect, its own bounds)");
}

if (!/box-shadow:\s*0\s+0\s+0\s+9999px\s+var\(--ns-veil\)/.test(css)) {
  fail("overlay.css marquee must punch a hole with box-shadow 9999px --ns-veil");
}
if (!/outline:\s*var\(--ns-marquee-w\)\s+solid\s+var\(--ns-marquee\)/.test(css)) {
  fail("overlay.css marquee must use outline --ns-marquee");
}
if (!/--ns-hud-bg/.test(css)) fail("overlay.css HUD must use --ns-hud-bg");
if (!/--ns-hud-line/.test(css)) fail("overlay.css HUD must use --ns-hud-line");
if (!/--ns-hud-text/.test(css)) fail("overlay.css HUD must use --ns-hud-text");

console.log("ok select");
