// Interface FR + EN : un catalogue par côté, parité des clés, aucune chaîne d'interface en dur
// hors catalogue, choix de la langue dans Réglages, bascule à chaud.
//
// Ce que la garde lit, et comment :
//   1. le catalogue front `src/i18n.ts`, ÉVALUÉ (transpilé seul : il n'importe rien) — parité
//      des clés et des types fr / en, valeurs non vides, fonctions jouées sur des arguments ;
//   2. le catalogue Rust `novashot-core/src/i18n.rs`, LU (une entrée par clé, deux littéraux) ;
//   3. les sources front (`src/*.tsx`, `src/*.ts` hors catalogue) et Rust de production
//      (`src-tauri/src/*.rs` et `novashot-core/src/*.rs`, avant `#[cfg(test)]`, hors catalogue),
//      commentaires retirés, à la recherche d'un texte d'interface écrit en dur ;
//   4. le câblage : la rangée Langue de Réglages, `useLang` dans chaque vue, l'écoute ciblée.
//
// Les exceptions sont ÉNUMÉRÉES ci-dessous, fichier par fichier, texte par texte. Une
// exception qui ne sert plus fait rougir la garde : la liste ne grossit pas en silence.
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const problems = [];
const fail = (msg) => {
  console.error(msg);
  process.exit(1);
};
const problem = (msg) => problems.push(msg);
const read = (p) => {
  const path = join(root, p);
  if (!existsSync(path)) fail(`${p} missing`);
  return readFileSync(path, "utf8").replace(/\r\n/g, "\n");
};
const eq = (got, want, label) => {
  if (JSON.stringify(got) !== JSON.stringify(want)) {
    problem(`${label}\n    got  ${JSON.stringify(got)}\n    want ${JSON.stringify(want)}`);
  }
};

// ───────────────────────── 1. Le catalogue front, évalué ─────────────────────────

const ts = (await import("typescript")).default;
const catalogJs = ts.transpileModule(read("src/i18n.ts"), {
  compilerOptions: { module: ts.ModuleKind.ESNext, target: ts.ScriptTarget.ES2020 },
}).outputText;
const I18N = await import(`data:text/javascript;base64,${Buffer.from(catalogJs).toString("base64")}`);
const { CATALOG, LANGS, LANG_NAMES, LANGUAGE_EVENT, asLang, langFromLocale } = I18N;

eq(LANGS, ["fr", "en"], "LANGS must be exactly fr, en — in the order of the settings segment");
eq(Object.keys(CATALOG).sort(), ["en", "fr"], "CATALOG must hold exactly fr and en");
// Les noms des langues ne se traduisent pas : chacun s'écrit dans sa langue.
eq(LANG_NAMES, { fr: "Français", en: "English" }, "LANG_NAMES must be Français | English, untranslated");

// Arguments d'échantillon des libellés paramétrés, par arité.
const SAMPLE_ARGS = [[], [3], [3, 10]];
const leaves = (node, path = []) =>
  Object.entries(node).flatMap(([key, value]) =>
    value !== null && typeof value === "object" ? leaves(value, [...path, key]) : [[[...path, key].join("."), value]],
  );
const frLeaves = new Map(leaves(CATALOG.fr));
const enLeaves = new Map(leaves(CATALOG.en));
const onlyIn = (a, b) => [...a.keys()].filter((key) => !b.has(key)).sort();
eq(
  { onlyFr: onlyIn(frLeaves, enLeaves), onlyEn: onlyIn(enLeaves, frLeaves) },
  { onlyFr: [], onlyEn: [] },
  "fr and en must carry exactly the same keys",
);
const rendered = (value) => (typeof value === "function" ? value(...SAMPLE_ARGS[value.length]) : value);
for (const [key, fr] of frLeaves) {
  const en = enLeaves.get(key);
  if (en === undefined) continue;
  if (typeof fr !== typeof en) problem(`catalogue ${key}: fr is a ${typeof fr}, en a ${typeof en}`);
  if (typeof fr === "function" && fr.length !== en.length) {
    problem(`catalogue ${key}: fr takes ${fr.length} argument(s), en ${en.length}`);
  }
  for (const [lang, value] of [["fr", fr], ["en", en]]) {
    if (typeof value !== "string" && typeof value !== "function") {
      problem(`catalogue ${lang}.${key} must be a string or a function, got ${typeof value}`);
      continue;
    }
    const text = rendered(value);
    if (typeof text !== "string" || text.trim() === "") problem(`catalogue ${lang}.${key} renders empty`);
  }
}

