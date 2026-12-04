// Lot 4.4 — pile des 10 + icône zone de notification.
// Oracle : .claude/specs/phase-4-reglages-pile.md § 4.4 · App §06 · DS §07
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

const tsxPath = join(root, "src/stack.tsx");
const cssPath = join(root, "src/stack.css");
const rsPath = join(root, "src-tauri/src/stack.rs");
const trayPath = join(root, "src-tauri/src/tray.rs");
if (!existsSync(tsxPath)) fail("src/stack.tsx missing");
if (!existsSync(cssPath)) fail("src/stack.css missing");
if (!existsSync(rsPath)) fail("src-tauri/src/stack.rs missing");
if (!existsSync(trayPath)) fail("src-tauri/src/tray.rs missing");

const tsx = read("src/stack.tsx");
const css = read("src/stack.css");
const rs = read("src-tauri/src/stack.rs");
const tray = read("src-tauri/src/tray.rs");
const prod = rs.split("#[cfg(test)]")[0];
const trayProd = tray.split("#[cfg(test)]")[0];
const main = read("src/main.tsx");
const libRs = read("src-tauri/src/lib.rs");
const app = read("src/App.tsx");
const session = read("src-tauri/src/session.rs");
const cargo = read("src-tauri/Cargo.toml");
const i18nRs = read("src-tauri/crates/novashot-core/src/i18n.rs");

// Libellés : le catalogue front (`src/i18n.ts`, sans import, transpilé seul) et le catalogue
// Rust (`novashot-core/src/i18n.rs`). Chaque libellé est asserté par sa valeur française —
// celle de la maquette — ET anglaise, puis le tsx doit rendre la clé.
const tsc = (await import("typescript")).default;
const catalogJs = tsc.transpileModule(read("src/i18n.ts"), {
  compilerOptions: { module: tsc.ModuleKind.ESNext, target: tsc.ScriptTarget.ES2020 },
}).outputText;
const { CATALOG } = await import(
  `data:text/javascript;base64,${Buffer.from(catalogJs).toString("base64")}`
);
const FR = CATALOG.fr;
const EN = CATALOG.en;
const label = (group, key, french, english) => {
  eq(FR[group][key], french, `catalogue fr.${group}.${key}`);
  eq(EN[group][key], english, `catalogue en.${group}.${key}`);
  return `t.${group}.${key}`;
};

if (!tsx.includes(`{${label("stack", "title", "Les 10 dernières", "Last 10")}}`)) {
  fail('src/stack.tsx must show the title "Les 10 dernières" ({t.stack.title})');
}
if (!prod.includes(".title(text(crate::prefs::current(app).language, Text::StackTitle))")) {
  fail('stack.rs must set the window title "Les 10 dernières" from the catalogue (Text::StackTitle, prefs language)');
}
if (!i18nRs.includes('StackTitle => "Les 10 dernières", "Last 10";')) {
  fail('the Rust catalogue must title the stack window "Les 10 dernières" / "Last 10"');
}

for (const fire of ["#ff5f57", "#febc2e", "#28c840"]) {
  if (tsx.includes(fire) || css.includes(fire) || prod.includes(fire)) {
    fail(`macOS traffic light ${fire} must not appear on the product stack window`);
  }
}

if (!prod.includes("decorations(true)")) {
  fail("stack window must use decorations(true) — native Windows chrome, DS §07");
}
if (prod.includes("decorations(false)")) {
  fail("stack window must not be frameless");
}
if (prod.includes("transparent(true)")) {
  fail("stack window must not be transparent");
}
if (!prod.includes('"stack"') && !prod.includes("`stack`")) {
  fail('stack.rs must use the stable label "stack"');
}
if (!/index\.html\?surface=stack/.test(prod)) {
  fail("stack.rs must load index.html?surface=stack");
}

