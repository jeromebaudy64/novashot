import { existsSync, readdirSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const fail = (msg) => {
  console.error(msg);
  process.exit(1);
};
const read = (p) => readFileSync(join(root, p), "utf8");

const tsxPath = join(root, "src/widget.tsx");
const cssPath = join(root, "src/widget.module.css");
if (!existsSync(tsxPath)) fail("src/widget.tsx missing");
if (!existsSync(cssPath)) fail("src/widget.module.css missing");

const tsx = read("src/widget.tsx");
const css = read("src/widget.module.css");

if (!/from\s+["']\.\/widget\.module\.css["']/.test(tsx)) {
  fail('src/widget.tsx must import CSS modules from "./widget.module.css"');
}

// Libellés : le catalogue (`src/i18n.ts`, sans import, transpilé seul). Chaque libellé du widget
// est asserté par sa valeur française — celle de la maquette — ET anglaise, et le tsx doit
// rendre sa clé.
const tsc = (await import("typescript")).default;
const catalogJs = tsc.transpileModule(read("src/i18n.ts"), {
  compilerOptions: { module: tsc.ModuleKind.ESNext, target: tsc.ScriptTarget.ES2020 },
}).outputText;
const { CATALOG } = await import(
  `data:text/javascript;base64,${Buffer.from(catalogJs).toString("base64")}`
);
const FR = CATALOG.fr;
const EN = CATALOG.en;
const WIDGET_LABELS = {
  Fermer: ["close", "Close"],
  Annoter: ["annotate", "Annotate"],
  Déplacer: ["move", "Move"],
  Copier: ["copy", "Copy"],
  Enregistrer: ["save", "Save"],
  Copié: ["copied", "Copied"],
};
const keyOf = (french) => {
  const [key, english] = WIDGET_LABELS[french];
  if (FR.common[key] !== french) fail(`catalogue fr.common.${key} must be "${french}", got ${JSON.stringify(FR.common[key])}`);
  if (EN.common[key] !== english) fail(`catalogue en.common.${key} must be "${english}", got ${JSON.stringify(EN.common[key])}`);
  return `t.common.${key}`;
};

for (const title of ["Fermer", "Annoter", "Déplacer"]) {
  if (!tsx.includes(`title={${keyOf(title)}}`)) {
    fail(`src/widget.tsx must expose corner action "${title}" (title={${keyOf(title)}})`);
  }
}

// Épingler retiré (décision opérateur du 2026-11-11) : depuis que le widget ne part plus sur un
// minuteur, l'épingle ne suspendait plus rien. Rien ne doit lui survivre dans src/ — motifs
// énumérés, balayés sur src/*.tsx, src/*.ts et src/*.css :
// « Épingl » / « Epingl » (tout libellé), `pinned`, `setPinned`, `IconPin`, `pinBtn`,
// `styles.pin`, l'emoji 📌, et en CSS les classes `.pin` et `.pinBtn`.
{
  const srcDir = join(root, "src");
  const banned = [
    [/[ÉE]pingl/i, "a label « Épingler »"],
    [/\bpinned\b/, "pinned state"],
    [/\bsetPinned\b/, "setPinned"],
    [/\bIconPin\b/, "IconPin"],
    [/\bpinBtn\b/, "the pinBtn class"],
    [/\bstyles\.pin\b/, "styles.pin"],
    [/📌/u, "the 📌 glyph"],
  ];
  for (const name of readdirSync(srcDir).filter((f) => /\.(tsx|ts|css)$/.test(f))) {
    const text = readFileSync(join(srcDir, name), "utf8");
    for (const [pattern, what] of banned) {
      if (pattern.test(text)) fail(`src/${name}: ${what} came back — the pin was withdrawn from the widget`);
    }
    if (name.endsWith(".css") && /\.pin(Btn)?\b/.test(text)) {
      fail(`src/${name}: a .pin / .pinBtn rule came back — the pin was withdrawn from the widget`);
    }
  }
}

// Les trois coins restants, dans la grammaire du widget (disque `.corner` + `.lift`) :
// Fermer en haut à gauche, Annoter en haut à droite, Déplacer en bas à droite.
{
  const corners = [];
  for (const m of tsx.matchAll(/<button\b[^>]*?className=\{`([^`]*)`\}[^>]*?title=\{t\.common\.(\w+)\}/gs)) {
    if (!/\$\{styles\.corner\}/.test(m[1])) continue;
    const at = m[1].match(/\$\{styles\.(tl|tr|bl|br)\}/);
    const name = FR.common[m[2]];
    if (!/\$\{styles\.lift\}/.test(m[1])) fail(`corner "${name}" must keep the lift disc (styles.lift)`);
    corners.push(`${at ? at[1] : "?"} ${name}`);
  }
  const want = ["tl Fermer", "tr Annoter", "br Déplacer"];
  if (JSON.stringify(corners) !== JSON.stringify(want)) {
    fail(`widget corners must be ${JSON.stringify(want)}\n  got ${JSON.stringify(corners)}`);
  }
}

// Vignettes ≤ 480 px : le widget affiche la vignette de widget_snapshot (URL data:), jamais le
// fichier plein par le protocole d'assets.
if (/\bconvertFileSrc\b/.test(tsx)) {
  fail("src/widget.tsx must show the thumbnail of widget_snapshot, not load the full file (convertFileSrc)");
}
if (!/\bthumb\s*:\s*string\s*\|\s*null\b/.test(tsx)) {
  fail("src/widget.tsx Snapshot must carry thumb: string | null (the thumbnail of widget_snapshot)");
}
if (!/setSrc\(\s*snap\.thumb\s*\)/.test(tsx)) {
  fail("src/widget.tsx reload must show snap.thumb (setSrc(snap.thumb))");
}
if (/t\.common\.annotate[\s\S]{0,400}\bdisabled\b|\bdisabled\b[\s\S]{0,400}t\.common\.annotate/.test(tsx)) {
  fail("src/widget.tsx Annoter must not be disabled");
}
if (!/invoke\(\s*["']open_editor["']/.test(tsx)) {
  fail('src/widget.tsx must invoke("open_editor")');
}
if ((tsx.match(/invoke\(\s*["']open_editor["']/g) || []).length !== 1) {
  fail(
    "src/widget.tsx must invoke(\"open_editor\") in exactly one place: Annoter click and Enter share that command",
  );
}
if (!/\bconst openEditor\b|\bfunction openEditor\b/.test(tsx)) {
  fail("src/widget.tsx must share one openEditor helper for Annoter click and Enter");
}
if (!/event\.key === ["']Enter["']/.test(tsx)) {
  fail("src/widget.tsx must open the editor on Enter");
}
if (!tsx.includes(`{${keyOf("Copier")}}`)) fail("src/widget.tsx must have Copier pill");
if (!tsx.includes(`{${keyOf("Enregistrer")}}`)) fail("src/widget.tsx must have Enregistrer pill");
if (!tsx.includes(`{${keyOf("Copié")}}`)) fail("src/widget.tsx must confirm Copié ✓");

if (!/--ns-lift\b/.test(css)) fail("widget.module.css must use --ns-lift");
if (!/--ns-corner-d\b/.test(css)) fail("widget.module.css must use --ns-corner-d");
if (!/--ns-corner-off\b/.test(css)) fail("widget.module.css must use --ns-corner-off");
if (!/256px/.test(css)) fail("widget.module.css frame must be 256px wide");
if (!/160px/.test(css)) fail("widget.module.css frame must be 160px tall");

const shotBlock = css.match(/\.shot\s*\{[^}]*\}/);
if (!shotBlock) fail("widget.module.css must declare .shot for the capture fill");
if (/--ns-plasma|#ff8a3d/i.test(shotBlock[0])) {
  fail("widget .shot (captured pixels) must not use plasma");
}
if (!/<img\b/.test(tsx)) fail("src/widget.tsx must render the capture as <img>");
if (/<img[^>]*--ns-plasma/.test(tsx) || /<img[^>]*#ff8a3d/i.test(tsx)) {
  fail("captured <img> must not be tinted with plasma");
}

if (!/invoke\(\s*["']close_widget["']/.test(tsx)) {
  fail('src/widget.tsx must invoke("close_widget") on Fermer');
}
if (!/invoke\(\s*["']recopy["']/.test(tsx)) {
  fail('src/widget.tsx must invoke("recopy") on Copier');
}
if (!/invoke\(\s*["']save_committed["']/.test(tsx)) {
  fail('src/widget.tsx must invoke("save_committed") on Enregistrer');
}
if (!/invoke\(\s*["']drag_committed["']/.test(tsx)) {
  fail('src/widget.tsx body must invoke("drag_committed") on mousedown');
}
if (!/\bstartDragging\b/.test(tsx)) {
  fail("src/widget.tsx move handle must call startDragging");
}
const moveAt = tsx.indexOf("const onMoveDown");
if (moveAt < 0) fail("src/widget.tsx must declare onMoveDown for the move handle");
const frameAt = tsx.indexOf("const frameClass", moveAt);
const moveSlice = tsx.slice(moveAt, frameAt < 0 ? moveAt + 500 : frameAt);
if (!/startDragging/.test(moveSlice)) {
  fail("onMoveDown must call startDragging");
}
if (/save_prefs|prefs\.corner|\.corner\s*=/.test(moveSlice)) {
  fail("startDragging must not write the widget corner — the next widget reseats at the prefs corner");
}
if (/invoke\s*\(/.test(moveSlice)) {
  fail("startDragging must not invoke a command (it must not persist the corner)");
}
// fix_settings_scroll_widget_sticky : le widget ne part que sur un geste (Fermer, Échap,
// Annoter / ⏎, nouvel Alt+S) — jamais sur un minuteur.
if (/\b(setTimeout|setInterval|requestAnimationFrame)\b|\b5000\b/.test(tsx)) {
  fail("src/widget.tsx must not auto-hide the widget on a timer");
}

// fix_settings_scroll_widget_sticky : un seul bundle sert toutes les surfaces (main.tsx importe
// overlay, widget, éditeur, Réglages, pile). Une règle html/body/#root non bornée à sa surface
// fuit partout — `overflow: hidden` du widget coupait le défilement de Réglages.
{
  const mainTsx = readFileSync(join(root, "src/main.tsx"), "utf8");
  if (!/document\.documentElement\.dataset\.surface\s*=/.test(mainTsx)) {
    fail("src/main.tsx must tag <html> with data-surface so page-level CSS can scope to its surface");
  }
  const srcDir = join(root, "src");
  for (const name of readdirSync(srcDir).filter((f) => f.endsWith(".css"))) {
    const sheet = readFileSync(join(srcDir, name), "utf8")
      .replace(/\r\n/g, "\n")
      .replace(/\/\*[\s\S]*?\*\//g, "");
    // Blocs les plus internes seulement (`[^{}]*`) : une règle imbriquée dans @media / @supports
    // est jugée sur son propre sélecteur, pas absorbée sous celui de l'at-rule.
    // Bornes déclarées (balayées par mutation, 2026-11-11) : sélecteurs html, body, #root, :root,
    // * en tête ; propriétés overflow, overflow-x, overflow-y ; valeurs hidden, clip ; borne =
    // sélecteur qui COMMENCE par html[data-surface=…] hors :not() ; commentaires retirés, forme à deux
    // valeurs (`overflow: auto hidden`) comprise. Hors borne : :is() / :where(), feuilles hors
    // src/*.css, style inline, CSS-in-JS.
    for (const m of sheet.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
      const selectors = m[1].split(",").map((s) => s.trim()).filter(Boolean);
      if (!/overflow(-[xy])?\s*:[^;]*\b(hidden|clip)\b/.test(m[2])) continue;
      for (const sel of selectors) {
        const bare = sel.replace(/:global\(([^)]*)\)/g, "$1").trim();
        const page =
          /(^|\s)(html|body|#root)(?![\w-])/.test(bare) || /^(:root(?![\w-])|\*)/.test(bare);
        const scoped = /^html\[data-surface=/.test(bare) && !/:not\(/.test(bare);
        if (page && !scoped) {
          fail(`src/${name}: "${sel}" hides overflow on the page for every surface — scope it with [data-surface=…]`);
        }
      }
    }
  }
}

// Échecs dits à l'écran : une table (src/failures.ts), lue PAR VALEUR, et chaque geste qui
// copie (widget, éditeur, pile) ou purge (Réglages) rattrape son rejet pour l'afficher.
{
  const failuresPath = join(root, "src/failures.ts");
  if (!existsSync(failuresPath)) fail("src/failures.ts missing");
  const ts = (await import("typescript")).default;
  const js = ts.transpileModule(read("src/failures.ts"), {
    compilerOptions: { module: ts.ModuleKind.ESNext, target: ts.ScriptTarget.ES2022 },
  }).outputText;
  const model = await import(`data:text/javascript;base64,${Buffer.from(js).toString("base64")}`);

  // Table : deux codes, deux textes ; toute autre raison → texte générique. Une vue garde le
  // CODE (failureCode) et le rend dans la langue courante (copyFailureText(code, t)) : la
  // chaîne entière est balayée, dans les deux langues.
  const textCases = [
    ["write_failed", "Écriture impossible", "Couldn't write the file"],
    ["clipboard_refused", "Copie impossible", "Couldn't copy"],
    ["write failed", "Action impossible", "Action failed"],
    ["unknown stack item", "Action impossible", "Action failed"],
    [undefined, "Action impossible", "Action failed"],
    [{ code: "clipboard_refused" }, "Action impossible", "Action failed"],
    ["toString", "Action impossible", "Action failed"],
    ["", "Action impossible", "Action failed"],
  ];
  for (const [reason, fr, en] of textCases) {
    for (const [T, want] of [[FR, fr], [EN, en]]) {
      const got = model.copyFailureText(model.failureCode(reason), T);
      if (got !== want) fail(`copyFailureText(failureCode(${JSON.stringify(reason)})) = ${JSON.stringify(got)}, want ${JSON.stringify(want)}`);
    }
  }
  const purgeCases = [
    [0, null, null],
    [1, "1 fichier n'a pas pu être supprimé.", "1 file couldn't be deleted."],
    [2, "2 fichiers n'ont pas pu être supprimés.", "2 files couldn't be deleted."],
    [7, "7 fichiers n'ont pas pu être supprimés.", "7 files couldn't be deleted."],
  ];
  for (const [failed, fr, en] of purgeCases) {
    for (const [T, want] of [[FR, fr], [EN, en]]) {
      const got = model.purgeFailureText(failed, T);
      if (got !== want) fail(`purgeFailureText(${failed}) = ${JSON.stringify(got)}, want ${JSON.stringify(want)}`);
    }
  }
  if (FR.failures.purgeRefused !== "La purge n'a pas pu se faire.") {
    fail(`fr.failures.purgeRefused = ${JSON.stringify(FR.failures.purgeRefused)}`);
  }
  if (EN.failures.purgeRefused !== "The purge couldn't run.") {
    fail(`en.failures.purgeRefused = ${JSON.stringify(EN.failures.purgeRefused)}`);
  }

  // Garde croisée : les clés de la table sont exactement les codes Rust de CopyFailure::code.
  const orchestrate = read("src-tauri/crates/novashot-core/src/orchestrate.rs").replace(/\r\n/g, "\n");
  const codeFn = orchestrate.match(/pub fn code\(self\) -> &'static str \{([\s\S]*?)\n {4}\}/);
  if (!codeFn) fail("orchestrate.rs must declare CopyFailure::code");
  const rustCodes = [...codeFn[1].matchAll(/=> "([a-z_]+)"/g)].map((m) => m[1]).sort();
  const tsCodes = Object.keys(model.COPY_FAILURES).sort();
  if (rustCodes.length !== 2 || JSON.stringify(rustCodes) !== JSON.stringify(tsCodes)) {
    fail(`failure codes differ: Rust ${JSON.stringify(rustCodes)} vs failures.ts ${JSON.stringify(tsCodes)}`);
  }

  // Câblage : chaque geste rattrape le rejet et en garde le CODE (failureCode) ; la vue le rend
  // par copyFailureText(failure, t), dans la langue courante. Les deux moitiés sont gardées :
  // le geste par fenêtre ancrée, le rendu par l'appel exact.
  const strip = (src) => src.replace(/\r\n/g, "\n").replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "");
  const after = (src, anchor, span = 400) => {
    const at = src.indexOf(anchor);
    return at < 0 ? "" : src.slice(at, at + span);
  };
  const keepsCode = /failureCode\(/;
  const rendersText = (src, rel) => {
    if (!/\{copyFailureText\(failure, t\)\}/.test(src)) {
      fail(`${rel} must render the kept failure in the current language: {copyFailureText(failure, t)}`);
    }
  };
  const widget = strip(tsx);
  if (!/from\s+["']\.\/failures["']/.test(widget)) fail("src/widget.tsx must import ./failures");
  rendersText(widget, "src/widget.tsx");
  const recopy = after(widget, 'invoke("recopy")');
  if (!/\.catch\(/.test(recopy) || !keepsCode.test(recopy)) {
    fail('widget Copier must catch invoke("recopy") and keep its failureCode');
  }
  // Un succès suivant efface le texte : « Copié ✓ » (widget, éditeur), le pied (pile).
  const clearsOnSuccess = /\.then\(\s*\(\)\s*=>\s*setFailure\(\s*null\s*\)\s*\)/;
  if (!clearsOnSuccess.test(recopy)) {
    fail('widget Copier must clear the failure text when invoke("recopy") succeeds');
  }
  const reload = after(widget, 'invoke<Snapshot>("widget_snapshot")');
  if (!/failureCode\(snap\.failure\)/.test(reload)) {
    fail("the widget must show the failure of the capture (failureCode(snap.failure))");
  }

  const editor = strip(read("src/editor.tsx"));
  if (!/from\s+["']\.\/failures["']/.test(editor)) fail("src/editor.tsx must import ./failures");
  rendersText(editor, "src/editor.tsx");
  for (const [fn, cmd] of [
    ["const copyAnnotated", "copy_annotated"],
    ["const finishEditor", "finish_editor"],
  ]) {
    const body = after(editor, fn, 500);
    if (!body.includes(`invoke("${cmd}"`) || !/catch\s*\(/.test(body) || !keepsCode.test(body)) {
      fail(`editor ${cmd} must catch its rejection and keep its failureCode`);
    }
  }
  const copyAnnotated = after(editor, "const copyAnnotated", 500);
  const copied = copyAnnotated.slice(
    copyAnnotated.indexOf('invoke("copy_annotated"'),
    copyAnnotated.search(/catch\s*\(/),
  );
  if (!/setFailure\(\s*null\s*\)/.test(copied)) {
    fail('editor Copier must clear the failure text when invoke("copy_annotated") succeeds');
  }

  // Un export impossible n'est jamais muet (banc release du 2026-11-11 : canvas contaminé, toBlob
  // lève, aucun texte). Oracle : .claude/specs/fix_editor_tainted_canvas.md, points 6 à 8. Tous
  // les écarts sont listés avant d'échouer.
  const missing = [];
  const miss = (msg) => missing.push(msg);
  const hasExport = typeof model.exportPng === "function";
  if (!hasExport) miss("src/failures.ts must export exportPng(rasterize)");
  const png = new Uint8Array([137, 80, 78, 71]);
  const exportCases = [
    ["rasterize rejects (tainted canvas)", async () => { throw new Error("Tainted canvases may not be exported."); }, model.GENERIC_FAILURE],
    ["rasterize throws synchronously", () => { throw new Error("SecurityError"); }, model.GENERIC_FAILURE],
    ["rasterize gives 0 byte", async () => new Uint8Array(), model.GENERIC_FAILURE],
    ["rasterize gives a PNG", async () => png, png],
  ];
  for (const [label, rasterize, want] of hasExport ? exportCases : []) {
    let got;
    try {
      got = await model.exportPng(rasterize);
    } catch (err) {
      miss(`exportPng must never throw (${label}): ${err}`);
    }
    if (got !== want) miss(`exportPng: ${label} gave ${got instanceof Uint8Array ? `${got.length} bytes` : JSON.stringify(got)}`);
  }
  // GENERIC_FAILURE est un marqueur, rendu « Action impossible » / « Action failed ».
  for (const [T, want] of [[FR, "Action impossible"], [EN, "Action failed"]]) {
    const got = model.copyFailureText(model.GENERIC_FAILURE, T);
    if (got !== want) miss(`copyFailureText(GENERIC_FAILURE) = ${JSON.stringify(got)}, want ${JSON.stringify(want)}`);
  }

  // Corps d'une fonction fléchée `const name = … => { … };`, accolades équilibrées : une fenêtre
  // de N caractères déborderait sur la fonction suivante (et lirait son catch).
  const arrowBody = (src, name) => {
    const at = src.search(new RegExp(`\\bconst ${name}\\s*=`));
    if (at < 0) return "";
    const open = src.indexOf("{", src.indexOf("=>", at));
    let depth = 0;
    for (let i = open; i < src.length; i += 1) {
      if (src[i] === "{") depth += 1;
      else if (src[i] === "}" && --depth === 0) return src.slice(at, i + 1);
    }
    return "";
  };
  const payload = arrowBody(editor, "pngPayload");
  if (!/exportPng\(\s*\(\)\s*=>\s*rasterizeAnnotated\(/.test(payload) || !/setFailure\(/.test(payload)) {
    miss("editor pngPayload must rasterize through exportPng(() => rasterizeAnnotated(…)) and show its failure with setFailure");
  }
  // Durci après revue : l'échec affiché rend `null`, et chaque geste teste ce résultat AVANT son
  // invoke — sinon le texte s'affiche et la commande part quand même.
  if (!/typeof png === "string"\)\s*\{[^}]*setFailure\(png\);[^}]*return null;\s*\}/.test(payload)) {
    miss("editor pngPayload must return null after setFailure(png): a failed export sends no command");
  }
  for (const [fn, cmd] of [
    ["copyAnnotated", "copy_annotated"],
    ["saveAnnotated", "save_annotated"],
    ["saveSilent", "save_annotated_silent"],
    ["finishEditor", "finish_editor"],
  ]) {
    const body = arrowBody(editor, fn);
    const got = body.search(/const png = await pngPayload\(\);\s*if \(!png\) return;/);
    const sent = body.indexOf(`invoke("${cmd}"`);
    if (got < 0 || sent < 0 || got > sent) {
      miss(`editor ${fn} must return on a null pngPayload() before invoke("${cmd}")`);
    }
  }
  if (!/const png = await pngPayload\(\);\s*if \(png\) await invoke\("drag_annotated"/.test(arrowBody(editor, "onDragAnnotated"))) {
    miss('editor Glisser must invoke("drag_annotated") only when pngPayload() gave a PNG');
  }
  const outside = editor.replace(payload, "").replace(/function rasterizeAnnotated\(/, "");
  if (/\brasterizeAnnotated\(/.test(outside)) {
    miss("editor: rasterizeAnnotated( is called outside pngPayload — that export would be mute on failure");
  }
  for (const [fn, cmd] of [
    ["saveAnnotated", "save_annotated"],
    ["saveSilent", "save_annotated_silent"],
    ["onDragAnnotated", "drag_annotated"],
  ]) {
    const body = arrowBody(editor, fn);
    if (!body.includes(`invoke("${cmd}"`) || !/catch\s*\(/.test(body) || !keepsCode.test(body)) {
      miss(`editor ${cmd} must catch its rejection and keep its failureCode`);
    }
  }
  for (const fn of ["saveAnnotated", "saveSilent"]) {
    const body = arrowBody(editor, fn);
    const ok = body.slice(body.indexOf("invoke("), body.search(/catch\s*\(/));
    if (!/setFailure\(\s*null\s*\)/.test(ok)) miss(`editor ${fn} must clear the failure text when it succeeds`);
  }
  const pointerUp = arrowBody(editor, "onPointerUp");
  if (
    !/try\s*\{[^}]*\bblurPatch\(/.test(pointerUp) ||
    !/catch\s*(\(\w*\))?\s*\{[^}]*setFailure\(\s*GENERIC_FAILURE\s*\)/.test(pointerUp)
  ) {
    miss("editor: a blur whose pixels cannot be read must show GENERIC_FAILURE (try { blurPatch(…) } catch { setFailure(GENERIC_FAILURE) })");
  }
  if (missing.length > 0) fail(`export failures:\n  - ${missing.join("\n  - ")}`);

  const stack = strip(read("src/stack.tsx"));
  if (!/from\s+["']\.\/failures["']/.test(stack)) fail("src/stack.tsx must import ./failures");
  rendersText(stack, "src/stack.tsx");
  const stackCopy = after(stack, 'invoke("stack_copy"');
  if (!/\.catch\(/.test(stackCopy) || !keepsCode.test(stackCopy)) {
    fail('pile Copier must catch invoke("stack_copy") and keep its failureCode');
  }
  if (!clearsOnSuccess.test(stackCopy)) {
    fail('pile Copier must clear the failure text when invoke("stack_copy") succeeds');
  }

  const settings = strip(read("src/settings.tsx"));
  const purge = after(settings, "const onConfirmPurge", 600);
  if (!/purgeFailureText\(\s*next\.failed,\s*tr\s*\)/.test(purge)) {
    fail("Purger maintenant must show purgeFailureText(next.failed, tr)");
  }
  if (!/catch/.test(purge) || !/tr\.failures\.purgeRefused/.test(purge)) {
    fail("Purger maintenant must catch its rejection and show the refused purge (tr.failures.purgeRefused)");
  }
  // La note est gardée en fonction du catalogue, et relue dans la langue courante au rendu.
  if (!/const purgeText = purgeNote \? purgeNote\(t\) : null;/.test(settings)) {
    fail("Réglages must render the purge note in the current language (purgeNote(t))");
  }
}

console.log("ok widget");
