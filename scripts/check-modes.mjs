// Lot 2.2 — barre d'indication à 3 segments, aperçu plein écran, HUD sans nom de moniteur.
// Oracle : .claude/specs/phase-2-modes-multi-ecrans.md § 2.2
//
// Ce que cette garde épingle, et ce qu'elle laisse dehors :
//   — le MODÈLE de la barre est asserté par VALEUR, sur le domaine fermé des trois modes ;
//   — le RENDU React n'est pas exécuté ici (pas de DOM) : la garde structurelle du bloc
//     `ns-hint-modes` dit qu'il n'y a qu'un élément et qu'un `.map`, elle ne prouve pas
//     que le navigateur affiche trois cases. Le banc opérateur reste à jouer.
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

// ───────────────────────── 1. Le modèle pur, asserté par valeur ─────────────────────────

const loadModes = (src) => {
  const stripped = src
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .replace(/\/\/[^\n]*/g, "")
    .replace(/import\s+type\s+[^;]*;/g, "")
    .replace(/export\s+type\s+\w+\s*=\s*[^;]*;/g, "")
    .replace(/:\s*readonly\s+\w+\[\]/g, "")
    .replace(/:\s*Record<[^>]*>/g, "")
    .replace(/:\s*(Mode|Segment|Shortcut|KeyAction|SessionStart|PointerKind|Strings)\b(\[\])?/g, "")
    .replace(/:\s*(string|boolean|number)\b(\[\])?/g, "")
    .replace(/\bexport\s+/g, "");
  // Une annotation de type inconnue du dépouillement ci-dessus casserait l'évaluation avec un
  // « Unexpected token » illisible. On échoue AVANT, en nommant le type resté en place.
  // Position de TYPE seulement : suivie d'une virgule, d'une parenthèse, d'un `;`, d'un `=`,
  // d'une accolade ou d'une fin de ligne. `label: MODE_LABELS[entry]` est une valeur, pas un type.
  const leftover = stripped.match(/:\s*([A-Z]\w*)\s*(?=[,);={]|$)/m);
  if (leftover) {
    fail(
      `src/modes.ts carries a type annotation this gate does not strip: "${leftover[1]}". Add it to the stripper in scripts/check-modes.mjs.`,
    );
  }
  try {
    return new Function(
      `${stripped}\nreturn { MODES, shortcuts, hintSegments, selectMode, keyAction, toggleWindowMode, isUnveiled, canTrace, freshSession, scaleLabel, screenRankLabel, fullscreenHud, takesModeEcho, POINTER_KINDS, pointerInsideAfter };`,
    )();
  } catch (err) {
    return fail(`src/modes.ts did not evaluate: ${err}`);
  }
};

const M = loadModes(read("src/modes.ts"));

// Les libellés viennent du catalogue (`src/i18n.ts`), transpilé seul : il n'importe rien. Les
// attendus ci-dessous restent écrits à la main, en français ET en anglais.
const loadCatalog = async () => {
  const ts = (await import("typescript")).default;
  const js = ts.transpileModule(read("src/i18n.ts"), {
    compilerOptions: { module: ts.ModuleKind.ESNext, target: ts.ScriptTarget.ES2020 },
  }).outputText;
  return import(`data:text/javascript;base64,${Buffer.from(js).toString("base64")}`);
};
const { CATALOG } = await loadCatalog();
const FR = CATALOG.fr;
const EN = CATALOG.en;
for (const name of [
  "MODES",
  "shortcuts",
  "toggleWindowMode",
  "hintSegments",
  "selectMode",
  "keyAction",
  "isUnveiled",
  "canTrace",
  "freshSession",
  "scaleLabel",
  "screenRankLabel",
  "fullscreenHud",
]) {
  if (M[name] === undefined) fail(`src/modes.ts must export ${name}`);
}

// Le domaine des modes est FERMÉ : c'est ce qui rend complet chaque balayage ci-dessous.
eq(M.MODES, ["zone", "window", "fullscreen"], "MODES must be the three modes, in bar order");

