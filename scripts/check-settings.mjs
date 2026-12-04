// Lot 4.1 — fenêtre Réglages : chrome Windows, prefs, interrupteurs, format, Modifier…
// Lot 4.2 — sélecteur 4 coins (figure) + Enregistrer silent (éditeur, pas ici).
// Lot 4.3 — occupation du temp, Révéler (opener), auto-purge, Purger maintenant (seule modale).
// Oracle : .claude/specs/phase-4-reglages-pile.md § 4.1 · § 4.2 · § 4.3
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

const tsxPath = join(root, "src/settings.tsx");
const cssPath = join(root, "src/settings.css");
const rsPath = join(root, "src-tauri/src/settings.rs");
const prefsPath = join(root, "src-tauri/src/prefs.rs");
if (!existsSync(tsxPath)) fail("src/settings.tsx missing");
if (!existsSync(cssPath)) fail("src/settings.css missing");
if (!existsSync(rsPath)) fail("src-tauri/src/settings.rs missing");
if (!existsSync(prefsPath)) fail("src-tauri/src/prefs.rs missing");

const tsx = read("src/settings.tsx");
const css = read("src/settings.css");
const rs = read("src-tauri/src/settings.rs");
const prefs = read("src-tauri/src/prefs.rs");
const prod = rs.split("#[cfg(test)]")[0];
const prefsProd = prefs.split("#[cfg(test)]")[0];
const main = read("src/main.tsx");
const libRs = read("src-tauri/src/lib.rs");
const app = read("src/App.tsx");
const hotkey = read("src-tauri/src/hotkey.rs");
const session = read("src-tauri/src/session.rs");
const i18nRs = read("src-tauri/crates/novashot-core/src/i18n.rs");

// Libellés : le catalogue front (`src/i18n.ts`, sans import, transpilé seul). `L` asserte la
// valeur française d'une clé — celle de la maquette, inchangée — ET sa valeur anglaise, puis
// rend l'expression que le tsx doit porter (`t.settings.title`). `shows` la cherche bornée :
// `t.settings.days7` ne se confond pas avec `t.settings.days70`.
const tsc = (await import("typescript")).default;
const catalogJs = tsc.transpileModule(read("src/i18n.ts"), {
  compilerOptions: { module: tsc.ModuleKind.ESNext, target: tsc.ScriptTarget.ES2020 },
}).outputText;
const { CATALOG } = await import(
  `data:text/javascript;base64,${Buffer.from(catalogJs).toString("base64")}`
);
const FR = CATALOG.fr;
const EN = CATALOG.en;
const L = (path, french, english) => {
  const [group, key] = path.split(".");
  eq(FR[group][key], french, `catalogue fr.${path}`);
  eq(EN[group][key], english, `catalogue en.${path}`);
  return `t.${path}`;
};
const shows = (expr) => new RegExp(`\\b${expr.replace(/\./g, "\\.")}\\b(?![\\w(])`).test(tsx);

if (!shows(L("settings.title", "Réglages", "Settings"))) {
  fail('src/settings.tsx must show the title "Réglages" (t.settings.title)');
}
if (!prod.includes(".title(text(crate::prefs::current(app).language, Text::SettingsTitle))")) {
  fail('settings.rs must set the window title "Réglages" from the catalogue (Text::SettingsTitle, prefs language)');
}
if (!i18nRs.includes('SettingsTitle => "Réglages", "Settings";')) {
  fail('the Rust catalogue must title the settings window "Réglages" / "Settings"');
}

for (const fire of ["#ff5f57", "#febc2e", "#28c840"]) {
  if (tsx.includes(fire) || css.includes(fire) || prod.includes(fire)) {
    fail(`macOS traffic light ${fire} must not appear on the product settings window`);
  }
}

if (!prod.includes("decorations(true)")) {
  fail("settings window must use decorations(true) — native Windows chrome, DS §07");
}
if (prod.includes("decorations(false)")) {
  fail("settings window must not be frameless");
}
if (prod.includes("transparent(true)")) {
  fail("settings window must not be transparent");
}
if (!prod.includes('"settings"') && !prod.includes("`settings`")) {
  fail('settings.rs must use the stable label "settings"');
}
if (!/index\.html\?surface=settings/.test(prod)) {
  fail("settings.rs must load index.html?surface=settings");
}