// Une valeur identique dans les deux langues est un oubli de traduction — sauf ces clés,
// ÉNUMÉRÉES : des mots que l'anglais écrit comme le français, ou des noms de touches.
const SAME_IN_BOTH = [
  "hotkey.alt", // touche Alt
  "hotkey.ctrl", // touche Ctrl
  "hotkey.win", // touche Windows
  "settings.format", // « Format » s'écrit pareil
  "settings.groupDestination", // « DESTINATION » s'écrit pareil
  "settings.hours24", // « 24 h » : unité internationale
  "settings.qualityStandard", // « Standard » s'écrit pareil
  "tools.rect", // « Rectangle » s'écrit pareil
];
const same = [...frLeaves.keys()]
  .filter((key) => enLeaves.has(key) && rendered(frLeaves.get(key)) === rendered(enLeaves.get(key)))
  .sort();
eq(same, SAME_IN_BOTH, "fr and en values must differ except the enumerated SAME_IN_BOTH keys");

// Règle de la langue par défaut — la même que Rust (`Lang::from_locale`), balayée sur les
// formes déclarées : fr-FR, fr-CA, fr, fr_BE, FR, en-US, de-DE, francais, vide, illisible.
for (const [locale, want] of [
  ["fr-FR", "fr"],
  ["fr-CA", "fr"],
  ["fr", "fr"],
  ["fr_BE", "fr"],
  ["FR", "fr"],
  [" fr-FR ", "fr"],
  ["en-US", "en"],
  ["de-DE", "en"],
  ["francais", "en"],
  ["", "en"],
  [null, "en"],
  [undefined, "en"],
]) {
  eq(langFromLocale(locale), want, `langFromLocale(${JSON.stringify(locale)})`);
}
for (const [value, want] of [["fr", "fr"], ["en", "en"], ["FR", null], ["de", null], [null, null], [1, null]]) {
  eq(asLang(value), want, `asLang(${JSON.stringify(value)})`);
}

// Le nom de l'événement de bascule est le même des deux côtés.
const prefsRs = read("src-tauri/src/prefs.rs");
const rustEvent = prefsRs.match(/pub const LANGUAGE_EVENT: &str = "([^"]+)";/);
if (!rustEvent) problem("prefs.rs must declare pub const LANGUAGE_EVENT");
else eq(LANGUAGE_EVENT, rustEvent[1], "LANGUAGE_EVENT must be the event prefs.rs emits");

// ───────────────────────── 2. Le catalogue Rust, lu ─────────────────────────