// « Exactement 3 segments : Zone · Fenêtre · Plein écran, pas de 4ᵉ case défilant. »
// Assertion de VALEUR sur le tableau entier, balayée sur les trois modes — le domaine
// d'entrée de `hintSegments` est MODES, donc ce balayage est complet, pas un échantillon.
const segmentsFor = (active) => [
  { mode: "zone", label: "Zone", active: active === "zone" },
  { mode: "window", label: "Fenêtre", active: active === "window" },
  { mode: "fullscreen", label: "Plein écran", active: active === "fullscreen" },
];
const segmentsForEn = (active) => [
  { mode: "zone", label: "Area", active: active === "zone" },
  { mode: "window", label: "Window", active: active === "window" },
  { mode: "fullscreen", label: "Full screen", active: active === "fullscreen" },
];
for (const mode of M.MODES) {
  eq(M.hintSegments(mode, EN), segmentsForEn(mode), `hintSegments(${mode}, en)`);
  const got = M.hintSegments(mode, FR);
  eq(got, segmentsFor(mode), `hintSegments(${mode}) must carry exactly the three segments`);
  if (got.length !== 3) fail(`hintSegments(${mode}) must have 3 segments, got ${got.length}`);
  const on = got.filter((segment) => segment.active).length;
  if (on !== 1) fail(`hintSegments(${mode}) must light exactly one segment, got ${on}`);
}
for (const banned of ["défilant", "defilant", "scroll", "Défilement"]) {
  if (JSON.stringify(M.MODES).includes(banned) || read("src/modes.ts").includes(banned)) {
    fail(`spec 2.2 forbids a fourth "${banned}" segment`);
  }
}

// ─── Raccourcis : CONTEXTUELS en nombre ET en libellé (amendement du 2026-08-24) ───
//
// Les trois SEGMENTS restent constants — c'est la clause « pas de 4ᵉ case défilant », assertée
// plus haut. Les RACCOURCIS, eux, dépendent du mode : la maquette Widget §04 n'annonce pas
// `Espace` dans l'aperçu plein écran, et y relabelle `⏎`.
//
// Le compte n'est plus une constante : c'est une **fonction du mode**, et c'est cette fonction
// qui est assertée par valeur, sur le domaine FERMÉ des trois modes. Le tableau attendu est
// écrit ici en entier, mode par mode — c'est l'oracle, et il vient de la maquette :
//
//   §02 zone        : Espace « fenêtre »            · ⏎ « plein écran »      · Échap « annuler »
//   §03 fenêtre     : Espace « revenir à la zone »  · ⏎ « plein écran »      · Échap « annuler »
//   §04 plein écran :  (pas d'Espace)               · ⏎ « prendre cet écran » · Échap « annuler »
const EXPECTED_HINTS = {
  zone: [
    { key: "Espace", label: "fenêtre" },
    { key: "⏎", label: "plein écran" },
    { key: "Échap", label: "annuler" },
  ],
  window: [
    { key: "Espace", label: "revenir à la zone" },
    { key: "⏎", label: "plein écran" },
    { key: "Échap", label: "annuler" },
  ],
  fullscreen: [
    { key: "⏎", label: "prendre cet écran" },
    { key: "Échap", label: "annuler" },
  ],
};
// Les mêmes raccourcis en anglais, écrits à la main.
const EXPECTED_HINTS_EN = {
  zone: [
    { key: "Space", label: "window" },
    { key: "⏎", label: "full screen" },
    { key: "Esc", label: "cancel" },
  ],
  window: [
    { key: "Space", label: "back to area" },
    { key: "⏎", label: "full screen" },
    { key: "Esc", label: "cancel" },
  ],
  fullscreen: [
    { key: "⏎", label: "take this screen" },
    { key: "Esc", label: "cancel" },
  ],
};
for (const mode of M.MODES) {
  eq(M.shortcuts(mode, EN), EXPECTED_HINTS_EN[mode], `shortcuts(${mode}, en)`);
  eq(M.shortcuts(mode, FR), EXPECTED_HINTS[mode], `shortcuts(${mode}) — maquette Widget §02/§03/§04`);
  const got = M.shortcuts(mode, FR);
  eq(
    got.length,
    EXPECTED_HINTS[mode].length,
    `shortcuts(${mode}) must carry ${EXPECTED_HINTS[mode].length} hints, got ${got.length}`,
  );
  // `Échap annuler` est le seul raccourci de TOUS les modes : il ferme la session partout.
  eq(got[got.length - 1], { key: "Échap", label: "annuler" }, `${mode} must always offer Échap`);
}