if (!/from\s+["']\.\/settings\.css["']/.test(tsx) && !/import\s+["']\.\/settings\.css["']/.test(tsx)) {
  fail('src/settings.tsx must import "./settings.css"');
}
if (!/--ns-/.test(css)) {
  fail("src/settings.css must use --ns-* tokens");
}
if (!/--ns-panel|--ns-bg|--ns-surface/.test(css)) {
  fail("src/settings.css must paint with --ns-panel / --ns-bg / --ns-surface");
}

if (!/surface === ["']settings["']/.test(main)) {
  fail('src/main.tsx must route surface=settings');
}
if (!/from\s+["']\.\/settings["']/.test(main)) {
  fail('src/main.tsx must import the settings surface from "./settings"');
}
if (!/surface === ["']overlay["']/.test(main) || !/surface === ["']widget["']/.test(main)) {
  fail("src/main.tsx must keep overlay and widget routes");
}
if (!/<App\s*\/>/.test(main)) {
  fail("src/main.tsx must keep App as the default (banc) surface");
}

if (!/\bt\.bench\.title\b/.test(app) || FR.bench.title !== "Banc") {
  fail("App.tsx remains the banc: it must still mention Banc (t.bench.title)");
}
if ((app.match(/<button\b/g) || []).length !== 1) {
  fail("App.tsx remains the banc: exactly 1 button");
}
if (/\bRéglages\b/.test(app) || /\bt\.settings\./.test(app)) {
  fail("App.tsx must not become the settings window");
}

if (!shows(L("settings.clipboardAlways", "Ne se désactive pas", "Always on"))) {
  fail('src/settings.tsx must say "Ne se désactive pas" next to the clipboard switch');
}
if (!shows(L("settings.clipboard", "Presse-papiers", "Clipboard"))) {
  fail('src/settings.tsx must label the clipboard row "Presse-papiers"');
}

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

/// Body of `fn {name}` — identifier, not a prefix (`fn save` must not hit `fn save_to`).
const rustFnBody = (src, name) => {
  const needle = `fn ${name}`;
  let from = 0;
  while (from < src.length) {
    const rel = src.indexOf(needle, from);
    if (rel < 0) return null;
    const after = rel + needle.length;
    const next = src[after];
    if (next && /[A-Za-z0-9_]/.test(next)) {
      from = after;
      continue;
    }
    const open = src.indexOf("{", rel);
    if (open < 0) return null;
    return braceBody(src, open);
  }
  return null;
};

/// Body of `const name = () => …` or `function name()`. Expression arrows included.
const jsHandlerBody = (src, name) => {
  const constRe = new RegExp(
    `(?:const|let)\\s+${name}\\s*=\\s*(?:async\\s*)?\\([^)]*\\)\\s*=>`,
  );
  const matched = constRe.exec(src);
  if (matched) {
    let i = matched.index + matched[0].length;
    while (src[i] === " " || src[i] === "\n") i += 1;
    if (src[i] === "{") return braceBody(src, i);
    const start = i;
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
      if (c === '"' || c === "'" || c === "`") {
        quote = c;
        continue;
      }
      if (c === "{" || c === "(" || c === "[") depth += 1;
      else if (c === "}" || c === ")" || c === "]") depth -= 1;
      else if ((c === ";" || c === "\n") && depth <= 0) return src.slice(start, i);
    }
    return src.slice(start);
  }
  const fnRe = new RegExp(`function\\s+${name}\\s*\\(`);
  const fn = fnRe.exec(src);
  if (!fn) return null;
  const open = src.indexOf("{", fn.index);
  if (open < 0) return null;
  return braceBody(src, open);
};

const invokeNames = (src) =>
  [...(src ?? "").matchAll(/invoke(?:<[^>]*>)?\(\s*["']([^"']+)["']/g)].map((hit) => hit[1]);

const buttons = jsxButtons(tsx);
const clipboardRegion = (() => {
  const at = tsx.search(/\{t\.settings\.clipboard\}/);
  if (at < 0) return "";
  return tsx.slice(at, at + 900);
})();
const clipButtons = jsxButtons(clipboardRegion);
const clipSwitch = clipButtons.find((button) => /role=["']switch["']/.test(button.openTag));
if (!clipSwitch) {
  fail("Presse-papiers must be a switch (role=switch)");
}
if (!/\bdisabled\b/.test(clipSwitch.openTag)) {
  fail("Presse-papiers switch must be disabled — it does not turn off");
}
if (!/aria-checked=["']true["']/.test(clipSwitch.openTag) && !/\bchecked\b/.test(clipSwitch.openTag)) {
  fail("Presse-papiers switch must be ON (aria-checked=true)");
}

// Raccourcis de l'éditeur : la liste est une fonction pure de src/hotkeycombo.ts, assertée par
// VALEUR dans les deux langues, et Réglages la rend telle quelle.
const comboJs = tsc.transpileModule(read("src/hotkeycombo.ts"), {
  compilerOptions: { module: tsc.ModuleKind.ESNext, target: tsc.ScriptTarget.ES2022 },
}).outputText;
const comboModel = await import(`data:text/javascript;base64,${Buffer.from(comboJs).toString("base64")}`);
if (typeof comboModel.editorShortcuts !== "function") fail("src/hotkeycombo.ts must export editorShortcuts(t)");
eq(
  comboModel.editorShortcuts(FR),
  ["1", "2", "3", "4", "Ctrl+Z", "Ctrl+Maj+Z", "Ctrl+S", "Ctrl+C", "Échap"],
  "src/settings.tsx must display the editor shortcuts (fr)",
);
eq(
  comboModel.editorShortcuts(EN),
  ["1", "2", "3", "4", "Ctrl+Z", "Ctrl+Shift+Z", "Ctrl+S", "Ctrl+C", "Esc"],
  "src/settings.tsx must display the editor shortcuts (en)",
);
if (!/\{editorShortcuts\(t\)\.map\(\(shortcut\) => \(\s*<kbd key=\{shortcut\}>\{shortcut\}<\/kbd>/.test(tsx)) {
  fail("src/settings.tsx must display every editor shortcut: {editorShortcuts(t).map((shortcut) => <kbd …>{shortcut}</kbd>)}");
}
const inputs = tsx.match(/<input\b[\s\S]*?>/g) ?? [];
for (const input of inputs) {
  for (const shortcut of ["Ctrl+Z", "Ctrl+Maj+Z", "Ctrl+S", "Ctrl+C", "Échap", "editorShortcuts"]) {
    if (input.includes(shortcut)) {
      fail(`editor shortcut "${shortcut}" must be displayed, not editable (found in <input>)`);
    }
  }
}
if (!shows(L("settings.editorShortcuts", "Raccourcis de l'éditeur", "Editor shortcuts"))) {
  fail('src/settings.tsx must show "Raccourcis de l\'éditeur"');
}

if (!tsx.includes("Alt+S") && !/combo/.test(tsx)) {
  fail("src/settings.tsx must display Alt+S (or the current combo) as the global shortcut");
}
// Un bouton se retrouve par la clé qu'il rend : `{t.settings.modify}`.
const btn = (path, french, english) => `{${L(path, french, english)}}`;
const modifier = buttons.find((button) => button.text === btn("settings.modify", "Modifier…", "Change…"));
if (!modifier) fail('src/settings.tsx must have a "Modifier…" button');
if (!/invoke(<[^>]*>)?\(\s*["']set_hotkey["']/.test(tsx)) {
  fail('Modifier… must invoke("set_hotkey") — the handler stays in Rust');
}
if (/\bregister\s*\(/.test(tsx)) {
  fail("src/settings.tsx must not call register( — shortcuts register in Rust");
}
if (/globalShortcut|plugin-global-shortcut/.test(tsx)) {
  fail("src/settings.tsx must not import the JS global-shortcut plugin");
}

// Le motif par défaut suit la langue : Rust le fournit (catalogue Rust, `FilenamePattern`) et
// Réglages affiche le motif des préférences, jamais un défaut à lui. En attendant la réponse de
// `prefs_snapshot`, le champ est vide plutôt qu'un défaut français écrit en dur.
if (!i18nRs.includes('FilenamePattern => "Capture {date} à {heure}", "Screenshot {date} at {time}";')) {
  fail('the filename pattern must default to "Capture {date} à {heure}" / "Screenshot {date} at {time}" (Rust catalogue)');
}
if (!/value=\{prefs\.filename_pattern\}/.test(tsx) || !/filename_pattern:\s*"",/.test(tsx)) {
  fail('src/settings.tsx must show the filename pattern "Capture {date} à {heure}" of the prefs (value={prefs.filename_pattern}, placeholder "")');
}
if (tsx.includes("Capture {date}") || tsx.includes("Screenshot {date}")) {
  fail("src/settings.tsx must not carry its own default pattern: Rust owns it, in the prefs language");
}
const choose = buttons.find((button) => button.text === btn("settings.choose", "Choisir…", "Choose…"));
if (!choose) fail('src/settings.tsx must have a "Choisir…" button for the save folder');
eq(attrExpr(choose.openTag, "onClick"), "onPickDir", "Choisir… onClick must be onPickDir");
eq(
  invokeNames(jsHandlerBody(tsx, "onPickDir")),
  ["pick_save_dir"],
  "Choisir… must invoke pick_save_dir",
);
if (!/invoke(<[^>]*>)?\(\s*["']pick_save_dir["']/.test(tsx)) {
  fail('Choisir… must invoke("pick_save_dir")');
}
const pickBody = rustFnBody(prefsProd, "invoke_pick_save_dir");
if (!pickBody) fail("prefs.rs must declare fn invoke_pick_save_dir");
if (!pickBody.includes(".pick_folder(")) {
  fail("pick_save_dir must call pick_folder (folder dialog), not pick_file");
}
if (/\.pick_file\s*\(/.test(pickBody)) {
  fail("pick_save_dir must not call pick_file");
}
const done = buttons.find((button) => button.text === btn("common.done", "Terminé", "Done"));
if (!done) fail('src/settings.tsx must have a "Terminé" button');
eq(attrExpr(done.openTag, "onClick"), "onDone", "Terminé onClick must be onDone");
eq(
  invokeNames(jsHandlerBody(tsx, "onDone")).filter(
    (name) => name === "save_prefs" || name === "close_settings",
  ),
  ["save_prefs", "close_settings"],
  "Terminé onClick must persist via save_prefs then close_settings",
);
if (!/invoke(<[^>]*>)?\(\s*["']save_prefs["']/.test(tsx)) {
  fail('Terminé must persist via invoke("save_prefs")');
}
const reset = buttons.find((button) => button.text === btn("settings.reset", "Réinitialiser", "Reset"));
if (!reset) fail('src/settings.tsx must have a "Réinitialiser" button');
eq(attrExpr(reset.openTag, "onClick"), "onReset", "Réinitialiser onClick must be onReset");
if (!/setPrefs\(\s*defaults\s*\)/.test(jsHandlerBody(tsx, "onReset") ?? "")) {
  fail(
    "Réinitialiser must call setPrefs(defaults) — Prefs::default() / prefs_defaults, not a dead setPrefs",
  );
}
const saveBody = rustFnBody(prefsProd, "save_to");
if (!saveBody) fail("prefs.rs must declare fn save_to");
if (!/std::fs::write\s*\(/.test(saveBody) && !/fs::write\s*\(/.test(saveBody)) {
  fail("save_to must write prefs.json to disk (std::fs::write)");
}
const loadBody = rustFnBody(prefsProd, "load_from");
if (!loadBody) fail("prefs.rs must declare fn load_from");
if (!/read_to_string/.test(loadBody)) {
  fail("load_from must read prefs.json from disk");
}

if (!/\bPNG\b/.test(tsx) || !/\bJPEG\b/.test(tsx)) {
  fail("src/settings.tsx must offer PNG and JPEG format segments");
}
if (!tsx.includes("@1x") || !shows(L("settings.scaleOrigin", "Écran d'origine", "Source screen"))) {
  fail("src/settings.tsx must offer scale @1x | Écran d'origine");
}
if (
  !shows(L("settings.qualityStandard", "Standard", "Standard")) ||
  !shows(L("settings.qualityHigh", "Élevée", "High")) ||
  !shows(L("settings.qualityMax", "Maximale", "Maximum"))
) {
  fail("src/settings.tsx must show JPEG quality Standard · Élevée · Maximale");
}

const qualityAt = tsx.indexOf(`{${L("settings.quality", "Qualité", "Quality")}}`);
if (qualityAt < 0) fail('src/settings.tsx must have a "Qualité" row');
const qualitySlice = tsx.slice(qualityAt, qualityAt + 1200);
if (!/disabled/.test(qualitySlice)) {
  fail("Qualité must be disabled when the format is PNG");
}
if (
  !/format\s*!==\s*["']jpeg["']/.test(tsx) &&
  !/format\s*===\s*["']png["']/.test(tsx) &&
  !/qualityEnabled/.test(tsx)
) {
  fail("quality disabled must follow format === png (or qualityEnabled(format))");
}
const qualityDisabled = tsx.match(/disabled=\{prefs\.format === ["']png["']\}/g) ?? [];
if (qualityDisabled.length !== 3) {
  fail(
    `each of the three quality buttons must be disabled={prefs.format === "png"}, got ${qualityDisabled.length}`,
  );
}

for (const [path, group, english] of [
  ["settings.groupShortcut", "RACCOURCI", "SHORTCUT"],
  ["settings.groupDestination", "DESTINATION", "DESTINATION"],
  ["settings.groupFormat", "FORMAT ET QUALITÉ", "FORMAT AND QUALITY"],
  ["settings.groupTemp", "DOSSIER TEMPORAIRE", "TEMPORARY FOLDER"],
]) {
  if (!shows(L(path, group, english))) {
    fail(`src/settings.tsx must show the group heading "${group}" (t.${path})`);
  }
}
if (/TO WIRE[:\s].*4\.3/i.test(tsx)) {
  fail("lot 4.3 must ship the temp group, not a TO WIRE comment");
}

if (/\bLes 10 dernières\b/.test(tsx) || /\bVider la pile\b/.test(tsx) || /\bt\.stack\./.test(tsx)) {
  fail("settings must not ship the stack (lot 4.4 window)");
}
if (/\btray\b/i.test(tsx) || /\bzone de notification\b/.test(tsx)) {
  fail("settings must not ship the tray (lot 4.4)");
}

const purgePath = join(root, "src-tauri/src/purge.rs");
if (!existsSync(purgePath)) fail("src-tauri/src/purge.rs missing");
const purge = read("src-tauri/src/purge.rs");
const purgeProd = purge.split("#[cfg(test)]")[0];
const winFiles = read("src-tauri/crates/novashot-windows/src/files.rs");

if (!/className=["']grp danger["']/.test(tsx) && !/["']grp danger["']/.test(tsx)) {
  fail('the temp folder group must be danger (class "grp danger")');
}
if (!/\.b-dan\b/.test(css)) {
  fail("src/settings.css must style the danger button (.b-dan)");
}

if (!shows(L("settings.reveal", "Révéler", "Reveal"))) {
  fail('src/settings.tsx must have a "Révéler" button');
}
if (!shows(L("settings.purgeNow", "Purger maintenant", "Purge now"))) {
  fail('src/settings.tsx must have a "Purger maintenant" button');
}
if (!shows(L("settings.autoPurge", "Purger automatiquement", "Purge automatically"))) {
  fail('src/settings.tsx must show "Purger automatiquement"');
}
if (!shows(L("settings.occupation", "Occupation actuelle", "Current usage"))) {
  fail('src/settings.tsx must show "Occupation actuelle"');
}
if (!shows(L("settings.hours24", "24 h", "24 h"))) {
  fail('auto-purge delays must include "24 h"');
}
if (!shows(L("settings.days7", "7 jours", "7 days"))) {
  fail('auto-purge delays must include "7 jours"');
}
if (!shows(L("settings.days30", "30 jours", "30 days"))) {
  fail('auto-purge delays must include "30 jours"');
}
if (!shows(L("settings.purgeTitle", "Purger le dossier temporaire ?", "Purge the temporary folder?"))) {
  fail('the modal title must be "Purger le dossier temporaire ?"');
}

if (/\b34 fichiers\b/.test(tsx) || /\b212 Mo\b/.test(tsx) || /\b34 files\b/.test(tsx) || /\b212 MB\b/.test(tsx)) {
  fail("occupation must be measured, not the mockup figures 34 fichiers / 212 Mo");
}
if (!/invoke(?:<[^>]*>)?\(\s*["']temp_occupation["']/.test(tsx)) {
  fail('occupation must be measured at open via invoke("temp_occupation")');
}

const revealBtn = buttons.find((button) => button.text === btn("settings.reveal", "Révéler", "Reveal"));
if (!revealBtn) fail('src/settings.tsx must have a "Révéler" button');
eq(attrExpr(revealBtn.openTag, "onClick"), "onReveal", "Révéler onClick must be onReveal");
eq(
  invokeNames(jsHandlerBody(tsx, "onReveal") ?? ""),
  ["reveal_temp"],
  "Révéler must invoke reveal_temp (opener API), not a shell",
);

const purgeNowBtn = buttons.find(
  (button) => button.text === btn("settings.purgeNow", "Purger maintenant", "Purge now"),
);
if (!purgeNowBtn) fail('src/settings.tsx must have a "Purger maintenant" button');
eq(
  attrExpr(purgeNowBtn.openTag, "onClick"),
  "onPurgeNow",
  "Purger maintenant onClick must be onPurgeNow",
);
if (!/\bb-dan\b/.test(purgeNowBtn.openTag)) {
  fail("Purger maintenant must use the danger button class b-dan");
}
eq(
  invokeNames(jsHandlerBody(tsx, "onPurgeNow") ?? ""),
  [],
  "Purger maintenant opens the modal; it must not invoke purge_temp yet",
);

const cancelBtn = buttons.find((button) => button.text === btn("common.cancel", "Annuler", "Cancel"));
if (!cancelBtn) fail('the purge modal must have "Annuler"');
eq(
  attrExpr(cancelBtn.openTag, "onClick"),
  "onCancelPurge",
  "Annuler onClick must be onCancelPurge",
);
eq(
  invokeNames(jsHandlerBody(tsx, "onCancelPurge") ?? ""),
  [],
  "Annuler is a no-op — it must not invoke purge_temp",
);

const confirmBtn = buttons.find((button) => button.text === btn("settings.purge", "Purger", "Purge"));
if (!confirmBtn) fail('the purge modal must have "Purger"');
eq(
  attrExpr(confirmBtn.openTag, "onClick"),
  "onConfirmPurge",
  "Purger onClick must be onConfirmPurge",
);
if (!/\bb-dan\b/.test(confirmBtn.openTag)) {
  fail("Purger (modal) must use the danger button class b-dan");
}
eq(
  invokeNames(jsHandlerBody(tsx, "onConfirmPurge") ?? "").filter((name) => name === "purge_temp"),
  ["purge_temp"],
  "Purger (modal) must invoke purge_temp",
);

const modalAt = tsx.indexOf("{t.settings.purgeTitle}");
if (modalAt < 0) fail('the modal title must be "Purger le dossier temporaire ?"');
const modalSlice = tsx.slice(modalAt, modalAt + 1800);
if (!/occupation\.count/.test(modalSlice) && !/occupation\.label/.test(modalSlice)) {
  fail("the modal must show the real occupation, not a mockup figure");
}

if (!/prefs\.purge_enabled/.test(tsx)) {
  fail("the auto-purge switch must bind prefs.purge_enabled");
}
if (!/purge_days:\s*1/.test(tsx)) {
  fail("the 24 h segment must write purge_days: 1");
}
if (!/purge_days:\s*30/.test(tsx)) {
  fail("the 30 jours segment must write purge_days: 30");
}

if (/cmd\s*\/c/.test(tsx) || /explorer\.exe/i.test(tsx) || /child_process/.test(tsx)) {
  fail("Révéler must not interpolate a shell / cmd /c");
}
if (
  /Command::new/.test(purgeProd) ||
  /cmd\s*\/c/.test(purgeProd) ||
  /std::process/.test(purgeProd) ||
  /explorer\.exe/i.test(purgeProd)
) {
  fail("reveal_temp must not spawn a shell (cmd /c, explorer.exe, Command::new)");
}
if (!/reveal_item_in_dir/.test(purgeProd) && !/open_path/.test(purgeProd)) {
  fail("reveal_temp must call opener reveal_item_in_dir or open_path");
}
if (!/OpenerExt|\.opener\(\)/.test(purgeProd)) {
  fail("reveal_temp must use the opener plugin API (OpenerExt / opener())");
}

const revealFn = rustFnBody(purgeProd, "invoke_reveal_temp");
if (!revealFn) fail("purge.rs must declare fn invoke_reveal_temp");
if (!/reveal_item_in_dir/.test(revealFn) && !/open_path/.test(revealFn)) {
  fail("invoke_reveal_temp must call opener reveal_item_in_dir or open_path");
}

const purgeFn = rustFnBody(purgeProd, "invoke_purge_temp");
if (!purgeFn) fail("purge.rs must declare fn invoke_purge_temp");
if (/write_image_and_path/.test(purgeFn) || /write_file\s*\(/.test(purgeFn)) {
  fail("purge_temp must not write the clipboard");
}

if (!/LOCALAPPDATA/.test(winFiles) || !/NovaShot/.test(winFiles) || !/"temp"/.test(winFiles)) {
  fail("temp root must remain %LOCALAPPDATA%/NovaShot/temp (write_temp root)");
}

if (!/purge::tick/.test(libRs)) {
  fail("lib.rs setup must call purge::tick (declared auto-purge tick at launch)");
}
const beginBody = rustFnBody(session.split("#[cfg(test)]")[0], "begin");
if (!beginBody || !beginBody.includes("purge::tick")) {
  fail("session::begin must call purge::tick (declared auto-purge tick on every Alt+S)");
}

for (const rel of ["src/editor.tsx", "src/widget.tsx", "src/overlay.tsx", "src/App.tsx", "src/hintbar.tsx"]) {
  if (read(rel).includes("Purger le dossier temporaire") || read(rel).includes("t.settings.purgeTitle")) {
    fail(`${rel} must not open the purge modal — Purger maintenant is the only trigger`);
  }
}

if (!shows(L("settings.corner", "Coin d'apparition du widget", "Widget corner"))) {
  fail('src/settings.tsx must show the corner selector row "Coin d\'apparition du widget"');
}
if (!/className=\{[^}]*\bcrn\b/.test(tsx) && !/className=["'][^"']*\bcrn\b/.test(tsx)) {
  fail("the corner selector must be a figure (class crn), not a segment of four labels");
}
if (!/\.crn\b/.test(css)) {
  fail("src/settings.css must style the corner figure (.crn)");
}
for (const cls of [".tl", ".tr", ".bl", ".br"]) {
  if (!css.includes(cls)) {
    fail(`src/settings.css must place the ${cls} corner target on the figure`);
  }
}
if (!/\.crn\.dis\b/.test(css)) {
  fail("src/settings.css must disable the figure (.crn.dis) when the widget switch is OFF");
}

const formatAt = tsx.indexOf("{t.settings.groupFormat}");
const cornerAt = tsx.indexOf("{t.settings.corner}");
if (cornerAt < 0) fail('src/settings.tsx must show "Coin d\'apparition du widget"');
if (formatAt < 0 || cornerAt > formatAt) {
  fail("the corner selector lives in DESTINATION, immediately after the widget switch");
}
const destGrp = tsx.indexOf("{t.settings.groupDestination}");
if (destGrp < 0 || cornerAt < destGrp) {
  fail("the corner selector lives in the DESTINATION group, not a fifth group");
}
const cornerSlice = tsx.slice(cornerAt, formatAt);
if (/className=["'][^"']*\bseg\b/.test(cornerSlice)) {
  fail("the corner selector must not be a .seg of four labels");
}
if (!cornerSlice.includes(`<b>{${L("settings.bottomLeft", "Bas-gauche", "Bottom left")}}</b>`)) {
  fail("the corner row must name the default Bas-gauche");
}
if (!/\b16 px\b/.test(cornerSlice)) {
  fail("Windows product copy: 16 px margin (DS §07), not the macOS 24 px Dock");
}
// La phrase de la rangée se lit au catalogue, dans les deux langues : barre des tâches, jamais
// le Dock ni 24 px.
const cornerProse = [FR, EN].flatMap((T) => [
  T.settings.cornerHintBefore,
  T.settings.cornerHintMiddle,
  T.settings.cornerHintAfter,
]);
if (!FR.settings.cornerHintAfter.includes("barre des tâches") || !EN.settings.cornerHintAfter.includes("taskbar")) {
  fail("the corner row must place the widget above the barre des tâches / taskbar");
}
if (/\b24 px\b/.test(cornerSlice) || /\bDock\b/.test(cornerSlice) || cornerProse.some((s) => /\b24 px\b|\bDock\b/.test(s))) {
  fail("the product settings window is Windows: 16 px, barre des tâches, not 24 px Dock");
}

const CORNER_IDS = ["TopLeft", "TopRight", "BottomLeft", "BottomRight"];
for (const corner of CORNER_IDS) {
  if (!tsx.includes(corner)) {
    fail(`src/settings.tsx must designate ${corner}`);
  }
}
if (!/const PLACEHOLDER[\s\S]*?corner:\s*["']BottomLeft["']/.test(tsx)) {
  fail("the settings PLACEHOLDER default corner must be BottomLeft");
}

const cornerButtons = jsxButtons(cornerSlice);
if (cornerButtons.length !== 4) {
  fail(
    `the corner figure must designate exactly 4 corners (not a 5th pastille), got ${cornerButtons.length}`,
  );
}
for (const cls of ["tl", "tr", "bl", "br"]) {
  if (!cornerButtons.some((button) => new RegExp(`\\b${cls}\\b`).test(button.openTag))) {
    fail(`the figure must place a ${cls} target among the four buttons`);
  }
}
const cornerDisabled = tsx.match(/disabled=\{!prefs\.widget\}/g) ?? [];
if (cornerDisabled.length !== 4) {
  fail(
    `each of the four corner targets must be disabled={!prefs.widget}, got ${cornerDisabled.length}`,
  );
}
if (!/prefs\.widget \? ["']crn["'] : ["']crn dis["']/.test(tsx) && !/crn dis/.test(tsx)) {
  fail('the figure takes class "crn dis" when Afficher le widget is OFF');
}
if (!/prefs\.corner\s*===/.test(tsx)) {
  fail("the active pastille follows prefs.corner — it is not a fifth corner");
}

const capability = JSON.parse(read("src-tauri/capabilities/default.json"));
const windows = capability.windows;
if (!Array.isArray(windows)) fail("capabilities/default.json: windows must be an array");
if (!windows.includes("settings")) {
  fail('capabilities/default.json must list the "settings" window');
}
eq(windows.filter((w) => w === "settings").length, 1, 'exactly one "settings" capability entry');
for (const kept of ["main", "widget", "overlay-*", "editor-*"]) {
  if (!windows.includes(kept)) fail(`capabilities/default.json must keep ${kept}`);
}

const libCode = libRs.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/[^\n]*/g, "");
for (const command of [
  "open_settings",
  "close_settings",
  "prefs_snapshot",
  "prefs_defaults",
  "save_prefs",
  "pick_save_dir",
  "temp_occupation",
  "reveal_temp",
  "purge_temp",
]) {
  if (!libCode.includes(command)) {
    fail(`src-tauri/src/lib.rs must register ${command} in invoke_handler`);
  }
}
if (!/mod prefs;/.test(libRs)) fail("src-tauri/src/lib.rs must declare mod prefs");
if (!/mod settings;/.test(libRs)) fail("src-tauri/src/lib.rs must declare mod settings");
if (!/mod purge;/.test(libRs)) fail("src-tauri/src/lib.rs must declare mod purge");

if (!/fn\s+default_save_dir\s*\(/.test(prefsProd)) {
  fail("prefs.rs must expose default_save_dir(home)");
}
if (!/fn\s+after_capture\s*\(/.test(prefsProd)) {
  fail("prefs.rs must expose after_capture(prefs)");
}
if (!/impl\s+Default\s+for\s+Prefs/.test(prefsProd) && !/Prefs::default/.test(prefsProd)) {
  fail("Prefs::default() must be the unique constructor of product defaults");
}
if (!prefsProd.includes("Pictures") || !prefsProd.includes("NovaShot")) {
  fail("default save dir must be Pictures/NovaShot, not a macOS example path");
}
if (tsx.includes("~/Library") || tsx.includes("/Users/")) {
  fail("settings UI must not show a macOS example path");
}

const hotkeyProd = hotkey.split("#[cfg(test)]")[0];
if (!/pub (async )?fn set_hotkey/.test(hotkeyProd)) {
  fail("hotkey.rs must expose set_hotkey — Modifier… re-registers in Rust");
}
if (!hotkeyProd.includes("hotkey_status")) {
  fail("a conflict must surface through hotkey_status (Failed), never silently");
}

const sessionProd = session.split("#[cfg(test)]")[0];
if (!sessionProd.includes("after_capture")) {
  fail("session commit must read after_capture(prefs) so the two switches decide the teardown");
}
for (const name of ["commit_zone", "commit_window", "commit_fullscreen", "commit_resolved", "finish"]) {
  const start = sessionProd.indexOf(`fn ${name}`);
  if (start < 0) fail(`session.rs must declare fn ${name}`);
}
const scheduleBody = rustFnBody(sessionProd, "schedule_after_ipc");
if (!scheduleBody) fail("session.rs must declare fn schedule_after_ipc");
if (!scheduleBody.includes("raise_editor(&app, editor::EditorOpening::Automatic)")) {
  fail(
    "schedule_after_ipc must call raise_editor(&app, editor::EditorOpening::Automatic) — same helper as Annoter, not just if actions.open_editor",
  );
}

const invokeName = (src, name) =>
  (src.match(new RegExp(`invoke(<[^>]*>)?\\(\\s*["']${name}["']`, "g")) ?? []).length;
if (invokeName(tsx, "set_hotkey") < 1) {
  fail('Modifier… must invoke("set_hotkey") at least once');
}

// fix_settings_scroll_widget_sticky : une fenêtre plus petite que son contenu défile.
{
  // Tous les blocs `.ns-settings` (y compris sous @media) : le premier pose le défilement, aucun
  // ne le défait.
  const blocks = [...css.replace(/\/\*[\s\S]*?\*\//g, "").matchAll(/([^{}]+)\{([^{}]*)\}/g)]
    .filter((m) => m[1].split(",").some((s) => s.trim() === ".ns-settings"))
    .map((m) => m[2]);
  if (blocks.length === 0) fail("src/settings.css must declare a .ns-settings block");
  const block = blocks[0];
  if (!/(?:^|[;\s])height:\s*100vh/.test(block) || /min-height/.test(block)) {
    fail(".ns-settings must be bounded to the window: height: 100vh, not min-height");
  }
  if (!/overflow-y:\s*(auto|scroll)/.test(block)) {
    fail(".ns-settings must scroll vertically: overflow-y: auto");
  }
  for (const later of blocks.slice(1)) {
    if (/min-height|(?:^|[;\s])height\s*:|overflow(-y)?\s*:\s*(hidden|clip|visible)/.test(later)) {
      fail("a later .ns-settings block must not undo the bounded scroll container");
    }
  }
}

// Lot raccourci (2026-11-11) — enregistreur de raccourci (oracle : spec de la branche du lot,
// points 3, 6, 7, 8, 9 ; postmortem 2026-11-11-raccourci-rebind-sans-retour-arriere). Le modèle pur
// src/hotkeycombo.ts est transpilé par typescript (devDependency) puis exécuté : on juge
// des sorties, pas du texte. Tous les écarts sont listés avant d'échouer.
{
  const problems = [];
  const expect = (ok, msg) => {
    if (!ok) problems.push(msg);
  };
  if (!existsSync(join(root, "src/hotkeycombo.ts"))) fail("src/hotkeycombo.ts missing");
  const ts = (await import("typescript")).default;
  const js = ts.transpileModule(read("src/hotkeycombo.ts"), {
    compilerOptions: { module: ts.ModuleKind.ESNext, target: ts.ScriptTarget.ES2022 },
  }).outputText;
  const model = await import(`data:text/javascript;base64,${Buffer.from(js).toString("base64")}`);
  const ev = (key, code, mods = {}) => ({
    key,
    code,
    ctrlKey: false,
    altKey: false,
    shiftKey: false,
    metaKey: false,
    ...mods,
  });

  // Point 7 — la touche physique pour les chiffres (AZERTY), la lettre de la disposition
  // pour les lettres, Space nommé, Win = Super (global-hotkey 0.8 refuse « Meta »).
  const keyCases = [
    [ev("&", "Digit1", { altKey: true }), "Alt+1", "AZERTY Alt+& must be the physical key Alt+1"],
    [ev("é", "Digit2", { altKey: true }), "Alt+2", "AZERTY Alt+é must be the physical key Alt+2"],
    [ev("a", "KeyQ", { altKey: true }), "Alt+A", "an AZERTY letter keeps the layout letter"],
    [ev("S", "KeyS", { altKey: true, shiftKey: true }), "Alt+Shift+S", "Alt+Shift+S must be captured"],
    [ev(" ", "Space", { altKey: true }), "Alt+Space", "Space must be named Space, never a blank token"],
    [ev("x", "KeyX", { altKey: true, metaKey: true }), "Alt+Super+X", "the Windows key must be Super"],
    [ev("AltGraph", "AltRight", { ctrlKey: true, altKey: true }), null, "AltGr alone is not a combo yet"],
    [ev("Alt", "AltLeft", { altKey: true }), null, "a modifier alone is not a combo yet"],
  ];
  for (const [event, want, label] of keyCases) {
    const got = model.comboFromEvent(event);
    expect(got === want, `${label}: comboFromEvent gave ${JSON.stringify(got)}, want ${JSON.stringify(want)}`);
  }

  // Point 6 — les quatre règles de Rust (hotkey::judge_combo), dans le même ordre.
  const refusals = [
    ["", "empty"],
    ["Alt+", "empty"],
    ["Alt+Space", "contains_space"],
    ["Control+Alt+Space", "contains_space"],
    ["Control+Alt+S", "ctrl_alt"],
    ["S", "no_modifier"],
    ["Shift+S", "no_modifier"],
  ];
  for (const [combo, code] of refusals) {
    const got = model.comboRefusal(combo);
    expect(got === code, `comboRefusal(${JSON.stringify(combo)}) gave ${JSON.stringify(got)}, want "${code}"`);
  }
  for (const combo of ["Alt+S", "Alt+Shift+S", "Control+Shift+X", "Ctrl+F5", "Alt+1", "Super+Alt+1"]) {
    const got = model.comboRefusal(combo);
    expect(got === null, `comboRefusal(${JSON.stringify(combo)}) gave ${JSON.stringify(got)}, want null`);
  }

  // Point 3 — une phrase FR par code ; « déjà prise » nomme la tentative et l'ancien actif.
  // Les phrases viennent du catalogue : les attentes françaises ci-dessous sont inchangées et
  // jouées avec le catalogue français, puis les mêmes formes en anglais.
  expect(typeof model.refusalMessage === "function", "src/hotkeycombo.ts must export refusalMessage");
  if (typeof model.refusalMessage === "function") {
    const codes = ["empty", "contains_space", "ctrl_alt", "no_modifier", "taken"];
    const texts = codes.map((code) => model.refusalMessage(code, "Control+Shift+X", "Alt+S", FR));
    const textsEn = codes.map((code) => model.refusalMessage(code, "Control+Shift+X", "Alt+S", EN));
    expect(new Set(textsEn).size === codes.length, "each refusal code needs its own sentence (en)");
    const takenEn = textsEn[codes.indexOf("taken")] ?? "";
    for (const part of ["Ctrl+Shift+X", "already", "Alt+S", "stays active"]) {
      expect(takenEn.includes(part), `refusalMessage("taken", en) must say ${JSON.stringify(part)}: ${takenEn}`);
    }
    for (const [i, text] of textsEn.entries()) {
      expect(!/\b(Maj|Échap|reste)\b/.test(text), `refusalMessage("${codes[i]}", en) must be English: ${text}`);
    }
    for (const [i, text] of texts.entries()) {
      expect(typeof text === "string" && text.trim() !== "", `refusalMessage("${codes[i]}") is empty`);
    }
    expect(new Set(texts).size === codes.length, "each refusal code needs its own sentence");
    const taken = texts[codes.indexOf("taken")] ?? "";
    // Banc release du 2026-11-11 : « Alt+Shift+F9 » en anglais là où l'interface dit « Maj ».
    // Les phrases nomment les combinaisons avec comboLabel (oracle :
    // .claude/specs/fix_editor_tainted_canvas.md, points 9 et 10).
    for (const part of ["Ctrl+Maj+X", "déjà", "Alt+S", "reste actif"]) {
      expect(taken.includes(part), `refusalMessage("taken") must say ${JSON.stringify(part)}: ${taken}`);
    }
    const kept = codes.map((code) => model.refusalMessage(code, "Alt+Shift+F9", "Super+Shift+S", FR));
    for (const [i, text] of [...texts, ...kept].entries()) {
      expect(
        !/\b(Shift|Control|Super)\b/.test(text),
        `refusalMessage("${codes[i % codes.length]}") must name modifiers in French (Maj, Ctrl, Win): ${text}`,
      );
    }
    expect(
      kept[codes.indexOf("taken")].includes("Alt+Maj+F9") && kept[codes.indexOf("taken")].includes("Win+Maj+S reste actif"),
      `refusalMessage("taken") must name the attempt and the kept shortcut with comboLabel: ${kept[codes.indexOf("taken")]}`,
    );
  }
  expect(typeof model.comboLabel === "function", "src/hotkeycombo.ts must export comboLabel");
  if (typeof model.comboLabel === "function") {
    for (const [accelerator, label] of [
      ["Alt+Shift+F9", "Alt+Maj+F9"],
      ["Control+Shift+X", "Ctrl+Maj+X"],
      ["Ctrl+F5", "Ctrl+F5"],
      ["Super+Alt+1", "Win+Alt+1"],
      ["Alt+S", "Alt+S"],
      ["shift+s", "Maj+S"],
      ["Alt+Space", "Alt+Space"],
    ]) {
      const got = model.comboLabel(accelerator, FR);
      expect(got === label, `comboLabel(${JSON.stringify(accelerator)}) gave ${JSON.stringify(got)}, want ${JSON.stringify(label)}`);
    }
    for (const [accelerator, label] of [
      ["Alt+Shift+F9", "Alt+Shift+F9"],
      ["Control+Shift+X", "Ctrl+Shift+X"],
      ["Super+Alt+1", "Win+Alt+1"],
      ["shift+s", "Shift+S"],
    ]) {
      const got = model.comboLabel(accelerator, EN);
      expect(got === label, `comboLabel(${JSON.stringify(accelerator)}, en) gave ${JSON.stringify(got)}, want ${JSON.stringify(label)}`);
    }
  }
  expect(
    /<kbd className="on">\{comboLabel\(prefs\.combo \|\| "Alt\+S", t\)\}<\/kbd>/.test(tsx),
    'the shortcut chip of Réglages must show <kbd className="on">{comboLabel(prefs.combo || "Alt+S", t)}</kbd>',
  );
  {
    // Banc réel du 2026-11-11 : « S » seul refusé par « Maj seule ne suffit pas », alors que
    // rien n'a été frappé avec Maj. Le refus ne nomme Maj que si la tentative la contient.
    for (const [attempted, saysShift] of [
      ["S", false],
      ["F5", false],
      ["Shift+S", true],
      ["shift+s", true],
    ]) {
      const said = model.refusalMessage("no_modifier", attempted, "Alt+S", FR);
      expect(
        said.includes("Ctrl, Alt ou Win") && said.includes("Alt+S reste actif"),
        `refusalMessage("no_modifier", ${JSON.stringify(attempted)}) must ask for Ctrl, Alt ou Win: ${said}`,
      );
      expect(
        /\bMaj\b/.test(said) === saysShift,
        `refusalMessage("no_modifier", ${JSON.stringify(attempted)}) ${saysShift ? "must" : "must not"} name Maj: ${said}`,
      );
    }
  }

  // Points 3, 6, 8 — câblage dans Réglages (structure : le banc réel n'est pas joué).
  const modify = buttons.find((button) => button.text === "{t.settings.modify}");
  const modifyHandler = modify ? attrExpr(modify.openTag, "onClick") : null;
  expect(
    modifyHandler !== null && /^[A-Za-z_]\w*$/.test(modifyHandler ?? ""),
    "Modifier… onClick must be a named handler",
  );
  if (modifyHandler && /^[A-Za-z_]\w*$/.test(modifyHandler)) {
    expect(
      invokeNames(jsHandlerBody(tsx, modifyHandler)).includes("suspend_hotkey"),
      `Modifier… (${modifyHandler}) must invoke("suspend_hotkey") so Alt+S reaches the page`,
    );
  }
  const listenStart = tsx.indexOf("if (!listening) return;");
  const listenEnd = tsx.indexOf("}, [listening]);");
  const listenBody = listenStart >= 0 && listenEnd > listenStart ? tsx.slice(listenStart, listenEnd) : "";
  expect(listenBody !== "", "the listening effect must exist");
  expect(
    invokeNames(listenBody).includes("resume_hotkey"),
    'leaving the listening (Échap, refusal) must invoke("resume_hotkey")',
  );
  // Durci après mutation (T6 survivante : retirer resume() d'Échap laissait vert) — chaque
  // sortie de l'écoute qui n'envoie pas set_hotkey rend le raccourci par le helper resume.
  const branchOf = (anchor) => {
    const at = listenBody.indexOf(anchor);
    return at >= 0 ? listenBody.slice(at, listenBody.indexOf("return;", at)) : "";
  };
  expect(
    /const resume = [\s\S]*?invoke(?:<[^>]*>)?\(\s*["']resume_hotkey["']/.test(listenBody),
    'the listening effect must define resume() around invoke("resume_hotkey")',
  );
  expect(/\bresume\(/.test(branchOf('if (event.key === "Escape") {')), "Échap must call resume()");
  expect(/\bresume\(/.test(branchOf("if (refusal !== null) {")), "a page refusal must call resume()");
  const judged = listenBody.indexOf("comboRefusal(");
  const sent = listenBody.search(/invoke(?:<[^>]*>)?\(\s*["']set_hotkey["']/);
  expect(judged >= 0 && sent > judged, "the page must judge comboRefusal( before invoke(\"set_hotkey\")");
  expect(/refusalMessage\(/.test(listenBody), "a refusal must be shown with refusalMessage(");
  // La phrase est gardée en fonction du catalogue et relue dans la langue courante au rendu :
  // une Réglages ouverte qui change de langue la redit dans la nouvelle.
  expect(
    /const hotkeyText = hotkeyError \? hotkeyError\(t\) : null;/.test(tsx) &&
      /\{hotkeyText\s*&&\s*<p className="fail">\{hotkeyText\}<\/p>\}/.test(tsx),
    'Réglages must render the refusal as {hotkeyText && <p className="fail">{hotkeyText}</p>} (hotkeyError(t))',
  );
  // Point 9 : Terminé dit pourquoi save_prefs a échoué — la phrase du refus pour un code de
  // refus, l'erreur d'écriture sinon (jamais « la combinaison est refusée » pour un disque plein).
  expect(typeof model.saveFailureMessage === "function", "src/hotkeycombo.ts must export saveFailureMessage");
  if (typeof model.saveFailureMessage === "function" && typeof model.refusalMessage === "function") {
    for (const T of [FR, EN]) {
      for (const code of ["empty", "contains_space", "ctrl_alt", "no_modifier", "taken"]) {
        const said = model.saveFailureMessage(code, "Control+Shift+X", "Alt+S", T);
        expect(
          said === model.refusalMessage(code, "Control+Shift+X", "Alt+S", T),
          `saveFailureMessage("${code}") must be the refusal sentence, got ${JSON.stringify(said)}`,
        );
      }
      const disk = model.saveFailureMessage("Access is denied. (os error 5)", "Control+Shift+X", "Alt+S", T);
      expect(
        typeof disk === "string" && disk.includes("os error 5") && !disk.includes("Control+Shift+X"),
        `a write error must be shown as itself, never as a refused combination, got ${JSON.stringify(disk)}`,
      );
    }
  }
  expect(
    /setHotkeyError\(\s*\(\)\s*=>\s*\(tr: Strings\)\s*=>\s*saveFailureMessage\([^\n]{0,80}?,\s*tr\)/.test(jsHandlerBody(tsx, "onDone")),
    "Terminé must show why save_prefs failed with setHotkeyError(() => (tr: Strings) => saveFailureMessage(…, tr))",
  );

  // Contre-passe de revue — le câblage, pas seulement les fonctions.
  // Point 3 : la réponse de set_hotkey devient la phrase de Réglages (replyMessage exécuté).
  expect(typeof model.replyMessage === "function", "src/hotkeycombo.ts must export replyMessage");
  if (typeof model.replyMessage === "function" && typeof model.refusalMessage === "function") {
    for (const T of [FR, EN]) {
      const said = model.replyMessage({ combo: "Alt+S", refusal: "taken" }, "Control+Shift+X", T);
      expect(
        said === model.refusalMessage("taken", "Control+Shift+X", "Alt+S", T),
        `replyMessage of a "taken" reply must be the refusal sentence, got ${JSON.stringify(said)}`,
      );
      for (const refusal of [null, undefined]) {
        const quiet = model.replyMessage({ combo: "Control+Shift+X", refusal }, "Control+Shift+X", T);
        expect(quiet === null, `replyMessage of an accepted reply must be null, got ${JSON.stringify(quiet)}`);
      }
    }
  }
  const sentAt = listenBody.search(/invoke(?:<[^>]*>)?\(\s*["']set_hotkey["']/);
  const thenBody = sentAt >= 0 ? listenBody.slice(sentAt, listenBody.indexOf(".catch(", sentAt)) : "";
  expect(
    /setHotkeyError\(\s*\(\)\s*=>\s*\(tr: Strings\)\s*=>\s*replyMessage\(\s*snap\s*,\s*combo\s*,\s*tr\s*\)\s*\)/.test(thenBody),
    "the set_hotkey reply must reach Réglages as setHotkeyError(() => (tr: Strings) => replyMessage(snap, combo, tr))",
  );
  // Point 9 : un refus à l'Enregistrer affiche, puis sort AVANT close_settings.
  const done = jsHandlerBody(tsx, "onDone");
  expect(
    /catch\s*\(\s*\w+\s*\)\s*\{[\s\S]*?\breturn;\s*\}\s*await invoke\(\s*["']close_settings["']\s*\)/.test(done),
    "Terminé must return from its catch before invoke(\"close_settings\"): a refusal keeps Réglages open",
  );

  if (problems.length > 0) fail(`lot 2 shortcut recorder:\n  - ${problems.join("\n  - ")}`);
}

console.log("ok settings");
