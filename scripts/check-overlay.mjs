// Lot 2.1 — un overlay par moniteur : capability énumérée, câblage front, N gels avant affichage.
// Oracle : .claude/specs/phase-2-modes-multi-ecrans.md § 2.1
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const fail = (msg) => {
  console.error(msg);
  process.exit(1);
};
const read = (p) => readFileSync(join(root, p), "utf8").replace(/\r\n/g, "\n");

const overlayRs = read("src-tauri/src/overlay.rs");
const prod = overlayRs.split("#[cfg(test)]")[0];
const sessionRs = read("src-tauri/src/session.rs");
const sessionProd = sessionRs.split("#[cfg(test)]")[0];
const libRs = read("src-tauri/src/lib.rs");
const tsx = read("src/overlay.tsx");

// 1. La capability couvre les overlays par MOTIF, sans borne haute (glob prouvé au runtime
//    le 2026-08-23 : contrôle négatif refusé, contrôle positif accepté depuis overlay-1 et -2).
const capability = JSON.parse(read("src-tauri/capabilities/default.json"));
const windows = capability.windows;
if (!Array.isArray(windows)) fail("capabilities/default.json: windows must be an array");
const overlayEntries = windows.filter((w) => w === "overlay" || w.startsWith("overlay-"));
if (overlayEntries.length !== 1) {
  fail(
    `capabilities/default.json must carry exactly one overlay entry (the glob), got ${JSON.stringify(overlayEntries)}`,
  );
}
if (overlayEntries[0] !== "overlay-*") {
  fail(
    `capabilities/default.json must cover overlays by the pattern "overlay-*", got "${overlayEntries[0]}": an uncovered overlay has its plugin invokes refused in silence`,
  );
}
for (const kept of ["main", "widget"]) {
  if (!windows.includes(kept)) fail(`capabilities/default.json must keep ${kept}`);
}

// Aucune borne haute sur le nombre d'overlays : un moniteur ne se perd pas en silence.
if (/MAX_OVERLAYS/.test(prod) || /bounded_count/.test(prod)) {
  fail("src-tauri/src/overlay.rs must not cap the overlay count: the glob covers every index");
}
// Corps exact de la fonction, accolades appariées : chercher « après le nom » laisserait
// passer une troncature écrite plus haut dans le fichier.
const fnBody = (src, name) => {
  const start = src.indexOf(`fn ${name}`);
  if (start < 0) fail(`session.rs must declare fn ${name}`);
  const open = src.indexOf("{", start);
  let depth = 0;
  for (let i = open; i < src.length; i += 1) {
    if (src[i] === "{") depth += 1;
    else if (src[i] === "}") {
      depth -= 1;
      if (depth === 0) return src.slice(start, i + 1);
    }
  }
  fail(`session.rs: fn ${name} is unclosed`);
};

// La transformation vit dans `placements_of`, assertée par valeur à N = 12 côté Rust.
// Ce qui suit est une liste noire résiduelle : elle attrape les écritures déjà rencontrées
// en campagne, elle ne ferme aucune classe.
const placementsBody = fnBody(sessionProd, "monitor_placements");
// Assertion POSITIVE sur la forme d'appel : la liste entiere, telle quelle. Une tranche,
// un `split_at`, un `chunks` ou un `drain` changent tous ce texte.
if (!placementsBody.includes("placements_of(&listed)")) {
  fail(
    "session.rs monitor_placements must hand the whole list to placements_of, unsliced",
  );
}
// `listed` est lie une seule fois, par l'appel OS : un rebinding est la facon dont une
// troncature se cache pendant que la forme d'appel reste intacte.
const bindings = (placementsBody.match(/let listed/g) ?? []).length;
if (bindings !== 1) {
  fail(
    `session.rs monitor_placements must bind \`listed\` exactly once, got ${bindings}`,
  );
}
for (const forbidden of [
  ".iter(",
  ".into_iter(",
  ".filter(",
  ".take(",
  ".skip(",
  ".truncate(",
  ".map(",
  ".chunks(",
  "[..",
  "for ",
  "while ",
]) {
  if (placementsBody.includes(forbidden)) {
    fail(
      `session.rs monitor_placements must not reshape the monitor list: found ${forbidden}`,
    );
  }
}