const i18nRs = read("src-tauri/crates/novashot-core/src/i18n.rs");
const rustEntries = [...i18nRs.matchAll(/^\s*(\w+)\s*=>\s*"([^"]*)",\s*"([^"]*)";/gm)].map((m) => ({
  key: m[1],
  fr: m[2],
  en: m[3],
}));
const declared = (i18nRs.match(/^\s*\w+\s*=>/gm) ?? []).length;
if (rustEntries.length === 0) problem("the Rust catalogue declares no entry");
eq(rustEntries.length, declared, "every Rust catalogue entry must carry exactly two literals, fr then en");
// Aucune entrée Rust n'est identique dans les deux langues (énumération vide, déclarée).
const RUST_SAME_IN_BOTH = [];
eq(
  rustEntries.filter((entry) => entry.fr === entry.en).map((entry) => entry.key),
  RUST_SAME_IN_BOTH,
  "Rust catalogue values must differ between fr and en",
);
for (const entry of rustEntries) {
  if (entry.fr.trim() === "" || entry.en.trim() === "") problem(`Rust catalogue ${entry.key} has an empty value`);
}
// Le motif par défaut et le titre de l'éditeur, dictés par la spec, par valeur.
for (const [key, fr, en] of [
  ["FilenamePattern", "Capture {date} à {heure}", "Screenshot {date} at {time}"],
  ["EditorTitle", "Capture {date} à {time} — {width} × {height}", "Screenshot {date} at {time} — {width} × {height}"],
  ["MenuSettings", "Réglages…", "Settings…"],
  ["MenuStack", "Les 10 dernières", "Last 10"],
  ["MenuQuit", "Quitter NovaShot", "Quit NovaShot"],
  ["SettingsTitle", "Réglages", "Settings"],
  ["StackTitle", "Les 10 dernières", "Last 10"],
]) {
  const entry = rustEntries.find((candidate) => candidate.key === key);
  if (!entry) problem(`the Rust catalogue must declare ${key}`);
  else eq([entry.fr, entry.en], [fr, en], `Rust catalogue ${key}`);
}

// ───────────────────────── 3. Aucun texte d'interface en dur ─────────────────────────

