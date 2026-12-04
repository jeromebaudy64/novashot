// Lot 3.1 — ouvrir l'éditeur : Annoter / ⏎, chrome Windows natif, capture gelée, Échap.
// Lot 3.2 — barre : 4 outils, 6 pastilles, 3 épaisseurs, pose ; flou = mosaïque.
// Lot 3.3 — undo / Copier annoté / Enregistrer (dialogue) / Terminé.
// Lot 4.2 — Enregistrer (foot) silent ; Enregistrer sous… / Ctrl+S restent le dialogue.
// Lot 3.4 — zoom (vue seule) + Glisser le fichier annoté.
// Oracle : .claude/specs/phase-3-editeur-annotation.md § 3.1 · § 3.2 · § 3.3 · § 3.4
import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const fail = (msg) => {
  console.error(msg);
  process.exit(1);
};
const read = (p) => readFileSync(join(root, p), "utf8").replace(/\r\n/g, "\n");
const eq = (got, want, label) => {
  if (JSON.stringify(got) !== JSON.stringify(want)) {
    fail(`${label}\n  got  ${JSON.stringify(got)}\n  want ${JSON.stringify(want)}`);
  }
};

const tsxPath = join(root, "src/editor.tsx");
const cssPath = join(root, "src/editor.css");
const rsPath = join(root, "src-tauri/src/editor.rs");
if (!existsSync(tsxPath)) fail("src/editor.tsx missing");
if (!existsSync(cssPath)) fail("src/editor.css missing");
if (!existsSync(rsPath)) fail("src-tauri/src/editor.rs missing");

const tsx = read("src/editor.tsx");
const css = read("src/editor.css");
const rs = read("src-tauri/src/editor.rs");
const prod = rs.split("#[cfg(test)]")[0];
const main = read("src/main.tsx");
const libRs = read("src-tauri/src/lib.rs");

if (!/--ns-canvas/.test(css) && !/--ns-canvas/.test(tsx)) {
  fail("editor must paint the aire with --ns-canvas");
}
if (!/<img\b/.test(tsx)) fail("src/editor.tsx must render the capture as <img>");
if (!/convertFileSrc/.test(tsx)) {
  fail("src/editor.tsx must load the capture via convertFileSrc");
}

for (const fire of ["#ff5f57", "#febc2e", "#28c840"]) {
  if (tsx.includes(fire) || css.includes(fire) || prod.includes(fire)) {
    fail(`macOS traffic light ${fire} must not appear on the product editor`);
  }
}

const shotBlock =
  css.match(/\.ns-editor-shot\s*\{[^}]*\}/) || css.match(/img\s*\{[^}]*\}/);
if (shotBlock && /--ns-plasma|#ff8a3d/i.test(shotBlock[0])) {
  fail("captured editor image must not use plasma");
}
if (/<img[^>]*--ns-plasma/.test(tsx) || /<img[^>]*#ff8a3d/i.test(tsx)) {
  fail("captured <img> must not be tinted with plasma");
}