// 2. Une fenêtre par moniteur, placée en px physiques. Jamais le fullscreen Tauri.
const labelFn = /fn\s+overlay_label\s*\(/.test(prod);
if (!labelFn) fail("src-tauri/src/overlay.rs must expose overlay_label(k)");
if (/OVERLAY_LABEL\s*:\s*&str\s*=\s*"overlay"/.test(prod)) {
  fail("the constant overlay label is gone: labels are overlay-<k>");
}
for (const needed of ["fn open_all", "fn hide_all", "PhysicalPosition", "PhysicalSize"]) {
  if (!prod.includes(needed)) fail(`src-tauri/src/overlay.rs must contain ${needed}`);
}
if (/fullscreen/i.test(prod)) {
  fail("spec 2.1 forbids Tauri fullscreen: overlays are sized from physical monitor bounds");
}
if (prod.includes(".destroy()")) {
  fail("overlays are hidden, never destroyed (PR #12 deadlock)");
}

// 3. Les N gels précèdent le premier affichage, et chaque overlay reçoit SON image.
if (!sessionProd.includes("freeze_all_then_show")) {
  fail("session.rs must freeze every monitor before showing any overlay");
}
if (/\bfreeze_screen\s*\(/.test(sessionProd)) {
  fail("session.rs still freezes a single monitor (phase 1 path)");
}
// Le gel est servi overlay par overlay (`emit_to`), et le front doit écouter EXACTEMENT le
// sujet que Rust émet — égalité des deux littéraux, pas une ressemblance. La rédaction
// d'origine (lot 2.1) cherchait la sous-chaîne « overlay-frozen » côté front : un
// `overlay-frozen-noop` la satisfaisait, et l'overlay réutilisé n'aurait jamais rechargé son
// image. Même faiblesse que la mutation M34 du lot 2.2, corrigée ici par le même remède.
const frozenEmit = sessionProd.match(/emit_to\(\s*[\s\S]{0,120}?,\s*"([a-z0-9-]+)"/);
if (!frozenEmit) {
  fail(
    'session.rs must emit the freeze to each overlay by label: app.emit_to(<label>, "<topic>", payload)',
  );
}
const frozenTopic = frozenEmit[1];
if (!new RegExp(`listen(<[^>]*>)?\\(\\s*["']${frozenTopic}["']`).test(tsx)) {
  fail(
    `src/overlay.tsx must listen to exactly "${frozenTopic}", the topic session.rs emits: a reused overlay reloads its freeze through it`,
  );
}

// Le signal ne PORTE pas l'aperçu : chaque overlay tire le sien par `overlay_snapshot`, qui
// résout par l'étiquette de la fenêtre appelante. Mesuré au banc CDP du 2026-08-24 : la charge
// utile reçue par la page étiquetée `overlay-0` était celle d'`overlay-2` (rang 3 peint, rang 1
// rendu par `overlay_snapshot` sur la MÊME page). Un aperçu qui voyage peut se tromper de
// fenêtre ; un aperçu qu'on tire, non. Le mécanisme de livraison de Tauri n'a PAS été
// diagnostiqué — il est rendu sans effet.
if (!/emit_to\(\s*[\s\S]{0,120}?,\s*"[a-z0-9-]+",\s*\(\),?\s*\)/.test(sessionProd)) {
  fail(
    'session.rs must emit the freeze as a SIGNAL: app.emit_to(<label>, "<topic>", ()) — a payload that travels can land on the wrong window',
  );
}
const pullFn = tsx.match(/const pull = \(\) => \{[\s\S]*?\n {4}\};/);
if (!pullFn) {
  fail("src/overlay.tsx must declare `const pull = () => { ... };` that fetches its own freeze");
}
if (!/invoke(<[^>]*>)?\(\s*["']overlay_snapshot["']/.test(pullFn[0])) {
  fail("src/overlay.tsx: pull() must invoke overlay_snapshot, which resolves by window label");
}
const frozenListen = tsx.match(
  new RegExp(`listen\\((?:<[^>]*>)?\\s*["']${frozenTopic}["']\\s*,\\s*([A-Za-z_$][\\w$]*)\\s*\\)`),
);
if (!frozenListen) {
  fail(
    `src/overlay.tsx: listen("${frozenTopic}", ...) must take a bare callback, never an inline handler that reads event.payload`,
  );
}
if (frozenListen[1] !== "pull") {
  fail(
    `src/overlay.tsx: the ${frozenTopic} listener must be pull, got ${frozenListen[1]} — the overlay must not trust what the event carries`,
  );
}
// Le gel n'écrit plus aucun PNG : la fin de session libère ses tampons (Rust et moteur).
if (!sessionProd.includes("fn release_freeze")) {
  fail("session.rs must release the buffers of the freeze (fn release_freeze)");
}

// 4. Le front travaille en coordonnées virtuelles et déclare son moniteur d'origine.
if (!/from\s+["']\.\/select["']/.test(tsx)) fail('src/overlay.tsx must import from "./select"');
for (const symbol of ["toVirtual", "intersectLocal"]) {
  if (!new RegExp(`\\b${symbol}\\b`).test(tsx)) {
    fail(`src/overlay.tsx must call ${symbol} (virtual desktop referential)`);
  }
}
// `invoke<T>("cmd")` : le générique TypeScript est optionnel dans la forme attendue.
const invokes = (name) => new RegExp(`invoke(<[^>]*>)?\\(\\s*["']${name}["']`);
if (!invokes("overlay_snapshot").test(tsx)) {
  fail('src/overlay.tsx must invoke("overlay_snapshot") to learn its own bounds');
}
if (!invokes("focus_overlay").test(tsx)) {
  fail('src/overlay.tsx must invoke("focus_overlay") on pointerenter so Esc answers anywhere');
}
// La prop JSX, pas seulement le handler : sans elle le survol ne donne jamais le focus.
if (!/onPointerEnter=\{/.test(tsx)) {
  fail("src/overlay.tsx must wire onPointerEnter={...} on the overlay surface");
}
// Lot 2.4 — DURCISSEMENT de la garde du lot 2.1, qui exigeait ici un index de moniteur dans
// la charge utile de `commit_zone`. La zone est désormais mémorisée côté Rust par `zone_trace`
// et rediffusée à tous les overlays : `commit_zone` ne porte plus **rien**. Un front qui
// peindrait un rectangle et en commiterait un autre n'est plus rejeté, il est inexprimable —
// le même argument qu'au lot 2.3 pour `commit_window(index)`. La rédaction précédente
// acceptait une charge utile, donc elle acceptait une géométrie.
const commitCall = tsx.match(/invoke(<[^>]*>)?\(\s*["']commit_zone["'][^)]*\)/);
if (!commitCall) fail('src/overlay.tsx must invoke("commit_zone")');
if (!/invoke(<[^>]*>)?\(\s*["']commit_zone["']\s*\)/.test(commitCall[0])) {
  fail(
    `commit_zone must be invoked with NO payload — the committed zone is the stored trace, ` +
      `which is what every overlay painted: ${commitCall[0]}`,
  );
}
const traceCall = tsx.match(/invoke(<[^>]*>)?\(\s*["']zone_trace["'][\s\S]{0,240}?\}\s*\)/);
if (!traceCall) {
  fail('src/overlay.tsx must invoke("zone_trace") with the traced rect while dragging');
}
for (const field of ["x", "y", "width", "height"]) {
  if (!new RegExp(`\\b${field}\\b`).test(traceCall[0])) {
    fail(`zone_trace payload must carry ${field}: ${traceCall[0]}`);
  }
}
if (!/listen(<[^>]*>)?\(\s*["']overlay-trace["']/.test(tsx)) {
  fail("src/overlay.tsx must listen to overlay-trace: each overlay paints its own part");
}

// 5. Les commandes nouvelles sont enregistrées, sinon l'invoke échoue au runtime.
//
// La zone est le fichier COMMENTAIRES RETIRÉS : sans cela, la prose d'un commentaire qui cite
// le nom de la commande satisfait la recherche, et la garde reste verte alors que la commande
// a disparu de `invoke_handler`. Mesuré : mutation M49 du lot 2.4, survivante pour cette seule
// raison. Même défaut que la garde de `MonitorPlacement` au lot 2.2.
const libCode = libRs.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/[^\n]*/g, "");
for (const command of ["overlay_snapshot", "focus_overlay", "zone_trace"]) {
  if (!libCode.includes(command)) {
    fail(`src-tauri/src/lib.rs must register session::${command} in invoke_handler`);
  }
}

// 6. L'image gelée arrive en octets bruts (RGBA) et se peint dans un canvas : aucun PNG n'est
//    encodé pour afficher les overlays, aucune URL d'asset ne les alimente.
{
  // 6a. Le modèle pur des octets, asserté par valeur (transpilé par le compilateur du projet).
  const ts = (await import("typescript")).default;
  const js = ts.transpileModule(read("src/rawframe.ts"), {
    compilerOptions: { module: ts.ModuleKind.ESNext, target: ts.ScriptTarget.ES2022 },
  }).outputText;
  const R = await import(`data:text/javascript;base64,${Buffer.from(js).toString("base64")}`);
  if (R.FRAME_HEADER !== 8) fail(`src/rawframe.ts: FRAME_HEADER must be 8, got ${R.FRAME_HEADER}`);
  const bytes = (width, height, pixels) => {
    const buffer = new ArrayBuffer(8 + pixels);
    const view = new DataView(buffer);
    view.setUint32(0, width, true);
    view.setUint32(4, height, true);
    new Uint8Array(buffer, 8).forEach((_, i, a) => {
      a[i] = (i * 7 + 3) & 0xff;
    });
    return buffer;
  };
  for (const [label, buffer] of [
    ["0 bytes", new ArrayBuffer(0)],
    ["7 bytes", new ArrayBuffer(7)],
    ["0×0", bytes(0, 0, 0)],
    ["0×5", bytes(0, 5, 0)],
    ["5×0", bytes(5, 0, 0)],
    ["2×2 with 15 pixel bytes", bytes(2, 2, 15)],
    ["2×2 with 17 pixel bytes", bytes(2, 2, 17)],
  ]) {
    if (R.parseFrame(buffer) !== null) fail(`parseFrame(${label}) must be null — nothing is painted`);
  }
  const good = bytes(2, 2, 16);
  const frame = R.parseFrame(good);
  if (!frame || frame.width !== 2 || frame.height !== 2) {
    fail(`parseFrame(2×2) must read width 2, height 2, got ${JSON.stringify(frame)}`);
  }
  if (!(frame.pixels instanceof Uint8ClampedArray) || frame.pixels.length !== 16) {
    fail("parseFrame must hand the 16 pixel bytes as a Uint8ClampedArray (ImageData's type)");
  }
  if (frame.pixels.buffer !== good || frame.pixels.byteOffset !== 8) {
    fail("parseFrame must VIEW the received buffer at offset 8 — a copy doubles a whole screen");
  }
  const want = Array.from(new Uint8Array(good, 8));
  if (JSON.stringify(Array.from(frame.pixels)) !== JSON.stringify(want)) {
    fail("parseFrame must keep the pixel bytes in order");
  }

  // 6b. Le front tire son image par la commande binaire et la peint par octets.
  const code = tsx.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/[^\n]*/g, "");
  for (const [forbidden, why] of [
    [/\bconvertFileSrc\b/, "an asset URL"],
    [/<img\b/, "an <img>"],
    [/\bnew Image\s*\(/, "a programmatic image"],
    [/\bdrawImage\s*\(/, "drawImage"],
  ]) {
    if (forbidden.test(code)) fail(`src/overlay.tsx must not use ${why}: the frozen frame arrives as raw bytes`);
  }
  if (!/invoke<ArrayBuffer>\(\s*["']overlay_frame["']\s*,\s*\{\s*seq\s*\}\s*\)/.test(pullFn[0])) {
    fail('src/overlay.tsx: pull() must invoke<ArrayBuffer>("overlay_frame", { seq }) — the raw frame of its own screen, numbered');
  }
  // La réponse ne porte les octets qu'en repli : sinon elle est vide, et l'image arrive par le
  // tampon partagé de WebView2 (aucun corps IPC à faire transiter).
  if (!/\.then\(\(buffer\) => \{\s*if \(buffer\.byteLength > 0\) paint\(buffer, seq\);\s*\}\)/.test(pullFn[0])) {
    fail("pull() must paint the reply only when it carries the bytes (raw fallback)");
  }
  if (!/<canvas\b[^>]*className="ns-overlay-frame"/.test(code)) {
    fail('src/overlay.tsx must paint the frame in <canvas className="ns-overlay-frame">');
  }
  const paint = code.match(/const paint = \([^)]*\) => \{[\s\S]*?\n {4}\};/);
  if (!paint) fail("src/overlay.tsx must declare `const paint = (...) => { ... };`");
  const stale = paint[0].match(/if \(seq !== (\w+)\.current\) return;/);
  if (!stale) fail("paint must drop a reply whose request is no longer the latest (if (seq !== <ref>.current) return;)");
  const seqRef = stale[1];
  if (!paint[0].includes("parseFrame(") || !/putImageData\(\s*new ImageData\(/.test(paint[0])) {
    fail("paint must parseFrame the bytes and putImageData(new ImageData(...)) — no copy, no decode");
  }
  if (paint[0].indexOf(stale[0]) > paint[0].indexOf("putImageData")) {
    fail("paint must check the request number BEFORE painting");
  }
  if (!pullFn[0].includes(`++${seqRef}.current`)) {
    fail(`pull() must number its request (++${seqRef}.current)`);
  }

  // 6b'. Le tampon partagé : écouté sur l'hôte WebView2, peint sous son numéro, puis rendu.
  if (R.webviewHost() !== null) fail("webviewHost() must be null outside WebView2");
  for (const [data, want] of [
    [{ seq: 0 }, 0],
    [{ seq: 3 }, 3],
    [{ seq: 4294967295 }, 4294967295],
    [{ seq: -1 }, null],
    [{ seq: 1.5 }, null],
    [{ seq: "3" }, null],
    [{}, null],
    [null, null],
    [undefined, null],
    ["3", null],
  ]) {
    const got = R.frameSeq(data);
    if (got !== want) fail(`frameSeq(${JSON.stringify(data)}) must be ${want}, got ${got}`);
  }
  if (!/host\?\.addEventListener\(\s*["']sharedbufferreceived["']\s*,\s*onShared\s*\)/.test(code)) {
    fail('src/overlay.tsx must host?.addEventListener("sharedbufferreceived", onShared)');
  }
  if (!/host\?\.removeEventListener\(\s*["']sharedbufferreceived["']\s*,\s*onShared\s*\)/.test(code)) {
    fail('src/overlay.tsx must remove the sharedbufferreceived listener on cleanup');
  }
  const onShared = code.match(/const onShared = \([^)]*\) => \{[\s\S]*?\n {4}\};/);
  if (!onShared) fail("src/overlay.tsx must declare `const onShared = (event) => { ... };`");
  const sharedPaint = onShared[0].indexOf("paint(buffer, seq)");
  const sharedRelease = onShared[0].indexOf("releaseBuffer(buffer)");
  if (!onShared[0].includes("frameSeq(event.additionalData)") || sharedPaint < 0 || sharedRelease < sharedPaint) {
    fail(`onShared must paint under frameSeq(event.additionalData), THEN releaseBuffer(buffer):\n${onShared[0]}`);
  }

  // 6c. La fin de session libère l'image côté moteur : sujet émis = sujet écouté, rappel nu.
  const releasedConst = sessionProd.match(/const OVERLAY_RELEASED: &str = "([a-z0-9-]+)";/);
  if (!releasedConst) fail('session.rs must declare const OVERLAY_RELEASED: &str = "<topic>";');
  const releasedListen = code.match(
    new RegExp(`listen\\((?:<[^>]*>)?\\s*["']${releasedConst[1]}["']\\s*,\\s*([A-Za-z_$][\\w$]*)\\s*\\)`),
  );
  if (!releasedListen || releasedListen[1] !== "release") {
    fail(`src/overlay.tsx must listen("${releasedConst[1]}", release) — exactly the topic session.rs emits`);
  }
  const release = code.match(/const release = \(\) => \{[\s\S]*?\n {4}\};/);
  if (!release) fail("src/overlay.tsx must declare `const release = () => { ... };`");
  for (const [needed, why] of [
    [{ test: (src) => src.includes(`${seqRef}.current += 1`) }, "invalidate the request in flight"],
    [/\.width = 0;/, "free the canvas surface (width 0)"],
    [/\.height = 0;/, "free the canvas surface (height 0)"],
    [/setFrozen\(null\)/, "forget the preview"],
  ]) {
    if (!needed.test(release[0])) fail(`release must ${why}:\n${release[0]}`);
  }
  if (!libCode.includes("session::invoke_overlay_frame,")) {
    fail("src-tauri/src/lib.rs must register session::invoke_overlay_frame in invoke_handler");
  }
}

console.log('ok overlay (capability pattern "overlay-*", no upper bound)');
