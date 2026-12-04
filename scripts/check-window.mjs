// Lot 2.3 — mode fenêtre : bascule Espace, survol au pixel, HUD sans titre, 0 plasma.
// Oracle : .claude/specs/phase-2-modes-multi-ecrans.md § 2.3
//
// Ce que cette garde épingle, et ce qu'elle laisse dehors :
//   — le MODÈLE du mode fenêtre (hit-test, HUD, bascule) est asserté par VALEUR, sur des cas
//     énumérés ; l'espace des rectangles et des points est infini, les bornes exercées sont
//     écrites en clair à chaque balayage ;
//   — le RENDU React n'est pas exécuté ici (pas de DOM) : les assertions de câblage disent
//     quels symboles et quels sujets le front emploie, elles ne prouvent pas ce que le
//     navigateur peint. C'est le banc CDP qui l'oppose, et il n'est pas rejouable en CI ;
//   — la garde « 0 titre » côté front est une liste de motifs. C'est une LISTE NOIRE, et elle
//     rate donc un nom auquel personne n'a pensé. Elle est doublée d'une garde structurelle
//     (arité de `windowHud`, forme du type de charge utile) qui, elle, ne dépend d'aucun nom.
import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const fail = (msg) => {
  console.error(msg);
  process.exit(1);
};
const read = (rel) => {
  const path = join(root, rel);
  if (!existsSync(path)) fail(`${rel} missing`);
  return readFileSync(path, "utf8").replace(/\r\n/g, "\n");
};
const eq = (got, want, label) => {
  if (JSON.stringify(got) !== JSON.stringify(want)) {
    fail(`${label}\n  got  ${JSON.stringify(got)}\n  want ${JSON.stringify(want)}`);
  }
};

// Même dépouillement de types que check-modes.mjs : le module est évalué, pas lu.
const evaluate = (rel, exports) => {
  const src = read(rel);
  const stripped = src
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .replace(/\/\/[^\n]*/g, "")
    .replace(/import\s+type\s+[^;]*;/g, "")
    .replace(/export\s+type\s+\w+\s*=\s*[^;]*;/g, "")
    .replace(/:\s*readonly\s+\w+\[\]/g, "")
    .replace(/:\s*Record<[^>]*>/g, "")
    .replace(/:\s*(Mode|Segment|Shortcut|KeyAction|SessionStart|PointerKind|WindowRect|VirtualPoint|Strings)\b(\[\])?/g, "")
    .replace(/:\s*(string|boolean|number)\b(\s*\|\s*null)?(\[\])?/g, "")
    .replace(/\bexport\s+/g, "");
  const leftover = stripped.match(/:\s*([A-Z]\w*)\s*(?=[,);={]|$)/m);
  if (leftover) {
    fail(
      `${rel} carries a type annotation this gate does not strip: "${leftover[1]}". Add it to the stripper in scripts/check-window.mjs.`,
    );
  }
  try {
    return new Function(`${stripped}\nreturn { ${exports.join(", ")} };`)();
  } catch (err) {
    return fail(`${rel} did not evaluate: ${err}`);
  }
};

// ───────────────────────── 1. Le hit-test du survol, par valeur ─────────────────────────

const W = evaluate("src/windowmode.ts", ["topmostAt", "windowHud"]);
for (const name of ["topmostAt", "windowHud"]) {
  if (W[name] === undefined) fail(`src/windowmode.ts must export ${name}`);
}

const rect = (x, y, width, height) => ({ x, y, width, height });
const at = (x, y) => ({ x, y });

// La liste que Rust sert est ordonnée de l'avant vers l'arrière : le front prend la PREMIÈRE
// qui contient le point. Aucune politique de z ne se rejoue ici — c'est ce qui garde une seule
// source à la décision « quelle fenêtre ».
eq(W.topmostAt(at(200, 200), [rect(100, 100, 400, 300), rect(0, 0, 800, 600)]), 0,
  "the first rect of the front-to-back list that carries the point wins");
eq(W.topmostAt(at(50, 50), [rect(100, 100, 400, 300), rect(0, 0, 800, 600)]), 1,
  "outside the front window, the next one carries the point");
eq(W.topmostAt(at(900, 900), [rect(0, 0, 800, 600)]), null,
  "a point outside every rect lights nothing: the desktop is a no-op");
eq(W.topmostAt(at(0, 0), []), null, "an empty list lights nothing");