// ─── Les libellés sont DÉRIVÉS de ce qui opère le geste, jamais d'une table parallèle ───
//
// C'est ce qui empêche « ce qui est affiché » et « ce qui est fait » de diverger. Deux liens,
// chacun asserté sur le domaine fermé :
//   — le libellé d'`Espace` dit où `toggleWindowMode` mène ;
//   — le libellé de `⏎` dit « prendre cet écran » exactement dans le mode qui DÉMASQUE un
//     écran sous le pointeur, ce que décide `isUnveiled`.
for (const mode of M.MODES) {
  const hints = M.shortcuts(mode, FR);
  const space = hints.find((hint) => hint.key === "Espace");
  if (space) {
    eq(
      space.label,
      M.toggleWindowMode(mode) === "zone" ? "revenir à la zone" : "fenêtre",
      `the Espace hint of ${mode} must describe where toggleWindowMode(${mode}) leads`,
    );
  }
  const enter = hints.find((hint) => hint.key === "⏎");
  if (!enter) fail(`shortcuts(${mode}) must always offer ⏎: it commits in every mode`);
  eq(
    enter.label,
    M.isUnveiled(mode, true) ? "prendre cet écran" : "plein écran",
    `the ⏎ hint of ${mode} must follow isUnveiled(${mode}) — it names the screen already shown`,
  );
}
// `Espace` n'est ANNONCÉ que hors de l'aperçu plein écran (maquette §04). La touche, elle,
// reste active partout — `keyAction(" ")` le dit, et le rapport déclare cet écart entre ce que
// la barre annonce et ce que le clavier accepte.
eq(
  M.MODES.filter((mode) => M.shortcuts(mode, FR).some((hint) => hint.key === "Espace")),
  ["zone", "window"],
  "Espace is advertised in the two tracing modes, and not in the fullscreen preview (§04)",
);
eq(M.keyAction(" "), "window", "…while the key itself still answers in every mode");

// Clic sur un segment. Domaine fermé 3 × 3, balayé en entier. Depuis le lot 2.3 les TROIS
// segments sélectionnent : le mode fenêtre existe, et l'entrée TO_WIRE qui portait l'inertie
// du segment « Fenêtre » a été retirée. Le balayage complet dit aussi que la sélection ne
// dépend pas du mode courant.
for (const current of M.MODES) {
  for (const clicked of M.MODES) {
    eq(M.selectMode(current, clicked), clicked, `selectMode(${current}, ${clicked})`);
  }
}

// Clavier. `keyAction` ne prend PAS le mode : Échap annule, ⏎ prend l'écran du curseur et
// Espace bascule le mode fenêtre dans les trois modes, et c'est structurel — il n'y a pas de
// mode à qui les cacher. Le balayage ci-dessous porte donc sur les touches ; il en exerce
// cinq, il ne ferme pas l'espace des touches (toute autre chaîne rend null par défaut, ce que
// les cas "a" et "Tab" échantillonnent).
if (M.keyAction.length !== 1) {
  fail(`keyAction must take the key alone (no mode), got arity ${M.keyAction.length}`);
}
for (const [key, want] of [
  ["Escape", "cancel"],
  ["Enter", "fullscreen"],
  [" ", "window"],
  ["a", null],
  ["Tab", null],
]) {
  eq(M.keyAction(key), want, `keyAction(${JSON.stringify(key)})`);
}

// Un nouveau gel repart d'un état neuf. Trouvé AU BANC CDP du 2026-08-24 : les overlays sont
// cachés, jamais détruits (PR #12), donc leur état React survit à la session. Un écran survolé
// puis abandonné par Échap restait « sous le pointeur » ; au gel suivant, cliquer « Plein écran »
// démasquait DEUX écrans à la fois. Aucun test unitaire ne voyait ce cumul.
// Lot 2.3 : le survol de fenêtre entre dans la même valeur — un index de fenêtre qui
// survivrait à la session désignerait une fenêtre de l'ancien gel.
eq(
  M.freshSession(),
  { mode: "zone", pointerInside: false, hover: null },
  "a new freeze resets the mode to zone AND drops the stale pointer claim and the stale window",
);