if (!/event\.key === ["']Escape["']/.test(tsx)) {
  fail("src/editor.tsx must close on Escape");
}
if (!/invoke\(\s*["']close_editor["']/.test(tsx)) {
  fail('src/editor.tsx must invoke("close_editor") on Escape');
}

const snapCall = tsx.match(/invoke(<[^>]*>)?\(\s*["']editor_snapshot["'][^)]*\)/);
if (!snapCall) fail('src/editor.tsx must invoke("editor_snapshot")');
if (!/invoke(<[^>]*>)?\(\s*["']editor_snapshot["']\s*\)/.test(snapCall[0])) {
  fail(
    `editor_snapshot must be invoked with NO payload — the front does not choose the path: ${snapCall[0]}`,
  );
}

if (!/surface === ["']editor["']/.test(main)) {
  fail('src/main.tsx must route surface=editor');
}

const capability = JSON.parse(read("src-tauri/capabilities/default.json"));
const windows = capability.windows;
if (!Array.isArray(windows)) fail("capabilities/default.json: windows must be an array");
const editorEntries = windows.filter((w) => w === "editor" || String(w).startsWith("editor-"));
if (editorEntries.length !== 1) {
  fail(
    `capabilities/default.json must carry exactly one editor entry (the glob), got ${JSON.stringify(editorEntries)}`,
  );
}
if (editorEntries[0] !== "editor-*") {
  fail(
    `capabilities/default.json must cover editors by the pattern "editor-*", got "${editorEntries[0]}"`,
  );
}
for (const kept of ["main", "widget", "overlay-*"]) {
  if (!windows.includes(kept)) fail(`capabilities/default.json must keep ${kept}`);
}

if (!/fn\s+editor_label\s*\(/.test(prod)) {
  fail("src-tauri/src/editor.rs must expose editor_label(n)");
}
if (!prod.includes("decorations(true)")) {
  fail("editor window must use decorations(true) — native Windows chrome, DS §07");
}
if (prod.includes("transparent(true)")) {
  fail("editor window must not be transparent");
}
const fnBody = (src, name) => {
  const start = src.indexOf(`fn ${name}`);
  if (start < 0) fail(`editor.rs must declare fn ${name}`);
  const open = src.indexOf("{", start);
  let depth = 0;
  for (let i = open; i < src.length; i += 1) {
    if (src[i] === "{") depth += 1;
    else if (src[i] === "}") {
      depth -= 1;
      if (depth === 0) return src.slice(start, i + 1);
    }
  }
  fail(`editor.rs: fn ${name} is unclosed`);
};
const openBody = fnBody(prod, "open");
const hideBody = fnBody(prod, "hide");
if (openBody.includes(".destroy()") || hideBody.includes(".destroy()")) {
  fail("editor open/hide must not destroy from this call (PR #12): teardown is off IPC");
}

const libCode = libRs.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/[^\n]*/g, "");
for (const command of [
  "open_editor",
  "close_editor",
  "editor_snapshot",
  "copy_annotated",
  "finish_editor",
  "save_annotated",
  "save_annotated_silent",
  "drag_annotated",
]) {
  if (!libCode.includes(command)) {
    fail(`src-tauri/src/lib.rs must register session::${command} in invoke_handler`);
  }
}

// ───────────────────────── 3.2 modèle pur, asserté par valeur ─────────────────────────

const toolsPath = join(root, "src/tools.ts");
if (!existsSync(toolsPath)) fail("src/tools.ts missing");
const toolsSrc = read("src/tools.ts");

const loadTools = (src) => {
  const stripped = src
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .replace(/\/\/[^\n]*/g, "")
    .replace(/export\s+type\s+\w+\s*=\s*\{[\s\S]*?\};/g, "")
    .replace(/export\s+type\s+\w+\s*=\s*[^;]*;/g, "")
    .replace(/\s+as const\b/g, "")
    .replace(/:\s*readonly\s+\w+(\[\])?/g, "")
    .replace(/:\s*ReadonlyArray<[^>]*>/g, "")
    .replace(/:\s*ArrayLike<[^>]*>/g, "")
    .replace(/:\s*(number|string|boolean)(\s*\|\s*null)?(\[\])?/g, "")
    .replace(
      /:\s*(ToolId|Point|ArrowMark|RectMark|TextMark|BlurMark|Mark|Tool|History|Uint8Array|number\[\])(\s*\|\s*\w+)*(\[\])*/g,
      "",
    )
    .replace(/\bexport\s+/g, "");
  const leftover = stripped.match(/:\s*([A-Z]\w*)\s*(?=[,);={]|$)/m);
  if (leftover) {
    fail(
      `src/tools.ts carries a type annotation this gate does not strip: "${leftover[1]}". Add it to the stripper in scripts/check-editor.mjs.`,
    );
  }
  try {
    return new Function(
      `${stripped}\nreturn { TOOLS, SWATCHES, STROKES, defaults, toolByKey, selectTool, placeArrow, placeRect, placeText, placeBlur, textFrame, mosaic, emptyHistory, pushMark, undo, redo };`,
    )();
  } catch (err) {
    return fail(`src/tools.ts did not evaluate: ${err}`);
  }
};

const T = loadTools(toolsSrc);
for (const name of [
  "TOOLS",
  "SWATCHES",
  "STROKES",
  "defaults",
  "toolByKey",
  "selectTool",
  "placeArrow",
  "placeRect",
  "placeText",
  "placeBlur",
  "textFrame",
  "mosaic",
  "emptyHistory",
  "pushMark",
  "undo",
  "redo",
]) {
  if (T[name] === undefined) fail(`src/tools.ts must export ${name}`);
}

// Libellés : le catalogue (`src/i18n.ts`, sans import, transpilé seul). Les attendus restent
// écrits à la main, en français et en anglais.
const tsc = (await import("typescript")).default;
const catalogJs = tsc.transpileModule(read("src/i18n.ts"), {
  compilerOptions: { module: tsc.ModuleKind.ESNext, target: tsc.ScriptTarget.ES2020 },
}).outputText;
const { CATALOG } = await import(
  `data:text/javascript;base64,${Buffer.from(catalogJs).toString("base64")}`
);
const FR = CATALOG.fr;
const EN = CATALOG.en;

// « Exactement 4 outils : Flèche, Rectangle, Texte, Flou, dans cet ordre. »
// Assertion de VALEUR sur le tableau entier — le compte n'est pas un motif « pas de 5ᵉ ».
// Le modèle porte l'identifiant et la touche ; le libellé est celui du catalogue, par id.
eq(
  T.TOOLS,
  [
    { id: "arrow", key: "1" },
    { id: "rect", key: "2" },
    { id: "text", key: "3" },
    { id: "blur", key: "4" },
  ],
  "TOOLS must be arrow, rect, text, blur (keys 1–4), in bar order",
);
eq(T.TOOLS.length, 4, "TOOLS must have length 4");
eq(
  T.TOOLS.map((tool) => FR.tools[tool.id]),
  ["Flèche", "Rectangle", "Texte", "Flou"],
  "TOOLS labels must be Flèche, Rectangle, Texte, Flou, in bar order",
);
eq(
  T.TOOLS.map((tool) => EN.tools[tool.id]),
  ["Arrow", "Rectangle", "Text", "Blur"],
  "TOOLS labels must be Arrow, Rectangle, Text, Blur in English",
);

eq(
  T.SWATCHES,
  ["#f23d3d", "#ff8a3d", "#ffb888", "#e9ebf0", "#8b93a1", "#08090b"],
  "SWATCHES must be the six closed hexes, in spec order",
);
eq(T.SWATCHES.length, 6, "SWATCHES must have length 6");

eq(T.STROKES, [2, 4, 6], "STROKES must be 2, 4, 6 px");
eq(T.STROKES.length, 3, "STROKES must have length 3");

eq(
  T.defaults(),
  { tool: "arrow", swatch: "#f23d3d", stroke: 4 },
  "defaults: Flèche, #f23d3d, 4 px",
);

// Touches nues 1–4. Balayage des quatre chiffres plus deux hors-domaine (l'espace des
// chaînes n'est pas fermé : toute autre touche rend null, échantillonné ici).
eq(T.toolByKey("1"), "arrow", "key 1 → Flèche");
eq(T.toolByKey("2"), "rect", "key 2 → Rectangle");
eq(T.toolByKey("3"), "text", "key 3 → Texte");
eq(T.toolByKey("4"), "blur", "key 4 → Flou");
eq(T.toolByKey("5"), null, "key 5 is not a tool");
eq(T.toolByKey("a"), null, "letter keys are not tools");
if (T.toolByKey.length !== 1) {
  fail(`toolByKey must take the key alone, got arity ${T.toolByKey.length}`);
}

// Un seul outil actif : cliquer un outil le sélectionne, toujours. Domaine fermé 4 × 4.
for (const current of T.TOOLS) {
  for (const clicked of T.TOOLS) {
    eq(
      T.selectTool(current.id, clicked.id),
      clicked.id,
      `selectTool(${current.id}, ${clicked.id})`,
    );
  }
}

// ───────────────────────── 3.2 pose, par valeur ─────────────────────────

const arrow = T.placeArrow({ x: 0, y: 0 }, { x: 100, y: 0 }, "#f23d3d", 4);
eq(arrow.kind, "arrow", "placeArrow.kind");
eq(arrow.from, { x: 0, y: 0 }, "arrow from");
eq(arrow.to, { x: 100, y: 0 }, "arrow to — two points, 0 courbure");
eq(arrow.color, "#f23d3d", "arrow color is the current swatch");
eq(arrow.stroke, 4, "arrow stroke is the current thickness");
if (arrow.curve !== undefined && arrow.curve !== null && arrow.curve !== false) {
  fail("arrow must have 0 courbure");
}
eq(arrow.head[0], arrow.to, "arrow head tip is solidary with the end point");
eq(arrow.head.length, 3, "arrow head is a filled triangle (3 points)");
if (arrow.head[1].x !== arrow.head[2].x) {
  fail("horizontal arrow head must be symmetric about the shaft");
}
if (arrow.head[1].y + arrow.head[2].y !== 0) {
  fail("horizontal arrow head must be symmetric about the x-axis");
}

const rect = T.placeRect({ x: 10, y: 20 }, { x: 50, y: 80 }, "#ffb888", 2);
eq(rect.kind, "rect", "placeRect.kind");
eq(rect.fill, false, "rectangle is contour only, 0 fill");
eq(rect.rx, 0, "rectangle corners are sharp");
eq(rect.x, 10, "rect x");
eq(rect.y, 20, "rect y");
eq(rect.width, 40, "rect width");
eq(rect.height, 60, "rect height");
eq(rect.color, "#ffb888", "rect color is the current swatch");
eq(rect.stroke, 2, "rect stroke is the current thickness");
eq(rect.handles.length, 4, "rectangle has exactly 4 handles");
eq(
  rect.handles,
  [
    { x: 10, y: 20 },
    { x: 50, y: 20 },
    { x: 50, y: 80 },
    { x: 10, y: 80 },
  ],
  "rectangle handles are the four corners",
);

const text = T.placeText(5, 6, "hello", "#e9ebf0");
eq(text.kind, "text", "placeText.kind");
eq(text.fontFamily, "IBM Plex Sans", "text is IBM Plex Sans");
eq(text.fontWeight, 600, "text is weight 600");
eq(text.color, "#e9ebf0", "text color is the current swatch");
eq(T.textFrame(true), "dashed", "text frame is dashed while editing");
eq(T.textFrame(false), "none", "text frame disappears when not editing");

const blur = T.placeBlur({ x: 0, y: 0 }, { x: 20, y: 12 }, 4);
eq(blur.kind, "blur", "placeBlur.kind");
eq(blur.tile, 4, "blur tile is the stroke");
eq(blur.width, 20, "blur width");
eq(blur.height, 12, "blur height");
for (const tile of T.STROKES) {
  eq(T.placeBlur({ x: 0, y: 0 }, { x: 8, y: 8 }, tile).tile, tile, `blur tile follows stroke ${tile}`);
}

// ───────────────────────── 3.2 flou = mosaïque, 0 gaussien ─────────────────────────
//
// Buffer connu 8×4 : 4 colonnes rouges, 4 bleues. Pavé = 4. Les bords de pavé restent
// francs — un gaussien teinterait (3,0) et (4,0) l'un de l'autre.
// Balayage déclaré : tile ∈ {2, 4, 6} (les trois épaisseurs). L'espace des entiers n'est
// pas fermé : tile = 1 est un témoin d'identité sur un pixel isolé.

const px = (buf, width, x, y) => {
  const i = (y * width + x) * 4;
  return [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]];
};

const splitRB = () => {
  const out = [];
  for (let y = 0; y < 4; y += 1) {
    for (let x = 0; x < 8; x += 1) {
      if (x < 4) out.push(255, 0, 0, 255);
      else out.push(0, 0, 255, 255);
    }
  }
  return out;
};

const mosaicked = T.mosaic(splitRB(), 8, 4, 0, 0, 8, 4, 4);
eq(px(mosaicked, 8, 3, 0), [255, 0, 0, 255], "tile edge (3,0) stays red — 0 gaussian bleed");
eq(px(mosaicked, 8, 4, 0), [0, 0, 255, 255], "tile edge (4,0) stays blue — 0 gaussian bleed");
for (let y = 0; y < 4; y += 1) {
  for (let x = 0; x < 4; x += 1) {
    eq(px(mosaicked, 8, x, y), [255, 0, 0, 255], `left tile pixel (${x},${y}) is uniform red`);
  }
  for (let x = 4; x < 8; x += 1) {
    eq(px(mosaicked, 8, x, y), [0, 0, 255, 255], `right tile pixel (${x},${y}) is uniform blue`);
  }
}

// Pixel blanc isolé dans un champ noir : le pavé voisin reste 0. Un noyau 3×3 / gaussien
// y écrirait une valeur > 0.
const field = () => {
  const out = [];
  for (let i = 0; i < 8 * 8; i += 1) out.push(0, 0, 0, 255);
  return out;
};
const isolated = field();
isolated[(1 * 8 + 1) * 4] = 255;
isolated[(1 * 8 + 1) * 4 + 1] = 255;
isolated[(1 * 8 + 1) * 4 + 2] = 255;
const after = T.mosaic(isolated, 8, 8, 0, 0, 8, 8, 4);
eq(px(after, 8, 5, 1), [0, 0, 0, 255], "neighbor tile stays black — mosaic, not a gaussian");
eq(px(after, 8, 4, 0), [0, 0, 0, 255], "tile at x=4 is a new tile and stays black");
const mean = Math.floor(255 / 16);
eq(px(after, 8, 0, 0), [mean, mean, mean, 255], "the tile holding the white pixel is the mean of 16");
eq(px(after, 8, 3, 3), [mean, mean, mean, 255], "every pixel of that tile is the same mean");

// tile ∈ {2, 4, 6} : le pavé SUIT l'épaisseur. Si mosaic ignorait tile, 2 et 4 donneraient
// le même buffer. Un damier pair moyennerait à 127 pour 2 et pour 4 — on pose donc un
// pixel unique par case (R=x, G=y) pour que la moyenne d'un pavé 2×2 ne soit pas celle
// d'un pavé 4×4.
const unique = () => {
  const out = [];
  for (let y = 0; y < 8; y += 1) {
    for (let x = 0; x < 8; x += 1) {
      out.push(x, y, 7, 255);
    }
  }
  return out;
};
const by2 = T.mosaic(unique(), 8, 8, 0, 0, 8, 8, 2);
const by4 = T.mosaic(unique(), 8, 8, 0, 0, 8, 8, 4);
const by6 = T.mosaic(unique(), 8, 8, 0, 0, 8, 8, 6);
if (JSON.stringify(by2) === JSON.stringify(by4)) {
  fail("mosaic(tile=2) must differ from mosaic(tile=4) — the tile is the stroke");
}
if (JSON.stringify(by4) === JSON.stringify(by6)) {
  fail("mosaic(tile=4) must differ from mosaic(tile=6) — the tile is the stroke");
}
eq(px(by2, 8, 0, 0), px(by2, 8, 1, 1), "tile=2: the 2×2 square is uniform");

const mosaicFn = toolsSrc.match(/export function mosaic\([\s\S]*?\n\}/);
if (!mosaicFn) fail("src/tools.ts must export function mosaic(...)");
for (const banned of ["gaussian", "gauss", "sigma", "kernel", "Math.exp"]) {
  if (mosaicFn[0].toLowerCase().includes(banned.toLowerCase())) {
    fail(`mosaic must not be a gaussian (found ${banned})`);
  }
}

// ───────────────────────── 3.2 barre : le rendu suit le modèle ─────────────────────────

if (!/from\s+["']\.\/tools["']/.test(tsx)) {
  fail('src/editor.tsx must import its model from "./tools"');
}
for (const symbol of ["TOOLS", "SWATCHES", "STROKES", "toolByKey", "defaults"]) {
  if (!new RegExp(`\\b${symbol}\\b`).test(tsx)) {
    fail(`src/editor.tsx must use ${symbol} from src/tools.ts`);
  }
}
if (!/TOOLS\.map\(/.test(tsx)) {
  fail("src/editor.tsx must map TOOLS to render the four tool buttons");
}
if (!/SWATCHES\.map\(/.test(tsx)) {
  fail("src/editor.tsx must map SWATCHES to render the six swatches");
}
if (!/STROKES\.map\(/.test(tsx)) {
  fail("src/editor.tsx must map STROKES to render the three thicknesses");
}

const toolKeyCall = tsx.match(/\btoolByKey\(([^)]*)\)/);
if (!toolKeyCall) fail("src/editor.tsx must call toolByKey(...) on keydown");
if (!/event\.key/.test(toolKeyCall[1])) {
  fail(
    `src/editor.tsx must call toolByKey(event.key) — keys 1–4 are local to this window: got toolByKey(${toolKeyCall[1]})`,
  );
}

for (const literal of ["Flèche", "Rectangle", "Texte", "Flou"]) {
  if (tsx.includes(`"${literal}"`) || tsx.includes(`'${literal}'`) || tsx.includes(`>${literal}<`)) {
    fail(`src/editor.tsx must take "${literal}" from the catalogue, never inline it`);
  }
}
for (const banned of ["Ellipse", "Surligneur", "Highlighter", "Badge"]) {
  if (new RegExp(`\\b${banned}\\b`, "i").test(tsx) || new RegExp(`\\b${banned}\\b`, "i").test(toolsSrc)) {
    fail(`spec 3.2 forbids a ${banned} tool (v2, DS §08)`);
  }
}

const tbarAt = tsx.search(/className=["'`]tbar\b/);
if (tbarAt < 0) fail('src/editor.tsx must render className="tbar" (DS §03, App §02)');
const tbarOpen = tsx.lastIndexOf("<", tbarAt);
const afterOpen = tsx.indexOf(">", tbarAt);
if (tbarOpen < 0 || afterOpen < 0) fail("src/editor.tsx: tbar opening tag is unclosed");
let depth = 1;
let i = afterOpen + 1;
while (i < tsx.length && depth > 0) {
  const nextOpen = tsx.indexOf("<", i);
  if (nextOpen < 0) break;
  if (tsx.startsWith("</", nextOpen)) {
    depth -= 1;
    const end = tsx.indexOf(">", nextOpen);
    if (depth === 0) {
      i = end + 1;
      break;
    }
    i = end + 1;
    continue;
  }
  const end = tsx.indexOf(">", nextOpen);
  if (end < 0) break;
  if (!tsx.startsWith("<!", nextOpen) && !/\/\s*>$/.test(tsx.slice(nextOpen, end + 1))) {
    depth += 1;
  }
  i = end + 1;
}
const tbarBlock = tsx.slice(tbarOpen, i);
if (!/TOOLS\.map\(/.test(tbarBlock)) {
  fail("the .tbar block must map TOOLS — the four tool buttons come from the closed list");
}
const toolMaps = (tbarBlock.match(/TOOLS\.map\(/g) ?? []).length;
if (toolMaps !== 1) {
  fail(`the .tbar block must hold exactly one TOOLS.map(, got ${toolMaps}`);
}

const toolButtons = tbarBlock.match(/<button\b[\s\S]*?>/g) ?? [];
const titledTools = toolButtons.filter((tag) => /title=\{t\.tools\[tool\.id\]\}/.test(tag));
if (titledTools.length !== 1) {
  fail(
    `the .tbar must render tool buttons from the TOOLS map, titled from the catalogue (title={t.tools[tool.id]}), got ${titledTools.length} matching <button> tags`,
  );
}

// ───────────────────────── 3.2 plasma chrome, jamais sur le bitmap ─────────────────────────

const cssBare = css.replace(/\/\*[\s\S]*?\*\//g, "");
const rules = [];
const ruleRe = /([^{}]+)\{([^{}]*)\}/g;
let match;
while ((match = ruleRe.exec(cssBare)) !== null) {
  rules.push({ selector: match[1].trim().replace(/\s+/g, " "), body: match[2] });
}
if (rules.length === 0) fail("src/editor.css holds no rule");

const tbarRule = rules.find((rule) => /(^|,\s*)\.tbar(\s|,|$)/.test(rule.selector));
if (!tbarRule) fail("src/editor.css must style .tbar");
if (!/--ns-e3/.test(tbarRule.body)) {
  fail(".tbar must use box-shadow: var(--ns-e3) (App §02, floating bar)");
}

const tbtnOn = rules.filter((rule) => /\.tbtn\.on\b|\.tbtn\.on\s/.test(rule.selector) || rule.selector === ".tbtn.on");
if (tbtnOn.length === 0) fail("src/editor.css must style .tbtn.on (the one active tool)");
if (!tbtnOn.some((rule) => /--ns-plasma|#ff8a3d/i.test(rule.body))) {
  fail("the active tool .tbtn.on must carry plasma");
}

const dotOn = rules.filter((rule) => /(^|,\s*)\.dot\.on\b/.test(rule.selector) || rule.selector === ".dot.on");
if (dotOn.length === 0) fail("src/editor.css must style .dot.on (the active swatch)");
if (dotOn.some((rule) => /--ns-plasma|#ff8a3d/i.test(rule.body))) {
  fail("the active swatch .dot.on must NOT be a plasma ring — mark it in light ink (--ns-text)");
}
if (!dotOn.some((rule) => /--ns-text\b|#e9ebf0/i.test(rule.body))) {
  fail("the active swatch .dot.on must be marked in light ink (--ns-text / #e9ebf0)");
}

const strokeOn = rules.filter(
  (rule) => /\.tbar-stroke\.on\b/.test(rule.selector) || rule.selector === ".tbar-stroke.on",
);
if (strokeOn.length === 0) fail("src/editor.css must style .tbar-stroke.on (the active thickness)");
if (!strokeOn.some((rule) => /--ns-plasma|#ff8a3d/i.test(rule.body))) {
  fail("the active thickness .tbar-stroke.on must carry plasma");
}

if (/<img[^>]*(--ns-plasma|#ff8a3d)/i.test(tsx)) {
  fail("captured <img> must not be tinted with plasma");
}
if (shotBlock && /--ns-plasma|#ff8a3d/i.test(shotBlock[0])) {
  fail("captured .ns-editor-shot must not use plasma");
}

// ───────────────────────── 3.3 undo / redo, par valeur ─────────────────────────
//
// Deux tracés posés : Ctrl+Z retire le dernier, le précédent reste ; Ctrl+Maj+Z le
// rétablit. Assertion de VALEUR sur les tableaux, et par valeur : undo ne mute pas
// l'historique reçu.

const firstMark = T.placeArrow({ x: 0, y: 0 }, { x: 10, y: 0 }, "#f23d3d", 4);
const secondMark = T.placeRect({ x: 1, y: 2 }, { x: 8, y: 9 }, "#ffb888", 2);

const empty = T.emptyHistory();
eq(empty.present, [], "empty history has no strokes");
eq(empty.past, [], "empty history has no undo stack");
eq(empty.future, [], "empty history has no redo stack");

const one = T.pushMark(empty, firstMark);
eq(one.present, [firstMark], "pushMark appends the stroke by value");
eq(empty.present, [], "pushMark must not mutate the history it received");

const two = T.pushMark(one, secondMark);
eq(two.present, [firstMark, secondMark], "two strokes sit in present, in order");

const undone = T.undo(two);
eq(undone.present, [firstMark], "Ctrl+Z drops the last stroke, the previous remains");
eq(undone.future, [two.present], "the cancelled stroke is kept for redo");
eq(two.present, [firstMark, secondMark], "undo must not mutate the history it received");

const redone = T.redo(undone);
eq(redone.present, [firstMark, secondMark], "Ctrl+Maj+Z restores the cancelled stroke");
eq(redone.future, [], "redo consumes the restored stroke");

const stillEmpty = T.undo(empty);
eq(stillEmpty, empty, "undo of an empty stack is identity");
const stillFull = T.redo(two);
eq(stillFull, two, "redo with nothing to restore is identity");

const afterUndoThenPush = T.pushMark(undone, secondMark);
eq(afterUndoThenPush.future, [], "a new stroke after undo drops the redo stack");

for (const symbol of ["emptyHistory", "pushMark", "undo", "redo"]) {
  if (!new RegExp(`\\b${symbol}\\b`).test(tsx)) {
    fail(`src/editor.tsx must use ${symbol} from src/tools.ts`);
  }
}

// ───────────────────────── 3.3 raccourcis locaux Ctrl, jamais globaux ──────────
//
// Transposition Windows DS §07 : ⌘ → Ctrl. Le seul raccourci global reste Alt+S.

if (/\bmetaKey\b/.test(tsx) && !/\bctrlKey\b/.test(tsx)) {
  fail("editor shortcuts must use Ctrl on Windows (DS §07 ⌘ → Ctrl), not metaKey alone");
}
if (!/\bevent\.ctrlKey\b/.test(tsx)) {
  fail("src/editor.tsx must read event.ctrlKey for Copier / undo / Enregistrer");
}

const onKey = tsx.match(/const onKey[\s\S]*?window\.addEventListener\(\s*["']keydown["']/);
if (!onKey) fail("src/editor.tsx must listen to keydown on this window (shortcuts are local)");

const keyBody = tsx.match(/const onKey[\s\S]*?\n {2}\}, \[/)?.[0] ?? tsx;
if (!/ctrlKey/.test(keyBody) || !/["']c["']/.test(keyBody.toLowerCase())) {
  fail("src/editor.tsx must handle Ctrl+C locally (copy annotated)");
}
if (!/ctrlKey/.test(keyBody) || !/shiftKey/.test(keyBody) || !/["']z["']/i.test(keyBody)) {
  fail("src/editor.tsx must handle Ctrl+Maj+Z locally (redo)");
}
if (!/ctrlKey/.test(keyBody) || !/["']s["']/.test(keyBody.toLowerCase())) {
  fail("src/editor.tsx must handle Ctrl+S locally (same save dialog)");
}

const hotkey = read("src-tauri/src/hotkey.rs");
const hotkeyProd = hotkey.split("#[cfg(test)]")[0];
for (const combo of ["Control+C", "Ctrl+C", "Control+Z", "Ctrl+Z", "Control+S", "Ctrl+S"]) {
  if (hotkeyProd.includes(combo)) {
    fail(`editor shortcut ${combo} must stay local: hotkey.rs must not register it globally`);
  }
}
if (!hotkeyProd.includes("Alt+S")) {
  fail("the only global shortcut remains Alt+S");
}

// ───────────────────────── 3.3 Copier / Terminé / Enregistrer ─────────────────

// Chaque libellé de l'éditeur est une clé du catalogue : sa valeur française est assertée ici
// (celle de la maquette), sa valeur anglaise aussi, et le tsx doit rendre CETTE clé. Un bouton
// se retrouve donc par la clé qu'il rend, `{t.common.save}`, plus par son texte.
const EDITOR_LABELS = {
  Copier: ["common", "copy", "Copy"],
  "Enregistrer sous…": ["editor", "saveAs", "Save as…"],
  Terminé: ["common", "done", "Done"],
  Enregistrer: ["common", "save", "Save"],
  Copié: ["common", "copied", "Copied"],
  Ajuster: ["editor", "fit", "Fit"],
  Glisser: ["editor", "drag", "Drag"],
};
const shown = (label) => {
  const entry = EDITOR_LABELS[label];
  if (!entry) fail(`check-editor: no catalogue key declared for "${label}"`);
  const [group, key, english] = entry;
  eq(FR[group][key], label, `catalogue fr.${group}.${key}`);
  eq(EN[group][key], english, `catalogue en.${group}.${key}`);
  return `{t.${group}.${key}}`;
};
for (const label of ["Copier", "Enregistrer sous…", "Terminé", "Enregistrer", "Copié"]) {
  if (!tsx.includes(shown(label))) {
    fail(`src/editor.tsx must show the label "${label}" (${shown(label)})`);
  }
}

const invokeName = (src, name) =>
  (src.match(new RegExp(`invoke(<[^>]*>)?\\(\\s*["']${name}["']`, "g")) ?? []).length;

eq(invokeName(tsx, "copy_annotated"), 1, "Copier / Ctrl+C share one invoke(\"copy_annotated\")");
eq(invokeName(tsx, "finish_editor"), 1, "Terminé invokes finish_editor exactly once");

// Les trois points d'entrée Enregistrer : assertion de VALEUR du câblage de
// chaque site, pas seulement le compte invoke("save_annotated") === 1
// (grief review 3.3 / sondes P-DIVERGE-FOOT, P-DIVERGE-CHROME, P-DIVERGE-S).
const jsxButtons = (src) => {
  const out = [];
  let from = 0;
  while (from < src.length) {
    const start = src.indexOf("<button", from);
    if (start < 0) break;
    let i = start + 7;
    let depth = 0;
    let quote = null;
    for (; i < src.length; i += 1) {
      const c = src[i];
      if (quote) {
        if (c === "\\" && i + 1 < src.length) {
          i += 1;
          continue;
        }
        if (c === quote) quote = null;
        continue;
      }
      if (c === '"' || c === "'") {
        quote = c;
        continue;
      }
      if (c === "{") depth += 1;
      else if (c === "}") depth -= 1;
      else if (c === ">" && depth === 0) break;
    }
    const close = src.indexOf("</button>", i);
    if (close < 0) break;
    const inner = src.slice(i + 1, close);
    out.push({
      openTag: src.slice(start, i + 1),
      text: inner.replace(/<[^>]+>/g, "").replace(/\s+/g, " ").trim(),
    });
    from = close + 9;
  }
  return out;
};
const attrExpr = (tag, name) => {
  const needle = `${name}={`;
  const at = tag.indexOf(needle);
  if (at < 0) return null;
  let depth = 1;
  const from = at + needle.length;
  for (let i = from; i < tag.length; i += 1) {
    if (tag[i] === "{") depth += 1;
    else if (tag[i] === "}") {
      depth -= 1;
      if (depth === 0) return tag.slice(from, i).trim();
    }
  }
  return null;
};
const braceBody = (src, openIdx) => {
  let depth = 0;
  for (let i = openIdx; i < src.length; i += 1) {
    if (src[i] === "{") depth += 1;
    else if (src[i] === "}") {
      depth -= 1;
      if (depth === 0) return src.slice(openIdx + 1, i);
    }
  }
  return null;
};
const regionAt = (cls) => {
  const at = tsx.search(new RegExp(`className=["']${cls}["']`));
  if (at < 0) fail(`src/editor.tsx must keep ${cls}`);
  return at;
};
const callIn = (src) =>
  [...(src ?? "").matchAll(
    /\b(?:[A-Za-z_]\w*Ref\.current\(\)|saveAnnotated\s*\(\)|invoke\s*(?:<[^>]*>)?\([^)]*\))/g,
  )].map((hit) => hit[0]);

if (!/\bconst saveAnnotated\b/.test(tsx) && !/\bfunction saveAnnotated\b/.test(tsx)) {
  fail(
    "src/editor.tsx must keep a saveAnnotated helper for Enregistrer sous… and Ctrl+S (the dialog)",
  );
}
if (!/\bconst saveSilent\b/.test(tsx) && !/\bfunction saveSilent\b/.test(tsx)) {
  fail("src/editor.tsx must have a saveSilent helper for Enregistrer (foot)");
}

const chromeSave = jsxButtons(tsx.slice(regionAt("ns-editor-chrome"), regionAt("ns-editor-body"))).find(
  (button) => button.text === shown("Enregistrer sous…"),
);
if (!chromeSave) fail("Enregistrer sous… (chrome) must call saveAnnotated");
eq(
  attrExpr(chromeSave.openTag, "onClick"),
  "() => void saveAnnotated()",
  "Enregistrer sous… (chrome) must call saveAnnotated (the dialog, not silent)",
);

const footSave = jsxButtons(tsx.slice(regionAt("ns-editor-foot"))).find(
  (button) => button.text === shown("Enregistrer"),
);
if (!footSave) fail("Enregistrer (foot) must call saveSilent");
eq(
  attrExpr(footSave.openTag, "onClick"),
  "() => void saveSilent()",
  "Enregistrer (foot) must call saveSilent",
);

const sIf = keyBody.match(/if\s*\(\s*key\s*===\s*["']s["']\s*\)\s*\{/);
if (!sIf) fail("src/editor.tsx must handle Ctrl+S locally (same save dialog)");
const sOpen = keyBody.indexOf(sIf[0]) + sIf[0].lastIndexOf("{");
const sCalls = callIn(braceBody(keyBody, sOpen));
if (
  sCalls.length !== 1 ||
  (sCalls[0] !== "saveRef.current()" && sCalls[0] !== "saveAnnotated()")
) {
  fail(
    `Ctrl+S must call saveAnnotated\n  got  ${JSON.stringify(sCalls)}\n  want ["saveRef.current()"] or ["saveAnnotated()"]`,
  );
}
if (sCalls[0] === "saveRef.current()") {
  const wireAt = tsx.indexOf("saveRef.current =");
  const wireOpen = wireAt >= 0 ? tsx.indexOf("{", wireAt) : -1;
  const wireBody = wireOpen >= 0 ? braceBody(tsx, wireOpen) : null;
  eq(callIn(wireBody), ["saveAnnotated()"], "Ctrl+S saveRef must call saveAnnotated");
}

eq(
  invokeName(tsx, "save_annotated"),
  1,
  "Enregistrer sous… and Ctrl+S share one invoke(\"save_annotated\") (the dialog)",
);
eq(
  invokeName(tsx, "save_annotated_silent"),
  1,
  "Enregistrer (foot) invokes save_annotated_silent exactly once",
);

const silentHelper = tsx.match(
  /(?:const|let|function)\s+saveSilent[\s\S]{0,400}?invoke(?:<[^>]*>)?\(\s*["']([^"']+)["']/,
);
if (!silentHelper || silentHelper[1] !== "save_annotated_silent") {
  fail(
    `saveSilent must invoke("save_annotated_silent")\n  got  ${JSON.stringify(silentHelper && silentHelper[1])}\n  want "save_annotated_silent"`,
  );
}

if (invokeName(tsx, "save_committed") !== 0) {
  fail("the editor must not call save_committed (that is the widget, original capture)");
}
if (invokeName(tsx, "recopy") !== 0) {
  fail("the editor must not call recopy (that recopies the original capture)");
}
if (/\bwrite_temp\b/.test(tsx)) {
  fail("src/editor.tsx must not write_temp: silent-save goes through save_annotated_silent");
}

if (!/\brasterizeAnnotated\b/.test(tsx)) {
  fail("src/editor.tsx must rasterize the marks once (rasterizeAnnotated) for Copier / Terminé / Enregistrer");
}

const sessionProd = read("src-tauri/src/session.rs").split("#[cfg(test)]")[0];
const sessionFn = (name) => {
  const needle = `fn ${name}`;
  let from = 0;
  while (from < sessionProd.length) {
    const start = sessionProd.indexOf(needle, from);
    if (start < 0) fail(`session.rs must declare fn ${name}`);
    const after = sessionProd[start + needle.length];
    if (after && /[A-Za-z0-9_]/.test(after)) {
      from = start + needle.length;
      continue;
    }
    const open = sessionProd.indexOf("{", start);
    let depth = 0;
    for (let i = open; i < sessionProd.length; i += 1) {
      if (sessionProd[i] === "{") depth += 1;
      else if (sessionProd[i] === "}") {
        depth -= 1;
        if (depth === 0) return sessionProd.slice(start, i + 1);
      }
    }
    fail(`session.rs: fn ${name} is unclosed`);
  }
  fail(`session.rs must declare fn ${name}`);
};

const saveFn = sessionFn("invoke_save_annotated");
if (/\bwrite_temp\b/.test(saveFn)) {
  fail("invoke_save_annotated must not call write_temp");
}
if (!/set_directory/.test(saveFn)) {
  fail("invoke_save_annotated must set_directory to the user folder");
}
if (!/save_file/.test(saveFn)) {
  fail("invoke_save_annotated must open the Windows save dialog (Enregistrer sous… / Ctrl+S)");
}

const silentFn = sessionFn("invoke_save_annotated_silent");
if (/save_file/.test(silentFn)) {
  fail("invoke_save_annotated_silent must not open the Windows dialog");
}
if (/\bwrite_temp\b/.test(silentFn)) {
  fail("invoke_save_annotated_silent must not call write_temp");
}
if (!/\bsave::save_silent\b/.test(silentFn)) {
  fail("invoke_save_annotated_silent must write through save::save_silent");
}
for (const banned of ["save_annotated_png", "fs::write", "fs::copy"]) {
  if (silentFn.includes(banned)) {
    fail(`invoke_save_annotated_silent must write only through save::save_silent (${banned})`);
  }
}
// Transitif : save_silent nomme le fichier par le motif, sous prefs.save_dir.
const saveProd = read("src-tauri/src/save.rs").split("#[cfg(test)]")[0];
const saveSilentAt = saveProd.search(/fn save_silent\b/);
if (saveSilentAt < 0) fail("save.rs must declare fn save_silent");
const saveSilentFn = saveProd.slice(saveSilentAt, saveProd.indexOf("\n}\n", saveSilentAt) + 2);
for (const needed of ["silent_save_path", "prefs.save_dir", "prefs.filename_pattern", "write_new"]) {
  if (!saveSilentFn.includes(needed)) {
    fail(`save_silent must name the file from prefs.save_dir / pattern (${needed})`);
  }
}

const finishFn = sessionFn("invoke_finish_editor");
if (!/\bcopy_annotated_png\b/.test(finishFn)) {
  fail("Terminé must write the annotated PNG through copy_annotated_png (0 re-encode)");
}
if (/\bwrite_temp\b/.test(finishFn)) {
  fail("invoke_finish_editor must not write_temp (that re-encodes)");
}
if (!/\bclose_editor\b/.test(finishFn)) {
  fail("Terminé must close the editor after the clipboard write");
}
if (/widget::open/.test(finishFn)) {
  fail("Terminé must not reopen the widget");
}

const copyFn = sessionFn("invoke_copy_annotated");
if (/write_file/.test(copyFn)) {
  fail("invoke_copy_annotated must not call write_file (0 CF_HDROP)");
}
if (!/\bcopy_annotated_png\b/.test(copyFn)) {
  fail("invoke_copy_annotated must write through copy_annotated_png (payload bytes, 0 re-encode)");
}
if (/\bwrite_temp\b/.test(copyFn)) {
  fail("invoke_copy_annotated must not write_temp (that re-encodes)");
}

const copiedRule = rules.find(
  (rule) => /(^|,\s*)\.copied-check\b/.test(rule.selector) || rule.selector === ".copied-check",
);
if (!copiedRule) fail("src/editor.css must style .copied-check (Copié ✓ in plasma)");
if (!/--ns-plasma|#ff8a3d/i.test(copiedRule.body)) {
  fail("Copié ✓ must use plasma (--ns-plasma), never a green off-token");
}
for (const green of ["#22c55e", "#16a34a", "#4ade80", "#00ff00", "lime", "green"]) {
  if (css.toLowerCase().includes(green.toLowerCase()) || tsx.toLowerCase().includes(green.toLowerCase())) {
    fail(`Copié ✓ must not use off-token green ${green}`);
  }
}

if (!/className=["'][^"']*b-pri/.test(tsx) || !tsx.includes(shown("Terminé"))) {
  fail("Terminé must be the primary chrome button (b-pri)");
}
if (!/className=["'][^"']*b-sec/.test(tsx) || !tsx.includes(shown("Enregistrer sous…"))) {
  fail("Enregistrer sous… must be the secondary chrome button (b-sec)");
}

// ───────────────────────── 3.4 zoom (vue) + Glisser ────────────────────────────────
//
// 100 % = 1:1 px. Max 200 %. Ajuster tient dans l'aire (deux tailles de fenêtre
// déclarées). Export ignore le facteur de vue. @Nx = échelle d'origine, inchangé.
// Glisser : mousedown → fichier annoté, plasma pendant le geste, vignette système.

for (const label of ["Ajuster", "Glisser"]) {
  if (!tsx.includes(shown(label))) {
    fail(`src/editor.tsx must show the label "${label}" (${shown(label)})`);
  }
}

const zoomPath = join(root, "src/zoom.ts");
if (!existsSync(zoomPath)) fail("src/zoom.ts missing");
const zoomSrc = read("src/zoom.ts");

const loadZoom = (src) => {
  const stripped = src
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .replace(/\/\/[^\n]*/g, "")
    .replace(/import\s+type\s+[^;]*;/g, "")
    .replace(/export\s+type\s+\w+\s*=\s*[^;]*;/g, "")
    .replace(/:\s*\{\s*width:\s*number;\s*height:\s*number\s*\}/g, "")
    .replace(/:\s*Strings\b/g, "")
    .replace(/:\s*(number|string|boolean)\b(\[\])?/g, "")
    .replace(/\bexport\s+/g, "");
  const leftover = stripped.match(/:\s*([A-Z]\w*)\s*(?=[,);={]|$)/m);
  if (leftover) {
    fail(
      `src/zoom.ts carries a type annotation this gate does not strip: "${leftover[1]}". Add it to the stripper in scripts/check-editor.mjs.`,
    );
  }
  try {
    return new Function(
      `${stripped}\nreturn { ZOOM_MIN, ZOOM_MAX, ZOOM_STEP, ZOOM_DEFAULT, clampZoom, zoomIn, zoomOut, zoomLabel, viewSize, exportSize, fitZoom, openingZoom: typeof openingZoom === "undefined" ? undefined : openingZoom };`,
    )();
  } catch (err) {
    return fail(`src/zoom.ts did not evaluate: ${err}`);
  }
};

const Z = loadZoom(zoomSrc);
for (const name of [
  "ZOOM_MIN",
  "ZOOM_MAX",
  "ZOOM_STEP",
  "ZOOM_DEFAULT",
  "clampZoom",
  "zoomIn",
  "zoomOut",
  "zoomLabel",
  "viewSize",
  "exportSize",
  "fitZoom",
  "openingZoom",
]) {
  if (Z[name] === undefined) fail(`src/zoom.ts must export ${name}`);
}

eq(Z.ZOOM_DEFAULT, 100, "100 % is the identity zoom");
eq(Z.ZOOM_MAX, 200, "view zoom caps at 200 %");
eq(Z.ZOOM_MIN, 25, "view zoom floor is 25 %");
eq(Z.ZOOM_STEP, 25, "− / + step 25 %");

eq(Z.zoomIn(100), 125, "zoomIn from 100 %");
eq(Z.zoomIn(175), 200, "zoomIn approaches the cap");
eq(Z.zoomIn(200), 200, "zoomIn at 200 % is identity — the cap holds");
eq(Z.zoomOut(100), 75, "zoomOut from 100 %");
eq(Z.zoomOut(25), 25, "zoomOut at 25 % is identity — the floor holds");
eq(Z.clampZoom(400), 200, "clampZoom rejects a 400 % view");
eq(Z.clampZoom(0), 25, "clampZoom rejects a 0 % view");
eq(Z.zoomLabel(100, FR), "100 %", "the percent label matches App §03 (space before %)");
eq(Z.zoomLabel(200, FR), "200 %", "the percent label at the cap");
eq(Z.zoomLabel(100, EN), "100%", "the English percent label has no space before %");
eq(Z.zoomLabel(400, EN), "200%", "the percent label clamps in English too");
if (!/\{zoomLabel\(zoom, t\)\}/.test(tsx)) {
  fail("src/editor.tsx must render {zoomLabel(zoom, t)} — the view zoom in the current language");
}

// 100 % = 1:1 px. Assertion de VALEUR sur la taille CSS, pas un motif « scale(1) ».
eq(
  Z.viewSize(1920, 1080, 100),
  { width: 1920, height: 1080 },
  "100 % view is 1:1 px of the capture",
);
eq(
  Z.viewSize(1920, 1080, 200),
  { width: 3840, height: 2160 },
  "200 % view doubles the CSS size, not the export",
);

// Export ignore le facteur de vue. Balayage déclaré : percent ∈ {25, 100, 200}.
for (const percent of [25, 100, 200]) {
  eq(
    Z.exportSize(1920, 1080, percent),
    { width: 1920, height: 1080 },
    `exportSize ignores view zoom ${percent} % — Copier / Enregistrer / Glisser stay at origin px`,
  );
}

// Ajuster : deux tailles de fenêtre déclarées (docstring + ce balayage).
//   1. aire 800×500, image 1600×900 → 50 % (le côté largeur borne)
//   2. aire 1000×800, image 400×300 → 200 % (le brut 250 % est plafonné)
eq(
  Z.fitZoom(1600, 900, 800, 500),
  50,
  "Ajuster: area 800×500, image 1600×900 → 50 %",
);
eq(
  Z.fitZoom(400, 300, 1000, 800),
  200,
  "Ajuster: area 1000×800, image 400×300 → 200 % (capped)",
);

const fitDoc = zoomSrc.match(/\/\*\*[\s\S]*?\bfunction fitZoom/);
if (!fitDoc) fail("fitZoom must have a docstring declaring the two swept window sizes");
if (!/800/.test(fitDoc[0]) || !/1600/.test(fitDoc[0]) || !/1000/.test(fitDoc[0]) || !/400/.test(fitDoc[0])) {
  fail("fitZoom docstring must declare the two window sizes the tests sweep (800×500 / 1600×900 and 1000×800 / 400×300)");
}
// Ouverture à taille fixe : l'image s'affiche à 100 % si elle tient, sinon au plus grand zoom
// qui tient (jamais au-dessus de 100 % à l'ouverture). Balayage déclaré (docstring + ici), aire
// 1100×700, valeurs écrites à la main :
//   400×300 → 100 (fitZoom dirait 200) · 1100×700 → 100 · 1920×1080 → 57 · 3840×2160 → 28
for (const [w, h, expected] of [
  [400, 300, 100],
  [1100, 700, 100],
  [1920, 1080, 57],
  [3840, 2160, 28],
]) {
  eq(
    Z.openingZoom(w, h, 1100, 700),
    expected,
    `opening zoom: image ${w}×${h} in a 1100×700 area → ${expected} %`,
  );
}
const openingDoc = zoomSrc.match(/\/\*\*[\s\S]*?\bfunction openingZoom/);
if (!openingDoc) fail("openingZoom must have a docstring declaring its swept sizes");
for (const size of ["400×300", "1100×700", "1920×1080", "3840×2160"]) {
  if (!openingDoc[0].includes(size)) {
    fail(`openingZoom docstring must declare the swept size ${size}`);
  }
}
// Câblage : l'éditeur applique ce zoom une fois, au chargement de la capture — pas seulement
// sur « Ajuster ».
if (!/\bopeningZoom\s*\(/.test(tsx)) {
  fail("src/editor.tsx must apply openingZoom when the capture loads (fixed-size editor window)");
}

const exportDoc = zoomSrc.match(/\/\*\*[\s\S]*?\bfunction exportSize/);
if (!exportDoc) fail("exportSize must have a docstring declaring the swept percents");
if (!/25/.test(exportDoc[0]) || !/100/.test(exportDoc[0]) || !/200/.test(exportDoc[0])) {
  fail("exportSize docstring must declare the swept percents 25, 100, 200");
}

if (!/from\s+["']\.\/zoom["']/.test(tsx)) {
  fail('src/editor.tsx must import its view zoom from "./zoom"');
}
for (const symbol of ["zoomIn", "zoomOut", "fitZoom", "viewSize", "ZOOM_DEFAULT"]) {
  if (!new RegExp(`\\b${symbol}\\b`).test(tsx)) {
    fail(`src/editor.tsx must use ${symbol} from src/zoom.ts`);
  }
}

if (!/\bscaleLabel\b/.test(tsx)) {
  fail("src/editor.tsx must render @Nx via scaleLabel (origin screen scale), not an inline template");
}
if (/scaleLabel\(\s*zoom/.test(tsx)) {
  fail("@Nx is the origin screen scale, not the view zoom");
}
if (tsx.includes('"@2x"') || tsx.includes("'@2x'") || tsx.includes("`@2x`")) {
  fail("@Nx must come from scaleLabel(snapshot.scale), not a hardcoded @2x");
}
const snapType = tsx.match(/type Snapshot\s*=\s*\{[\s\S]*?\}/);
if (!snapType) fail("src/editor.tsx must type the editor_snapshot payload");
if (!/\bscale\b/.test(snapType[0])) {
  fail("editor_snapshot payload must carry scale (the origin @Nx), not only path and size");
}

const rasterSig = tsx.match(/function rasterizeAnnotated\(([^)]*)\)/);
if (!rasterSig) fail("src/editor.tsx must rasterize the marks once (rasterizeAnnotated)");
if (/zoom|percent/i.test(rasterSig[1])) {
  fail("rasterizeAnnotated must not take a view zoom — export is natural px");
}
if (!/canvas\.width\s*=\s*img\.naturalWidth/.test(tsx)) {
  fail("rasterizeAnnotated must paint at img.naturalWidth (origin px), never the CSS view");
}

if (shotBlock && /max-width:\s*100%/.test(shotBlock[0])) {
  fail("100 % = 1:1 px: .ns-editor-shot must not max-width 100 % (that is a silent Ajuster)");
}

const footAt = regionAt("ns-editor-foot");
const footSrc = tsx.slice(footAt);
const footButtons = jsxButtons(footSrc);
const minus = footButtons.find((button) => button.text === "−");
const plus = footButtons.find((button) => button.text === "+");
if (!minus) fail("the foot zoom segment must have a − button");
if (!plus) fail("the foot zoom segment must have a + button");
if (!/zoomOut/.test(attrExpr(minus.openTag, "onClick") ?? "")) {
  fail("− must call zoomOut");
}
if (!/zoomIn/.test(attrExpr(plus.openTag, "onClick") ?? "")) {
  fail("+ must call zoomIn");
}

const fitBtn = footButtons.find((button) => button.text === shown("Ajuster"));
if (!fitBtn) fail("the foot must keep Ajuster");
if (!/fitZoom/.test(attrExpr(fitBtn.openTag, "onClick") ?? "") && !/onFit|ajust/.test(attrExpr(fitBtn.openTag, "onClick") ?? "")) {
  fail("Ajuster must call fitZoom");
}

const dragBtn = footButtons.find((button) => button.text === shown("Glisser"));
if (!dragBtn) fail("the foot must keep Glisser");
if (!/dragme/.test(dragBtn.openTag)) {
  fail('Glisser must carry className "dragme" (App §03)');
}
if (!/centered/.test(dragBtn.openTag)) {
  fail("Glisser must be centered on the window (class centered)");
}
const dragDown = attrExpr(dragBtn.openTag, "onMouseDown");
if (!dragDown) fail("Glisser must start the drag on mousedown (not click)");
if (attrExpr(dragBtn.openTag, "onClick")) {
  fail("Glisser must not keep onClick (mousedown/click conflict)");
}

eq(invokeName(tsx, "drag_annotated"), 1, "Glisser invokes drag_annotated exactly once");
if (invokeName(tsx, "drag_committed") !== 0) {
  fail("the editor must not call drag_committed (that drags the original capture)");
}
if (invokeName(tsx, "start_drag_out") !== 0) {
  fail("the editor must not call start_drag_out (that is the Banc probe PNG)");
}

const dragHelper =
  tsx.match(/const onDrag\w*\s*=\s*async[^{]*\{[\s\S]*?\n {2}\};/) ||
  tsx.match(/const onDrag\w*\s*=\s*[^{]*\{[\s\S]*?\n {2}\};/);
const dragBody = dragHelper ? dragHelper[0] : tsx;
if (!/drag_annotated/.test(dragBody) || !/pngPayload|rasterizeAnnotated/.test(dragBody)) {
  fail("Glisser must drag the rasterized annotated PNG (pngPayload / rasterizeAnnotated), not the original path");
}

for (const banned of ["setDragImage", "drag-ghost", "dragPreview", "drag-preview"]) {
  if (tsx.includes(banned) || css.includes(banned)) {
    fail(`the drag thumbnail is the system's: ${banned} is custom chrome following the cursor`);
  }
}

const dragmeOn = rules.filter(
  (rule) => /(^|,\s*)\.dragme\.on\b/.test(rule.selector) || rule.selector === ".dragme.on",
);
if (dragmeOn.length === 0) fail("src/editor.css must style .dragme.on (plasma during the gesture)");
if (!dragmeOn.some((rule) => /--ns-plasma-soft/.test(rule.body))) {
  fail(".dragme.on must use --ns-plasma-soft during the gesture");
}
if (!dragmeOn.some((rule) => /--ns-plasma-line/.test(rule.body))) {
  fail(".dragme.on must use --ns-plasma-line during the gesture");
}

const dragmeRest = rules.find((rule) => /(^|,\s*)\.dragme(\s|,|$)/.test(rule.selector) && !/\.dragme\./.test(rule.selector));
if (!dragmeRest) fail("src/editor.css must style .dragme at rest");
if (!/--ns-surface/.test(dragmeRest.body)) {
  fail(".dragme at rest uses --ns-surface (App §03)");
}

const sessionDrag = sessionFn("invoke_drag_annotated");
if (!/start_drag_file/.test(sessionDrag)) {
  fail("invoke_drag_annotated must start the drag through start_drag_file (same plugin as the widget)");
}
if (!/drag_annotated/.test(sessionDrag) && !/write_temp/.test(sessionDrag)) {
  fail("invoke_drag_annotated must write the annotated frame, not reuse the committed path");
}
if (/drag_committed/.test(sessionDrag)) {
  fail("invoke_drag_annotated must not call drag_committed (original capture)");
}
if (/write_image_and_path/.test(sessionDrag) || /write_file/.test(sessionDrag)) {
  fail("Glisser is a file drag, not a clipboard write (0 CF_HDROP)");
}

console.log(
  "ok editor (3.1 chrome + 3.2 four tools, six swatches, three strokes, mosaic + 3.3 undo / copy / save / done + 3.4 zoom / Glisser)",
);

// Images lues par un canvas : une image du protocole asset (convertFileSrc, autre origine que la
// page) chargée sans CORS contamine tout canvas qui la dessine — toBlob / getImageData lèvent, et
// Copier, Enregistrer, Terminé, Glisser et le flou ne font rien (banc release du 2026-11-11, D1).
// Oracle : .claude/specs/fix_editor_tainted_canvas.md, point 5 (bornes déclarées là).
{
  const { readdirSync, statSync } = await import("node:fs");
  const walk = (dir) =>
    readdirSync(dir).flatMap((name) => {
      const path = join(dir, name);
      return statSync(path).isDirectory() ? walk(path) : [path];
    });
  const srcDir = join(root, "src");
  const files = walk(srcDir).filter((path) => /\.(ts|tsx)$/.test(path));
  const SINK = /\b(drawImage|getImageData|toBlob|toDataURL|createImageBitmap|createPattern|texImage2D)\s*\(/;
  const IDENT = /[A-Za-z_$][\w$]*/g;
  // Fin de la balise ouvrante d'un élément JSX : le premier `>` hors accolades et hors chaîne.
  const openTag = (code, start) => {
    let depth = 0;
    let quote = null;
    for (let i = start; i < code.length; i += 1) {
      const c = code[i];
      if (quote) {
        if (c === quote && code[i - 1] !== "\\") quote = null;
        continue;
      }
      if (c === '"' || c === "'" || c === "`") quote = c;
      else if (c === "{") depth += 1;
      else if (c === "}") depth -= 1;
      else if (c === ">" && depth === 0) return code.slice(start, i + 1);
    }
    return fail(`unclosed <img in ${code.slice(start, start + 60)}`);
  };
  // Valeur d'un attribut JSX : `name="…"`, `name='…'` ou `name={…}` (accolades équilibrées).
  const attr = (tag, name) => {
    const at = tag.search(new RegExp(`\\s${name}=`));
    if (at < 0) return null;
    const from = tag.indexOf("=", at) + 1;
    const first = tag[from];
    if (first === '"' || first === "'") return tag.slice(from + 1, tag.indexOf(first, from + 1));
    if (first !== "{") return fail(`unparsed ${name}= in ${tag}`);
    let depth = 0;
    for (let i = from; i < tag.length; i += 1) {
      if (tag[i] === "{") depth += 1;
      else if (tag[i] === "}") {
        depth -= 1;
        if (depth === 0) return tag.slice(from + 1, i).trim();
      }
    }
    return fail(`unclosed ${name}={ in ${tag}`);
  };
  const sites = [];
  const bytesFed = [];
  for (const path of files) {
    const name = path.slice(srcDir.length + 1).replace(/\\/g, "/");
    const code = readFileSync(path, "utf8")
      .replace(/\r\n/g, "\n")
      .replace(/\/\*[\s\S]*?\*\//g, "")
      .replace(/^\s*\/\/.*$/gm, "");
    // Noms qui portent une URL d'asset : variable liée à convertFileSrc(…), état dont le setter
    // reçoit convertFileSrc(…).
    const assetNames = new Set();
    for (const m of code.matchAll(/\b(?:const|let|var)\s+([A-Za-z_$][\w$]*)\b[^;=]*=[^;]*\bconvertFileSrc\s*\(/g)) {
      assetNames.add(m[1]);
    }
    for (const m of code.matchAll(/\b(set[A-Z][\w$]*)\s*\(\s*convertFileSrc\s*\(/g)) {
      const pair = code.match(new RegExp(`\\[\\s*([A-Za-z_$][\\w$]*)\\s*,\\s*${m[1]}\\s*\\]`));
      if (!pair) fail(`src/${name}: ${m[1]}(convertFileSrc(…)) — cannot find the state it sets`);
      assetNames.add(pair[1]);
    }
    const sink = SINK.test(code);
    for (const m of code.matchAll(/<img\b/g)) {
      const tag = openTag(code, m.index);
      const source = attr(tag, "src") ?? "";
      const asset =
        /\bconvertFileSrc\s*\(/.test(source) || (source.match(IDENT) ?? []).some((id) => assetNames.has(id));
      const handle = /\sref=/.test(tag) || /\son[A-Z]\w*=/.test(tag);
      sites.push({
        name,
        cls: attr(tag, "className") ?? "?",
        asset,
        canvas: handle || sink,
        cors: attr(tag, "crossOrigin"),
      });
    }
    // Canvas alimenté par OCTETS (putImageData) : il ne lit aucune image, donc rien ne le
    // contamine — à condition qu'aucune URL d'asset ne vive dans le même fichier (l'overlay
    // peint le gel brut ainsi).
    if (/\bputImageData\s*\(/.test(code)) {
      bytesFed.push({
        name,
        canvas: (code.match(/<canvas\b[^>]*className="([^"]+)"/) ?? [])[1] ?? "?",
        asset: /\bconvertFileSrc\s*\(/.test(code),
      });
    }
    const made = (code.match(/\bnew Image\s*\(|\bcreateElement\(\s*["']img["']\s*\)/g) ?? []).length;
    const corsSet = (code.match(/\.crossOrigin\s*=\s*["']anonymous["']/g) ?? []).length;
    if (made > corsSet) {
      fail(
        `src/${name}: ${made} programmatic image(s), ${corsSet} .crossOrigin = "anonymous" — an image built to be drawn must load in CORS mode`,
      );
    }
  }
  const anchor = sites.find((s) => s.name === "editor.tsx" && s.cls === "ns-editor-shot");
  if (!anchor || !anchor.asset || !anchor.canvas) {
    fail(
      `the editor capture <img className="ns-editor-shot"> must be seen as a convertFileSrc image that reaches a canvas — the guard no longer recognises it: ${JSON.stringify(anchor)}`,
    );
  }
  for (const site of sites.filter((s) => s.asset && s.canvas)) {
    if (site.cors !== "anonymous") {
      fail(
        `src/${site.name}: <img className="${site.cls}"> loads a convertFileSrc URL and can reach a canvas, so it must carry crossOrigin="anonymous" (got ${JSON.stringify(site.cors)}) — without it the canvas is tainted and toBlob / getImageData throw`,
      );
    }
  }
  const overlayCanvas = bytesFed.find((f) => f.name === "overlay.tsx" && f.canvas === "ns-overlay-frame");
  if (!overlayCanvas) {
    fail(
      `the overlay frame <canvas className="ns-overlay-frame"> must be fed by bytes (putImageData) — the guard no longer recognises it: ${JSON.stringify(bytesFed)}`,
    );
  }
  for (const fed of bytesFed.filter((f) => f.asset)) {
    fail(
      `src/${fed.name}: a canvas fed by bytes must not live beside an asset URL (convertFileSrc) — the frozen frame is never a file`,
    );
  }
  console.log(
    `ok editor images (${bytesFed.map((f) => `${f.name}:${f.canvas} bytes`).join(" · ")} · ${sites.map((s) => `${s.name}:${s.cls}${s.asset ? " asset" : ""}${s.canvas ? " canvas" : ""}${s.cors ? ` cors=${s.cors}` : ""}`).join(" · ")})`,
  );
}