const stripJs = (src) =>
  src
    .replace(/\/\*[\s\S]*?\*\//g, (block) => block.replace(/[^\n]/g, " "))
    .replace(/(^|[^:"'`\\])\/\/[^\n]*/g, (_, lead) => lead);
const stripRust = (src) =>
  src
    .split("#[cfg(test)]")[0]
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .replace(/^\s*\/\/[^\n]*$/gm, "")
    .replace(/([;{},)])\s*\/\/[^\n]*/g, "$1");

// Un texte « français » : une lettre accentuée du français, ou un mot-outil courant. L'anglais
// en dur est attrapé par la sonde JSX et attributs ci-dessous (texte nu, title, aria-label…).
const FRENCH = /[àâçéèêëîïôûùüÿœÀÂÇÉÈÊËÎÏÔÛÙÜŸŒ]|\b(?:le|la|les|des|une|pour|avec|dans|sur|pas|est|aux|du)\b/;
const LETTERS = /[A-Za-zÀ-ÿ]{2,}/;

// Exceptions ÉNUMÉRÉES — fichier → textes exacts admis. Chacune dit pourquoi elle n'est pas
// un texte d'interface à traduire. Une exception qui ne sert plus fait rougir la garde.
const FRONT_EXCEPTIONS = {
  "src/App.tsx": [
    "Alt+Shift+S", // placeholder : syntaxe d'accélérateur, identique dans les deux langues
  ],
  "src/settings.tsx": [
    "PNG", // nom de format
    "JPEG", // nom de format
    "16 px", // marge, unité internationale
  ],
  "src/stack.tsx": [
    "Alt", // touche dessinée en <kbd> (la touche « S » voisine n'a qu'une lettre)
  ],
};
const RUST_EXCEPTIONS = {};

const used = new Set();
const admitted = (rel, text, table) => {
  const list = table[rel] ?? [];
  if (list.includes(text)) {
    used.add(`${rel}\u0000${text}`);
    return true;
  }
  return false;
};

const frontFiles = readdirSync(join(root, "src"))
  .filter((name) => /\.(tsx|ts)$/.test(name) && !name.endsWith(".d.ts") && name !== "i18n.ts")
  .map((name) => `src/${name}`);
for (const rel of frontFiles) {
  const code = stripJs(read(rel));
  const hits = [];
  // a. Littéraux de chaîne qui parlent français (tsx et ts).
  for (const m of code.matchAll(/(["'`])((?:\\.|(?!\1)[^\\\n])*)\1/g)) {
    const text = m[2];
    if (FRENCH.test(text)) hits.push(text);
  }
  if (rel.endsWith(".tsx")) {
    // b. Texte nu entre balises JSX : `>Copier<`, `> Annuler\n </button>`.
    for (const m of code.matchAll(/>([^<>{}]*)</g)) {
      const raw = m[1];
      if (/=$/.test(code.slice(0, m.index).trimEnd())) continue;
      if (/[;=()]|=>|&&|\|\|/.test(raw)) continue;
      const text = raw.replace(/\s+/g, " ").trim();
      if (LETTERS.test(text)) hits.push(text);
    }
    // c. Attributs lus par un humain ou un lecteur d'écran, écrits en littéral.
    for (const m of code.matchAll(/\b(?:title|aria-label|placeholder|alt|label)="([^"]*)"/g)) {
      if (LETTERS.test(m[1])) hits.push(m[1]);
    }
  }
  for (const text of new Set(hits)) {
    if (!admitted(rel, text, FRONT_EXCEPTIONS)) {
      problem(`${rel}: UI text written outside the catalogue: ${JSON.stringify(text)} — move it to src/i18n.ts`);
    }
  }
}

const rustFiles = [
  ...readdirSync(join(root, "src-tauri/src"))
    .filter((name) => name.endsWith(".rs"))
    .map((name) => `src-tauri/src/${name}`),
  ...readdirSync(join(root, "src-tauri/crates/novashot-core/src"))
    .filter((name) => name.endsWith(".rs") && name !== "i18n.rs")
    .map((name) => `src-tauri/crates/novashot-core/src/${name}`),
];
for (const rel of rustFiles) {
  const code = stripRust(read(rel));
  for (const m of code.matchAll(/"((?:\\.|[^"\\\n])*)"/g)) {
    const text = m[1];
    if (FRENCH.test(text) && !admitted(rel, text, RUST_EXCEPTIONS)) {
      problem(`${rel}: UI text written outside the catalogue: ${JSON.stringify(text)} — move it to novashot_core::i18n`);
    }
  }
}

for (const [table, name] of [[FRONT_EXCEPTIONS, "FRONT_EXCEPTIONS"], [RUST_EXCEPTIONS, "RUST_EXCEPTIONS"]]) {
  for (const [rel, texts] of Object.entries(table)) {
    for (const text of texts) {
      if (!used.has(`${rel}\u0000${text}`)) {
        problem(`${name}: ${rel} ${JSON.stringify(text)} no longer occurs — remove the exception`);
      }
    }
  }
}

// ───────────────────────── 4. Le câblage ─────────────────────────

// Chaque vue lit sa langue par useLang ; la barre d'indication la reçoit de l'overlay.
for (const rel of ["src/App.tsx", "src/widget.tsx", "src/stack.tsx", "src/overlay.tsx", "src/editor.tsx", "src/settings.tsx"]) {
  const src = read(rel);
  if (!/const \{[^}]*\bt\b[^}]*\} = useLang\(\);/.test(src)) problem(`${rel} must read its catalogue with useLang()`);
  if (!/from "\.\/uselang"/.test(src)) problem(`${rel} must import useLang from ./uselang`);
}
if (!/<HintBar mode=\{mode\} onSelect=\{chooseMode\} t=\{t\} \/>/.test(read("src/overlay.tsx"))) {
  problem("src/overlay.tsx must hand its catalogue to the hint bar (<HintBar … t={t} />)");
}

// useLang : la langue des préférences, puis l'écoute CIBLÉE de la fenêtre courante (Rust émet
// par label, emit_to), et l'attribut lang du document suit.
const uselang = read("src/uselang.ts");
if (!/invoke<[^>]*>\("prefs_snapshot"\)[\s\S]{0,200}asLang\(prefs\.language\)/.test(uselang)) {
  problem("useLang must start from the prefs language (prefs_snapshot → asLang(prefs.language))");
}
if (!/getCurrentWebviewWindow\(\)\.listen<string>\(LANGUAGE_EVENT,/.test(uselang)) {
  problem("useLang must listen to LANGUAGE_EVENT on the current webview window (targeted, not a broadcast)");
}
if (!/document\.documentElement\.lang = lang;/.test(uselang)) {
  problem("useLang must keep <html lang> in step with the language");
}
if (/\blisten\(\s*LANGUAGE_EVENT/.test(uselang)) {
  problem("useLang must not listen to LANGUAGE_EVENT globally — Rust sends it to each window by label");
}

// Rust : la bascule émet à chaque fenêtre ouverte, par label, jamais en diffusion.
const prefsProd = prefsRs.split("#[cfg(test)]")[0];
if (!/emit_to\(EventTarget::webview_window\(label\), LANGUAGE_EVENT, lang\.code\(\)\)/.test(prefsProd)) {
  problem("prefs.rs must send LANGUAGE_EVENT to each open window with emit_to(EventTarget::webview_window(label), …)");
}
if (/\.emit\(\s*LANGUAGE_EVENT/.test(prefsProd)) {
  problem("prefs.rs must not broadcast LANGUAGE_EVENT with emit — target each window");
}

// Réglages : la rangée Langue est la PREMIÈRE, elle réutilise .row et .seg, ses deux segments
// sont LANG_NAMES (jamais traduits), et un clic enregistre par save_prefs.
const settings = read("src/settings.tsx");
const firstGroup = settings.match(/<div className="grp[^"]*">\{(t\.settings\.\w+)\}<\/div>/);
eq(firstGroup && firstGroup[1], "t.settings.groupLanguage", "the first group of Réglages must be the language");
const langAt = settings.indexOf("{t.settings.groupLanguage}");
const nextGroupAt = settings.indexOf('<div className="grp', langAt + 1);
const langRow = langAt >= 0 && nextGroupAt > langAt ? settings.slice(langAt, nextGroupAt) : "";
if (!langRow) problem("Réglages must carry a language row");
const classes = [...langRow.matchAll(/className=(?:"([^"]*)"|\{[^}]*?"([^"]*)"[^}]*?"([^"]*)"\})/g)]
  .flatMap((m) => [m[1], m[2], m[3]])
  .filter((value) => value !== undefined)
  .flatMap((value) => value.split(/\s+/))
  .filter(Boolean);
eq(
  [...new Set(classes)].sort(),
  ["on", "row", "row-l", "row-s", "row-t", "seg"],
  "the language row reuses .row and .seg only (no new visual component)",
);
for (const needle of [
  "{t.settings.language}",
  "{t.settings.languageHint}",
  "{LANGS.map((code) => (",
  "{LANG_NAMES[code]}",
  'className={prefs.language === code ? "on" : ""}',
  "onClick={() => onLanguage(code)}",
]) {
  if (!langRow.includes(needle)) problem(`the language row must carry ${needle}`);
}
if (/t\.settings\.(?:french|english)|Français|English/.test(langRow)) {
  problem("the two language names come from LANG_NAMES, never from the catalogue nor inlined");
}
const onLanguage = settings.match(/const onLanguage = \(language: Lang\) => \{([\s\S]*?)\n {2}\};/);
if (!onLanguage) problem("Réglages must declare onLanguage(language: Lang)");
else if (!/invoke<Prefs>\("save_prefs", \{ prefs: next \}\)\s*\.then\(\(saved\) => setPrefs\(saved\)\)/.test(onLanguage[1])) {
  problem('onLanguage must save at once — invoke<Prefs>("save_prefs", { prefs: next }).then((saved) => setPrefs(saved))');
}
if (!/\blanguage: Lang;/.test(settings)) problem("the Prefs type of Réglages must carry language: Lang");

if (problems.length > 0) fail(`i18n:\n  - ${problems.join("\n  - ")}`);
console.log(
  `ok i18n (${frLeaves.size} front keys in fr and en, ${rustEntries.length} Rust keys, ${frontFiles.length} front + ${rustFiles.length} Rust sources scanned, ${SAME_IN_BOTH.length} enumerated identical keys)`,
);