// Aperçu plein écran : seul l'écran qui porte le pointeur se démasque. Domaine fermé 3 × 2.
for (const mode of M.MODES) {
  for (const inside of [true, false]) {
    const want = mode === "fullscreen" && inside;
    eq(M.isUnveiled(mode, inside), want, `isUnveiled(${mode}, ${inside})`);
    eq(M.canTrace(mode), mode === "zone", `canTrace(${mode})`);
  }
}

// HUD : cotes px physiques + échelle. Balayage de six échelles ; la borne est déclarée, elle
// ne ferme pas l'espace des réels.
for (const [scale, want] of [
  [1, "@1x"],
  [1.25, "@1.25x"],
  [1.5, "@1.5x"],
  [1.75, "@1.75x"],
  [2, "@2x"],
  [3, "@3x"],
]) {
  eq(M.scaleLabel(scale), want, `scaleLabel(${scale})`);
}
// Rang de l'écran (amendement du 2026-08-24) : `ÉCRAN PRINCIPAL` pour le rang 1, `ÉCRAN <n>`
// ensuite. Balayage de sept rangs ; la borne est déclarée, l'espace des entiers n'est pas fermé.
eq(M.screenRankLabel(1, FR), "ÉCRAN PRINCIPAL", "rank 1 is the main screen");
eq(M.screenRankLabel(1, EN), "MAIN SCREEN", "rank 1 is the main screen (en)");
for (const rank of [2, 3, 4, 9, 12, 33]) {
  eq(M.screenRankLabel(rank, FR), `ÉCRAN ${rank}`, `screenRankLabel(${rank})`);
  eq(M.screenRankLabel(rank, EN), `SCREEN ${rank}`, `screenRankLabel(${rank}, en)`);
}
// « jamais le modèle ni un libellé OS ou utilisateur » : le seul texte que la fonction peut
// produire est `ÉCRAN PRINCIPAL` ou `ÉCRAN <chiffres>` (`MAIN SCREEN` / `SCREEN <chiffres>`),
// et ses entrées sont un NOMBRE et le catalogue. Depuis l'interface bilingue, le second
// paramètre est le catalogue de la langue, déclaré `t: Strings` dans la signature : c'est lui,
// et lui seul, qui occupe la place où un libellé d'OS entrerait.
if (M.screenRankLabel.length !== 2) {
  fail(
    `screenRankLabel must take the rank and the catalogue only — a third parameter is how an OS label would reach the HUD (arity ${M.screenRankLabel.length})`,
  );
}
const modesSrc = read("src/modes.ts");
for (const signature of [
  "screenRankLabel(rank: number, t: Strings): string",
  "  rank: number,\n  t: Strings,\n): string {\n  return `${width} × ${height} ${scaleLabel(scale)} · ${screenRankLabel(rank, t)}`;",
]) {
  if (!modesSrc.includes(signature)) {
    fail(`src/modes.ts: the HUD's only non-number input is the catalogue (t: Strings), expected:\n${signature}`);
  }
}
for (const rank of [1, 2, 7, 20]) {
  for (const [T, shape] of [
    [FR, /^ÉCRAN (PRINCIPAL|\d+)$/],
    [EN, /^(MAIN SCREEN|SCREEN \d+)$/],
  ]) {
    const label = M.screenRankLabel(rank, T);
    if (!shape.test(label)) {
      fail(`screenRankLabel(${rank}) must render a rank, never a name: got ${JSON.stringify(label)}`);
    }
  }
}