// bbox vide : les trois formes énumérées, jamais hit-testables, et elles ne masquent pas
// la fenêtre derrière.
for (const empty of [rect(10, 10, 0, 0), rect(10, 10, 0, 5), rect(10, 10, 5, 0)]) {
  eq(W.topmostAt(at(10, 10), [empty]), null, `an empty rect is never a target: ${JSON.stringify(empty)}`);
  eq(W.topmostAt(at(10, 10), [empty, rect(0, 0, 100, 100)]), 1,
    "an empty rect in front must not swallow the point");
}

// Bornes semi-ouvertes, mêmes que la fonction pure Rust : haut-gauche dedans, bas-droit dehors.
const one = [rect(100, 100, 200, 100)];
for (const point of [at(100, 100), at(299, 199), at(100, 199), at(299, 100)]) {
  eq(W.topmostAt(point, one), 0, `the top-left edge and the last pixel belong: ${JSON.stringify(point)}`);
}
for (const point of [at(99, 100), at(100, 99), at(300, 150), at(150, 200)]) {
  eq(W.topmostAt(point, one), null, `the right and bottom edges are past: ${JSON.stringify(point)}`);
}

// Coordonnées négatives : un moniteur à gauche du primaire a une origine virtuelle négative.
eq(W.topmostAt(at(-1800, 40), [rect(-1920, 0, 1920, 1080)]), 0,
  "a monitor left of the primary has a negative virtual origin, and the hit-test must hold there");

// ───────────────────────── 2. Le HUD : des cotes, jamais un titre ─────────────────────────

// Le libellé vient du catalogue (`src/i18n.ts`, sans import, transpilé seul) ; les attendus
// restent écrits à la main dans les deux langues.
const ts = (await import("typescript")).default;
const catalogJs = ts.transpileModule(read("src/i18n.ts"), {
  compilerOptions: { module: ts.ModuleKind.ESNext, target: ts.ScriptTarget.ES2020 },
}).outputText;
const { CATALOG } = await import(
  `data:text/javascript;base64,${Buffer.from(catalogJs).toString("base64")}`
);
const FR = CATALOG.fr;
const EN = CATALOG.en;