if (!/from\s+["']\.\/stack\.css["']/.test(tsx) && !/import\s+["']\.\/stack\.css["']/.test(tsx)) {
  fail('src/stack.tsx must import "./stack.css"');
}
if (!/--ns-/.test(css)) {
  fail("src/stack.css must use --ns-* tokens");
}
if (!/--ns-panel|--ns-bg|--ns-surface/.test(css)) {
  fail("src/stack.css must paint with --ns-panel / --ns-bg / --ns-surface");
}

if (!/surface === ["']stack["']/.test(main)) {
  fail('src/main.tsx must route surface=stack');
}
if (!/from\s+["']\.\/stack["']/.test(main)) {
  fail('src/main.tsx must import the stack surface from "./stack"');
}
if (!/surface === ["']overlay["']/.test(main) || !/surface === ["']settings["']/.test(main)) {
  fail("src/main.tsx must keep overlay and settings routes");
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
if (/\bLes 10 dernières\b/.test(app) || /\bVider la pile\b/.test(app) || /\bt\.stack\./.test(app)) {
  fail("App.tsx must not become the stack window");
}

if (!tsx.includes(`{${label("stack", "emptyTitle", "Aucune capture pour l'instant", "No screenshots yet")}}`)) {
  fail('empty stack must say "Aucune capture pour l\'instant" ({t.stack.emptyTitle})');
}
if (!tsx.includes("Alt+S") && !tsx.includes("Alt") && !/kbd/.test(tsx)) {
  fail("empty stack must remind Alt+S — the only gesture to know");
}
if (!/--ns-disabled/.test(tsx) && !/--ns-disabled/.test(css)) {
  fail("empty stack mark must use --ns-disabled (a blank board is not an active state)");
}
for (const leak of ["assistant", "onboarding", "tutoriel", "wizard", "Bienvenue"]) {
  if (new RegExp(leak, "i").test(tsx)) {
    fail(`empty stack must not open an assistant (${leak})`);
  }
}

if (/type=["']search["']/.test(tsx) || /placeholder=["'][^"']*recherche/i.test(tsx)) {
  fail("the stack must not have a search field — that is a library");
}
if (/\bRechercher\b/.test(tsx) || /\bétiquette/i.test(tsx) || /\btags?\b/i.test(tsx)) {
  fail("the stack must not have search / tags — that is a library (v2)");
}
if (/\bTrier\b/.test(tsx) || /\bfiltre/i.test(tsx)) {
  fail("the stack must not have sort / filters — that is a library (v2)");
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
const emptyBtn = buttons.find((button) => /Supprimer/.test(button.text));
if (emptyBtn) {
  fail("no per-thumbnail delete button — what leaves the stack leaves by age");
}

const clearBtn = buttons.find(
  (button) => button.text === `{${label("stack", "clear", "Vider la pile", "Clear the stack")}}`,
);
if (!clearBtn) fail('src/stack.tsx must have a "Vider la pile" button');
eq(attrExpr(clearBtn.openTag, "onClick"), "onClear", "Vider la pile onClick must be onClear");
eq(
  invokeNames(jsHandlerBody(tsx, "onClear") ?? ""),
  ["stack_clear"],
  "Vider la pile must invoke stack_clear (view only)",
);

// Les trois actions au survol portent leur nom en aria-label, lu au catalogue.
const ariaOf = (key) => `aria-label={${key}}`;
const copyBtn = buttons.find((button) =>
  button.openTag.includes(ariaOf(label("common", "copy", "Copier", "Copy"))),
);
const annotateBtn = buttons.find((button) =>
  button.openTag.includes(ariaOf(label("common", "annotate", "Annoter", "Annotate"))),
);
const saveBtn = buttons.find((button) =>
  button.openTag.includes(ariaOf(label("common", "save", "Enregistrer", "Save"))),
);
if (!copyBtn) fail("hover actions must include Copier");
if (!annotateBtn) fail("hover actions must include Annoter");
if (!saveBtn) fail("hover actions must include Enregistrer");

if (!/invoke(?:<[^>]*>)?\(\s*["']stack_copy["']/.test(tsx)) {
  fail('Copier must invoke("stack_copy")');
}
if (!/invoke(?:<[^>]*>)?\(\s*["']stack_annotate["']/.test(tsx)) {
  fail('Annoter must invoke("stack_annotate") — open_editor on THIS capture');
}
if (!/invoke(?:<[^>]*>)?\(\s*["']stack_save["']/.test(tsx)) {
  fail('Enregistrer must invoke("stack_save")');
}
if (/invoke(?:<[^>]*>)?\(\s*["']open_editor["']/.test(tsx)) {
  fail("stack Annoter must not invoke open_editor (that is the widget's latest shot)");
}
if (/invoke(?:<[^>]*>)?\(\s*["']recopy["']/.test(tsx)) {
  fail("stack Copier must not invoke recopy (that is the widget's latest shot)");
}

if (!/<img\b/.test(tsx)) {
  fail("thumbnails must be <img> of the capture — plasma never touches captured content");
}
if (/filter:\s*|\bplasma\b/.test(css.match(/img[\s\S]{0,200}/)?.[0] ?? "")) {
  fail("the thumbnail <img> must not be tinted with plasma");
}
// Vignettes ≤ 480 px : la pile affiche la vignette faite au commit (URL data: du snapshot),
// jamais le fichier plein par le protocole d'assets.
if (/\bconvertFileSrc\b/.test(tsx)) {
  fail("src/stack.tsx must show the thumbnail of the snapshot, not load the full file (convertFileSrc)");
}
if (!/\bthumb\s*:\s*string\s*\|\s*null\b/.test(tsx)) {
  fail("src/stack.tsx StackItem must carry thumb: string | null (the thumbnail of stack_snapshot)");
}
if (!/<img\s+src=\{item\.thumb\}/.test(tsx)) {
  fail("src/stack.tsx thumbnails must be <img src={item.thumb}>");
}

if (!/invoke(?:<[^>]*>)?\(\s*["']stack_snapshot["']/.test(tsx)) {
  fail('the stack must load its items via invoke("stack_snapshot")');
}

const copyFn = rustFnBody(prod, "invoke_stack_copy");
if (!copyFn) fail("stack.rs must declare fn invoke_stack_copy");
if (!/\bcopy_entry\s*\(/.test(copyFn)) fail("stack_copy must copy through copy_entry");
if (/write_file\s*\(/.test(copyFn)) fail("stack_copy must not write HDROP");
const copyEntryFn = rustFnBody(prod, "copy_entry");
if (!copyEntryFn) fail("stack.rs must declare fn copy_entry");
if (!/recopy_image|write_image_and_path/.test(copyEntryFn)) {
  fail("stack_copy must recopy image+path (write_image_and_path)");
}
if (/write_file\s*\(/.test(copyEntryFn)) {
  fail("stack_copy must not write HDROP");
}

const annotateFn = rustFnBody(prod, "invoke_stack_annotate");
if (!annotateFn) fail("stack.rs must declare fn invoke_stack_annotate");
if (!/raise_editor_from|open_editor_from/.test(annotateFn)) {
  fail("stack_annotate must open the editor on THIS capture (raise_editor_from)");
}

const saveFn = rustFnBody(prod, "invoke_stack_save");
if (!saveFn) fail("stack.rs must declare fn invoke_stack_save");
if (!/\bsave::save_silent\b/.test(saveFn)) {
  fail("stack_save must write through save::save_silent (4.2 Enregistrer)");
}
for (const banned of ["fs::copy", "fs::write"]) {
  if (saveFn.includes(banned)) fail(`stack_save must write only through save::save_silent (${banned})`);
}
// Transitif : save_silent nomme le fichier par silent_save_path, sous prefs.save_dir.
const saveRs = read("src-tauri/src/save.rs").split("#[cfg(test)]")[0];
const saveSilent = rustFnBody(saveRs, "save_silent");
if (!saveSilent) fail("save.rs must declare fn save_silent");
for (const needed of ["silent_save_path", "prefs.save_dir", "prefs.filename_pattern", "write_new"]) {
  if (!saveSilent.includes(needed)) {
    fail(`save_silent must name the file from prefs.save_dir / motif (${needed})`);
  }
}
if (/\.save_file\s*\(/.test(saveFn) || /\.pick_file\s*\(/.test(saveFn)) {
  fail("stack Enregistrer is silent, not a dialog");
}

const clearFn = rustFnBody(prod, "invoke_stack_clear");
if (!clearFn) fail("stack.rs must declare fn invoke_stack_clear");
if (/remove_file|purge_all|purge_temp/.test(clearFn)) {
  fail("Vider la pile is the view only — files stay until purge");
}

const commitBody = rustFnBody(session.split("#[cfg(test)]")[0], "commit_resolved");
if (!commitBody) fail("session.rs must declare fn commit_resolved");
if (!/stack::push/.test(commitBody)) {
  fail("commit_resolved must push onto the stack (stack::push)");
}

const pushFn = rustFnBody(prod, "push");
if (!pushFn) fail("stack.rs must declare fn push");
if (!/push_stack\s*\(/.test(pushFn)) {
  fail("stack::push must go through push_stack (one ring, not a local copy)");
}
if (/take\s*\(\s*keep\s*\)|\.take\s*\(/.test(pushFn)) {
  fail("stack::push must not duplicate the ring locally (take(keep))");
}
for (const name of ["commit_zone", "commit_window", "commit_fullscreen", "commit_resolved", "finish"]) {
  const body = rustFnBody(session.split("#[cfg(test)]")[0], name);
  if (body && (/stack::open/.test(body) || /open_stack/.test(body))) {
    fail(`${name} must not open the stack window after a capture`);
  }
  if (body && (/settings::open/.test(body) || /open_settings/.test(body))) {
    fail(`${name} must not open settings after a capture`);
  }
}

if (!/tray-icon/.test(cargo)) {
  fail('src-tauri/Cargo.toml must enable the tauri "tray-icon" feature');
}

if (!/fn\s+install/.test(trayProd)) {
  fail("tray.rs must expose install() so setup can place the tray icon");
}
// Les trames de l'icône (variantes de thème, tailles, lisibilité, 0 plasma) sont gardées par
// check-icons.mjs — oracle .claude/specs/fix_tray_icon_and_menu.md.
if (!/include_bytes!\(["']\.\.\/icons\/tray-on-(dark|light)-\d+\.png["']\)/.test(trayProd)) {
  fail("tray.rs must include_bytes its own tray frames, not the app icon");
}
// Les libellés du menu sont des clés du catalogue Rust ; leurs valeurs s'y lisent par ligne.
for (const line of [
  'MenuSettings => "Réglages…", "Settings…";',
  'MenuStack => "Les 10 dernières", "Last 10";',
  'MenuQuit => "Quitter NovaShot", "Quit NovaShot";',
]) {
  if (!i18nRs.includes(line)) fail(`the Rust catalogue must carry the tray item ${line}`);
}
if (!trayProd.includes("Text::MenuSettings")) {
  fail("tray menu must contain Réglages (Text::MenuSettings)");
}
if (!trayProd.includes("Text::MenuStack")) {
  fail("tray menu must contain Les 10 dernières (Text::MenuStack)");
}
if (!/Menu::with_items|Menu::new/.test(trayProd)) {
  fail("tray click must build a menu, not a mixed window");
}
const reglagesAt = trayProd.indexOf("Text::MenuSettings");
const stackAt = trayProd.indexOf("Text::MenuStack");
if (reglagesAt < 0 || stackAt < 0 || reglagesAt > stackAt) {
  fail("tray menu order: Réglages then Les 10 dernières");
}
// Décision opérateur du 2026-11-11 (« on peut pas quitter ni rien faire d'autre… il faut
// corriger ça ») : le menu gagne « Quitter NovaShot », après les deux portes produit.
const quitAt = trayProd.indexOf("Text::MenuQuit");
if (quitAt < 0 || quitAt < stackAt) {
  fail("tray menu ends with Quitter NovaShot, after Les 10 dernières");
}
// Seul Quitter (fn quit_app) libère le raccourci ; masquer l'icône n'y touche jamais.
const quitFn = /\nfn quit_app[\s\S]*?\n\}\n/.exec(trayProd);
if (!quitFn) fail("tray.rs must route Quitter through fn quit_app");
const trayHide = trayProd.replace(quitFn[0], "\n");
for (const banned of ["unregister_all", "unregister(", "release_for_exit"]) {
  if (trayHide.includes(banned)) {
    fail(`hiding the tray must not ${banned} the Alt+S hotkey`);
  }
}
if (!/hotkey::install/.test(libRs)) {
  fail("lib.rs setup must still call hotkey::install — tray hide must not drop Alt+S");
}
if (!/tray::install/.test(libRs)) {
  fail("lib.rs setup must call tray::install");
}

const capability = JSON.parse(read("src-tauri/capabilities/default.json"));
const windows = capability.windows;
if (!Array.isArray(windows)) fail("capabilities/default.json: windows must be an array");
if (!windows.includes("stack")) {
  fail('capabilities/default.json must list the "stack" window');
}
eq(windows.filter((w) => w === "stack").length, 1, 'exactly one "stack" capability entry');
for (const kept of ["main", "widget", "overlay-*", "editor-*", "settings"]) {
  if (!windows.includes(kept)) fail(`capabilities/default.json must keep ${kept}`);
}

const libCode = libRs.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/[^\n]*/g, "");
for (const command of [
  "open_stack",
  "close_stack",
  "stack_snapshot",
  "stack_copy",
  "stack_annotate",
  "stack_save",
  "stack_clear",
]) {
  if (!libCode.includes(command)) {
    fail(`src-tauri/src/lib.rs must register ${command} in invoke_handler`);
  }
}
if (!/mod stack;/.test(libRs)) fail("src-tauri/src/lib.rs must declare mod stack");
if (!/mod tray;/.test(libRs)) fail("src-tauri/src/lib.rs must declare mod tray");

if (tsx.includes("#ff8a3d") || css.includes("#ff8a3d")) {
  fail("stack chrome is inks; plasma does not tint captured content");
}

console.log("ok stack");