eq(
  M.fullscreenHud(1920, 1080, 1, 1, FR),
  "1920 × 1080 @1x · ÉCRAN PRINCIPAL",
  "fullscreenHud on the primary @1x screen",
);
eq(
  M.fullscreenHud(3024, 1964, 2, 2, FR),
  "3024 × 1964 @2x · ÉCRAN 2",
  "fullscreenHud on the second @2x screen",
);
eq(
  M.fullscreenHud(2560, 1440, 1.25, 3, FR),
  "2560 × 1440 @1.25x · ÉCRAN 3",
  "fullscreenHud on the third @1.25x screen",
);
eq(
  M.fullscreenHud(3024, 1964, 2, 2, EN),
  "3024 × 1964 @2x · SCREEN 2",
  "fullscreenHud on the second @2x screen (en)",
);
// La fonction reçoit une taille, une échelle et un RANG — quatre nombres — puis le catalogue.
// Un sixième paramètre est la façon dont un libellé de moniteur entrerait.
if (M.fullscreenHud.length !== 5) {
  fail(
    `fullscreenHud must take width, height, scale, rank and the catalogue only — a sixth parameter is how a monitor name gets in (arity ${M.fullscreenHud.length})`,
  );
}

// ───────────────────────── 2. La barre rendue suit le modèle ─────────────────────────