eq(W.windowHud(968, 604, FR), "968 × 604 FENÊTRE", "the window HUD is the size and the French label");
eq(W.windowHud(1, 1, FR), "1 × 1 FENÊTRE", "no threshold on the size");
eq(W.windowHud(5120, 1440, FR), "5120 × 1440 FENÊTRE", "a wide window reads the same way");
eq(W.windowHud(968, 604, EN), "968 × 604 WINDOW", "the window HUD in English");
// Deux NOMBRES en entrée, puis le catalogue de la langue, un libellé en sortie : il n'existe
// aucun paramètre par lequel un titre de fenêtre pourrait entrer. C'est la part structurelle de
// « 0 titre dans le HUD ». Le troisième paramètre est déclaré `t: Strings` dans la signature,
// asserté par texte ci-dessous : c'est le catalogue, rien d'autre.
if (W.windowHud.length !== 3) {
  fail(
    `windowHud must take width, height and the catalogue only — a fourth parameter is how a window title would reach the HUD (arity ${W.windowHud.length})`,
  );
}
if (!/export function windowHud\(width: number, height: number, t: Strings\): string \{/.test(read("src/windowmode.ts"))) {
  fail("src/windowmode.ts: windowHud(width: number, height: number, t: Strings) — the catalogue is its only non-number input");
}
for (const [w, h] of [[10, 10], [968, 604], [3840, 2160]]) {
  for (const [T, shape] of [[FR, /^\d+ × \d+ FENÊTRE$/], [EN, /^\d+ × \d+ WINDOW$/]]) {
    const label = W.windowHud(w, h, T);
    if (!shape.test(label)) {
      fail(`windowHud(${w}, ${h}) must render sizes and the window label only: ${JSON.stringify(label)}`);
    }
  }
}

// ───────────────────────── 3. Espace bascule, et le segment Fenêtre sélectionne ─────────────

const M = evaluate("src/modes.ts", ["MODES", "keyAction", "selectMode", "toggleWindowMode", "canTrace"]);
for (const name of ["toggleWindowMode"]) {
  if (M[name] === undefined) fail(`src/modes.ts must export ${name}`);
}
eq(M.keyAction(" "), "window", "Espace is the window-mode toggle (lot 2.3 wires it)");
eq(M.keyAction("Escape"), "cancel", "Escape still cancels");
eq(M.keyAction("Enter"), "fullscreen", "Enter still takes the cursor's screen");

// Bascule zone ↔ fenêtre, balayée sur le domaine FERMÉ des trois modes.
const wantToggle = { zone: "window", window: "zone", fullscreen: "window" };
for (const mode of M.MODES) {
  eq(M.toggleWindowMode(mode), wantToggle[mode], `toggleWindowMode(${mode})`);
}
// Le segment « Fenêtre » n'est plus inerte : il sélectionne, comme les deux autres.
for (const current of M.MODES) {
  for (const clicked of M.MODES) {
    eq(M.selectMode(current, clicked), clicked, `selectMode(${current}, ${clicked}) must select what was clicked`);
  }
}
// En mode fenêtre il n'y a pas de tracé : le rectangle libre s'efface.
eq(M.canTrace("window"), false, "the window mode draws no marquee");

// ───────────────────────── 4. Les jetons de la fenêtre allumée ─────────────────────────

const css = read("src/overlay.css").replace(/\/\*[\s\S]*?\*\//g, "");
const rules = [];
const ruleRe = /([^{}]+)\{([^{}]*)\}/g;
let match;
while ((match = ruleRe.exec(css)) !== null) {
  rules.push({ selector: match[1].trim().replace(/\s+/g, " "), body: match[2] });
}
if (rules.length === 0) fail("src/overlay.css holds no rule");
const ruleFor = (selector) => {
  const found = rules.find((entry) => entry.selector === selector);
  if (!found) fail(`src/overlay.css must declare ${selector}`);
  return found;
};

// « remplissage --ns-window-fill, contour --ns-window-line 1 px, hors-champ --ns-veil-strong »
// (maquette Widget §03). Assertion de VALEUR sur les jetons présents dans la règle.
const highlight = ruleFor(".ns-overlay-winhl");
for (const token of ["--ns-window-fill", "--ns-window-line", "--ns-veil-strong", "--ns-win-radius"]) {
  if (!highlight.body.includes(token)) {
    fail(`.ns-overlay-winhl must use ${token} (Widget maquette §03)`);
  }
}
if (!/border:\s*1px\s+solid\s+var\(--ns-window-line\)/.test(highlight.body)) {
  fail(".ns-overlay-winhl must draw a 1 px --ns-window-line border");
}
// Le voile fort du mode fenêtre quand aucune fenêtre n'est sous le curseur.
if (!ruleFor(".ns-overlay-veil-strong").body.includes("--ns-veil-strong")) {
  fail(".ns-overlay-veil-strong must use --ns-veil-strong");
}

// « sans transition » : la cible change au pixel. Espace petit et énumérable — les quatre
// propriétés par lesquelles un fondu s'écrit en CSS. Une cinquième (p. ex. une @keyframes
// nommée ailleurs) resterait dehors : c'est dit, pas prétendu couvert.
for (const property of ["transition", "transition-property", "animation", "animation-name"]) {
  if (new RegExp(`(^|;|\\s)${property}\\s*:`).test(highlight.body)) {
    fail(`.ns-overlay-winhl must not ${property}: the hovered window changes at the pixel, without a fade`);
  }
}
if (/@keyframes/.test(css)) {
  fail("src/overlay.css must declare no @keyframes: the overlay never animates");
}

// 0 plasma sur l'overlay : le voile, le tracé et la fenêtre allumée sont en encres neutres.
const tinted = rules.filter((entry) => /--ns-plasma|#ff8a3d/i.test(entry.body)).map((entry) => entry.selector);
eq(tinted, [], "no rule of the overlay may tint anything with plasma — it would sit on captured pixels");

// ───────────────────────── 5. Le câblage de l'overlay ─────────────────────────

const tsx = read("src/overlay.tsx");
for (const symbol of ["topmostAt", "windowHud"]) {
  if (!new RegExp(`\\b${symbol}\\b`).test(tsx)) {
    fail(`src/overlay.tsx must use ${symbol} from src/windowmode.ts`);
  }
}
if (!/from\s+["']\.\/windowmode["']/.test(tsx)) {
  fail('src/overlay.tsx must import the window model from "./windowmode"');
}
// Le handler du gel applique l'état neuf AU SURVOL aussi : un index de fenêtre qui survivrait
// à la session désignerait une fenêtre de l'ancien gel. Même classe que le survol d'écran que
// le banc CDP du 2026-08-24 avait trouvé, et la valeur vient de la MÊME source (`freshSession`).
const loadBlock = tsx.match(/const load = \(payload: Frozen\) => \{[\s\S]*?\n {4}\};/);
if (!loadBlock) fail("src/overlay.tsx must declare `const load = (payload: Frozen) => { ... };`");
if (!/setHover\(start\.hover\)/.test(loadBlock[0])) {
  fail(
    "src/overlay.tsx: the freeze handler must clear the hovered window from freshSession(), not keep the last session's index",
  );
}
if (!/invoke<[^>]*>\(\s*["']window_rects["']\s*\)/.test(tsx) && !/invoke\(\s*["']window_rects["']\s*\)/.test(tsx)) {
  fail('src/overlay.tsx must pull the anonymous rect list with invoke("window_rects") and no payload');
}
// Le commit porte **l'index** de la fenêtre peinte, et rien d'autre (correction du plan du
// 2026-08-24). Un rectangle arbitraire n'est pas rejeté : il est inexprimable. La clé unique est
// assertée par valeur — une clé de plus rouvrirait le chemin d'une géométrie.
const commitCall = tsx.match(/invoke\(\s*["']commit_window["'],\s*\{([\s\S]*?)\}\s*\)/);
if (!commitCall) fail('src/overlay.tsx must invoke("commit_window", { ... }) on a click in window mode');
const keys = [...commitCall[1].matchAll(/(^|[\s,{])([a-zA-Z_]\w*)\s*(?::|,|\}|$)/gm)].map((m) => m[2]);
eq([...new Set(keys)].sort(), ["hover", "index"],
  "commit_window carries the index of the painted window — the `hover` state itself, and nothing else");
// **Source unique par construction** : la valeur envoyée est l'état `hover`, celui-là même que
// le rendu utilise pour peindre. Un hit-test REFAIT au clic serait un second chemin vers le même
// fait, et c'est la classe de défaut que la jurisprudence (règle 3) demande d'éviter.
if (!/\bindex:\s*hover\b/.test(commitCall[1]) && !/\{\s*hover\s*\}/.test(commitCall[0])) {
  fail(
    `commit_window must send the \`hover\` state itself, not a hit-test re-run at the click: ${commitCall[0]}`,
  );
}
if (!/rects\[hover\]/.test(tsx)) {
  fail("src/overlay.tsx must paint the highlight from rects[hover] — the very index it commits");
}
// Le hit-test ne tourne qu'au survol. Un `topmostAt` dans le handler de clic rouvrirait le
// second chemin ; la garde compte les appels, sur un espace petit et énumérable.
const hitTests = (tsx.match(/topmostAt\(/g) ?? []).length;
if (hitTests !== 1) {
  fail(`topmostAt must be called exactly once — at the hover, never again at the click (got ${hitTests})`);
}

// ───────────────────────── 6. Rust enregistre les deux commandes ─────────────────────────

const libRs = read("src-tauri/src/lib.rs");
for (const command of ["invoke_commit_window", "invoke_window_rects"]) {
  if (!libRs.includes(command)) {
    fail(`src-tauri/src/lib.rs must register session::${command} in invoke_handler`);
  }
}

// ───────────────────────── 7. 0 titre côté front ─────────────────────────

// Liste NOIRE, assumée comme telle : elle épingle les noms par lesquels un titre arriverait si
// quelqu'un l'ajoutait sans y penser. Elle ne ferme pas l'espace des noms. La part qui, elle,
// ne dépend d'aucun nom est l'arité de `windowHud` (§2) et la forme du type de charge utile
// vérifiée juste en dessous.
const frontSources = ["src/windowmode.ts", "src/overlay.tsx", "src/overlay.css"];
for (const rel of frontSources) {
  const body = read(rel);
  for (const banned of ["title", "caption", "windowName", "appName", "processName"]) {
    if (new RegExp(`\\b${banned}\\b`, "i").test(body)) {
      fail(`${rel} must carry no window ${banned}: spec 2.3 forbids it in the HUD, the events and the logs`);
    }
  }
}
// Le type que le front déclare pour un rectangle servi par Rust : exactement quatre nombres.
// Un cinquième champ est le chemin par lequel un libellé traverserait l'IPC.
const declared = read("src/windowmode.ts").match(/export type WindowRect = \{([\s\S]*?)\};/);
if (!declared) fail("src/windowmode.ts must declare `export type WindowRect = { ... };`");
// Extraction de TOUS les champs, quel que soit leur type : une première rédaction ne lisait
// que `\w+: number`, et un champ `label: string` la traversait sans être vu (mesuré, sonde
// différentielle M48). L'assertion porte donc sur l'ensemble entier des noms déclarés.
const fields = [...declared[1].matchAll(/(\w+)\s*:/g)].map((m) => m[1]);
eq(fields.sort(), ["height", "width", "x", "y"],
  "a served window rect is four numbers: an extra field of ANY type is how a title would cross the IPC");

console.log("ok window mode (hit-test, HUD without a title, neutral tokens, no plasma)");