const hintTsx = read("src/hintbar.tsx");
if (!/from\s+["']\.\/modes["']/.test(hintTsx)) {
  fail('src/hintbar.tsx must import its model from "./modes"');
}
// Les deux modèles sont non seulement importés, mais appelés **avec le mode courant**. La
// première rédaction ne cherchait que le symbole : la mutation M65 (`shortcuts("zone")`, des
// raccourcis figés quel que soit le mode) la traversait sans la faire mordre.
for (const symbol of ["hintSegments", "shortcuts"]) {
  if (!new RegExp(`\\b${symbol}\\b`).test(hintTsx)) {
    fail(`src/hintbar.tsx must render ${symbol}, not its own list`);
  }
  const call = hintTsx.match(new RegExp(`\\b${symbol}\\(([^)]*)\\)`));
  if (!call) fail(`src/hintbar.tsx must call ${symbol}(...)`);
  if (call[1].trim() !== "mode, t") {
    fail(
      `src/hintbar.tsx must call ${symbol}(mode, t) — the bar follows the current mode and language, it does not freeze on one: got ${symbol}(${call[1]})`,
    );
  }
}
for (const literal of ["Zone", "Fenêtre", "Plein écran", "Espace", "Échap"]) {
  if (hintTsx.includes(`>${literal}<`) || hintTsx.includes(`"${literal}"`)) {
    fail(`src/hintbar.tsx must take "${literal}" from src/modes.ts, never inline it`);
  }
}
// Le bloc des segments : une seule source d'éléments, un seul élément. Un 4ᵉ segment écrit
// à la main y ajouterait une balise. Espace petit et énumérable — c'est la seule garde de
// motif de ce fichier, et elle ne dit rien du nombre de cases peintes par le navigateur.
const modesAt = hintTsx.indexOf('className="ns-hint-modes"');
if (modesAt < 0) fail('src/hintbar.tsx must wrap the segments in className="ns-hint-modes"');
const modesEnd = hintTsx.indexOf("</div>", modesAt);
if (modesEnd < 0) fail("src/hintbar.tsx: the ns-hint-modes block is unclosed");
const modesBlock = hintTsx.slice(modesAt, modesEnd);
if (modesBlock.includes("<div")) {
  fail("src/hintbar.tsx: a nested <div> in the segment block breaks this guard's slice");
}
const elements = (modesBlock.match(/<[a-zA-Z]/g) ?? []).length;
if (elements !== 1) {
  fail(`the segment block must hold exactly one element, produced by the map, got ${elements}`);
}
const maps = (modesBlock.match(/\.map\(/g) ?? []).length;
if (maps !== 1) fail(`the segment block must hold exactly one .map(, got ${maps}`);
if (!/hintSegments\(/.test(modesBlock) && !/segments\.map\(/.test(modesBlock)) {
  fail("the segment block must map over hintSegments(mode)");
}

// ───────────────────────── 3. Le plasma, et rien que le segment actif ─────────────────

const hintCss = read("src/hintbar.css").replace(/\/\*[\s\S]*?\*\//g, "");
const rules = [];
const ruleRe = /([^{}]+)\{([^{}]*)\}/g;
let match;
while ((match = ruleRe.exec(hintCss)) !== null) {
  rules.push({ selector: match[1].trim().replace(/\s+/g, " "), body: match[2] });
}
if (rules.length === 0) fail("src/hintbar.css holds no rule");
const tinted = rules
  .filter((rule) => /--ns-plasma|#ff8a3d/i.test(rule.body))
  .map((rule) => rule.selector);
eq(
  tinted,
  [".ns-hint-seg-on"],
  "plasma may tint the active segment of the indication bar and nothing else",
);

// ───────────────────────── 4. L'overlay câble le tout ─────────────────────────

const tsx = read("src/overlay.tsx");
// Le rang affiché est celui que le backend a envoyé : le front n'en fabrique aucun, et n'a
// aucun libellé à fabriquer avec. Seul le catalogue `t` de la langue courante suit le rang.
if (!/fullscreenHud\([\s\S]{0,160}?frozen\.rank,\s*t,?\s*\)/.test(tsx)) {
  fail("src/overlay.tsx must feed the HUD the rank the backend sent (frozen.rank), then the catalogue t");
}
for (const symbol of ["keyAction", "isUnveiled", "canTrace", "selectMode", "fullscreenHud"]) {
  if (!new RegExp(`\\b${symbol}\\b`).test(tsx)) {
    fail(`src/overlay.tsx must use ${symbol} from src/modes.ts`);
  }
}
if (!/<HintBar\b/.test(tsx)) fail("src/overlay.tsx must render <HintBar /> on every overlay");
// Le handler du gel applique l'état neuf : sans cela, l'overlay caché rouvre avec le survol
// de la session précédente (banc CDP du 2026-08-24).
const loadFn = tsx.match(/const load = \(payload: Frozen\) => \{[\s\S]*?\n {4}\};/);
if (!loadFn) fail("src/overlay.tsx must declare `const load = (payload: Frozen) => { ... };`");
if (!/freshSession\(\)/.test(loadFn[0])) {
  fail("src/overlay.tsx: the overlay-frozen handler must apply freshSession(), not just the mode");
}
// Le sujet écouté est celui que Rust ÉMET, lu dans session.rs au moment du gate : les deux
// littéraux doivent être égaux, pas seulement se ressembler. Campagne M34 : la première
// rédaction cherchait la sous-chaîne « overlay-mode » et laissait passer un
// « overlay-mode-noop » côté front — un abonnement à un sujet que Rust n'émet jamais.
const sessionRs = read("src-tauri/src/session.rs");
const emitted = sessionRs.match(/app\.emit\(\s*"([a-z0-9-]+)",\s*ModeChanged/);
if (!emitted) {
  fail("src-tauri/src/session.rs must broadcast the mode: app.emit(\"<topic>\", ModeChanged { .. })");
}
const topic = emitted[1];
if (!new RegExp(`listen(<[^>]*>)?\\(\\s*["']${topic}["']`).test(tsx)) {
  fail(
    `src/overlay.tsx must listen to exactly "${topic}", the topic session.rs emits: one bar click switches every overlay`,
  );
}
if (!/invoke\(\s*["']set_mode["']/.test(tsx)) {
  fail('src/overlay.tsx must invoke("set_mode") when a segment is clicked');
}
// ⏎ n'emporte AUCUNE charge utile : le moniteur est résolu côté Rust, à partir du curseur.
const enterCall = tsx.match(/invoke\(\s*["']commit_fullscreen["'][^)]*\)/);
if (!enterCall) fail('src/overlay.tsx must invoke("commit_fullscreen") on Enter');
if (!/^invoke\(\s*["']commit_fullscreen["']\s*\)$/.test(enterCall[0])) {
  fail(
    `commit_fullscreen must be invoked with no payload — the front must not name a monitor: ${enterCall[0]}`,
  );
}

const libRs = read("src-tauri/src/lib.rs");
for (const command of ["invoke_commit_fullscreen", "invoke_set_mode"]) {
  if (!libRs.includes(command)) {
    fail(`src-tauri/src/lib.rs must register session::${command} in invoke_handler`);
  }
}

// ───────────── Survol stable : écho du mode, et pointeur suivi par chaque événement ─────────────
//
// Ce que ces gardes épinglent : la décision par VALEUR (écho 3 × 3, sortes de pointeur fermées
// à 4) et la FORME du câblage dans overlay.tsx (niveau ② : présence + argument). Ce qu'elles
// laissent dehors : que Chromium émette bien `pointerdown` en capture sous un pointeur immobile
// (banc) — et l'état initial d'un pointeur immobile à l'affichage, qui n'est pas lu à l'OS.

// Rust rediffuse le mode à TOUS les overlays, celui du geste compris : l'écho du mode déjà
// courant ne remet rien à zéro. Domaine fermé 3 × 3.
for (const current of M.MODES) {
  for (const received of M.MODES) {
    eq(
      M.takesModeEcho(current, received),
      received !== current,
      `takesModeEcho(${current}, ${received})`,
    );
  }
}
eq(M.POINTER_KINDS, ["enter", "move", "down", "leave"], "POINTER_KINDS is the closed list of four");
for (const kind of M.POINTER_KINDS) {
  eq(M.pointerInsideAfter(kind), kind !== "leave", `pointerInsideAfter(${kind})`);
}

// L'écouteur du mode ne réinitialise QUE sur un mode qui n'est pas le sien.
if (
  !/listen<\{ mode: Mode \}>\("overlay-mode", \(event\) => \{\s*if \(takesModeEcho\(modeRef\.current, event\.payload\.mode\)\) resetTo\(event\.payload\.mode\);\s*\}\)/.test(
    tsx,
  )
) {
  fail(
    'src/overlay.tsx: the "overlay-mode" listener must reset only when takesModeEcho(modeRef.current, event.payload.mode)',
  );
}
const resetBody = tsx.match(/const resetTo = useCallback\(\(next: Mode\) => \{[\s\S]*?\n {2}\}, \[\]\);/);
if (!resetBody) fail("src/overlay.tsx must declare `const resetTo = useCallback((next: Mode) => { ... }, []);`");
for (const step of ["modeRef.current = next;", "setMode(next);", "setTrace(null);", "setHover(null);"]) {
  if (!resetBody[0].includes(step)) fail(`src/overlay.tsx: resetTo must ${step}`);
}
const applyBody = tsx.match(/const applyMode = useCallback\([\s\S]*?\n {4}\},\n {4}\[resetTo\],\n {2}\);/);
if (!applyBody || !/resetTo\(next\);[\s\S]*invoke\("set_mode", \{ mode: next \}\)/.test(applyBody[0])) {
  fail("src/overlay.tsx: applyMode must resetTo(next) then invoke set_mode");
}

// `pointerInside` n'a que deux écrivains : l'état neuf de session, et trackPointer.
const writers = [...tsx.matchAll(/setPointerInside\(([^;]*)\);/g)].map((match) => match[1]);
eq(
  writers,
  ["start.pointerInside", "pointerInsideAfter(kind)"],
  "src/overlay.tsx writes pointerInside only from freshSession and from trackPointer",
);
for (const kind of M.POINTER_KINDS) {
  const calls = tsx.split(`trackPointer("${kind}")`).length - 1;
  if (calls !== 1) fail(`src/overlay.tsx must call trackPointer("${kind}") exactly once, got ${calls}`);
}
for (const [handler, kind] of [
  ["onPointerEnter", "enter"],
  ["onPointerLeave", "leave"],
  ["onPointerMove", "move"],
]) {
  const body = tsx.match(new RegExp(`const ${handler} = \\([^)]*\\) => \\{[\\s\\S]*?\\n {2}\\};`));
  if (!body || !body[0].includes(`trackPointer("${kind}")`)) {
    fail(`src/overlay.tsx: ${handler} must trackPointer("${kind}")`);
  }
}
// `down` en phase de CAPTURE, sur la surface : la barre d'indication arrête la propagation de
// `pointerdown` en bouillonnement, et un clic immobile sur « Plein écran » doit compter.
if (!/className="ns-overlay"\s+onPointerDownCapture=\{\(\) => trackPointer\("down"\)\}/.test(tsx)) {
  fail('src/overlay.tsx: the .ns-overlay surface must carry onPointerDownCapture={() => trackPointer("down")}');
}

console.log("ok modes (3 segments, fullscreen preview, HUD without a monitor name, stable hover)");
