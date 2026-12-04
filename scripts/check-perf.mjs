// Lot 1 — encode chaud (PNG Fast+Adaptive, un PNG au commit, HWND unique).
// Oracle : .claude/specs/perf-gel-chaud.md § 1 · CA-1-a…e
import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const fail = (msg) => {
  console.error(msg);
  process.exit(1);
};
const read = (p) => readFileSync(join(root, p), "utf8").replace(/\r\n/g, "\n");

const stripLineComments = (src) => src.replace(/(^|[^:])\/\/[^\n]*/g, "$1");
const stripBlockComments = (src) => src.replace(/\/\*[\s\S]*?\*\//g, "");
const stripRustComments = (src) => stripLineComments(stripBlockComments(src));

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

const filesPath = "src-tauri/crates/novashot-windows/src/files.rs";
const clipPath = "src-tauri/crates/novashot-windows/src/clipboard.rs";
if (!existsSync(join(root, filesPath))) fail(`${filesPath} missing`);
if (!existsSync(join(root, clipPath))) fail(`${clipPath} missing`);

const files = stripRustComments(read(filesPath));
const clip = stripRustComments(read(clipPath));

const writeTemp = rustFnBody(files, "write_temp");
if (!writeTemp) fail("files.rs must declare fn write_temp");
if (!writeTemp.includes("PngEncoder")) {
  fail("write_temp must encode with PngEncoder (Fast+Adaptive), not RgbaImage::save");
}
if (!writeTemp.includes("new_with_quality")) {
  fail("write_temp must call PngEncoder::new_with_quality — defaults are not a named Fast+Adaptive");
}
if (!writeTemp.includes("CompressionType::Fast")) {
  fail("write_temp must name CompressionType::Fast");
}
if (!writeTemp.includes("FilterType::Adaptive")) {
  fail("write_temp must name FilterType::Adaptive");
}
if (writeTemp.includes("buffer.save")) {
  fail("write_temp must not call buffer.save (image 0.25 Default)");
}
if (writeTemp.includes("write_to")) {
  fail("write_temp must not call write_to (image 0.25 Default PNG)");
}
if (writeTemp.includes("ImageFormat::Png")) {
  fail("write_temp must not use ImageFormat::Png");
}
if (writeTemp.includes("rgba.clone()")) {
  fail("write_temp must not clone the RGBA buffer");
}

const writeClip = rustFnBody(clip, "write_image_and_path");
if (!writeClip) fail("clipboard.rs must declare fn write_image_and_path");
for (const forbidden of ["encode_png", "PngEncoder", "ImageFormat::Png"]) {
  if (writeClip.includes(forbidden)) {
    fail(`write_image_and_path must not ${forbidden} — clipboard PNG is the temp file bytes`);
  }
}
if (!/fs::read\s*\(/.test(writeClip)) {
  fail("write_image_and_path must std::fs::read the temp path (no second PNG encode)");
}

const png = writeClip.indexOf("PNG");
const dib = writeClip.indexOf("CF_DIBV5");
const text = writeClip.indexOf("CF_UNICODETEXT");
if (png < 0) fail('write_image_and_path must register clipboard format "PNG"');
if (dib < 0) fail("write_image_and_path must set CF_DIBV5");
if (text < 0) fail("write_image_and_path must set CF_UNICODETEXT");
if (!(png < dib && dib < text)) {
  fail("clipboard format order must be PNG → CF_DIBV5 → CF_UNICODETEXT");
}
for (const forbidden of ["CF_HDROP", "CFSTR_FILENAME", "FileNameW", "HDROP"]) {
  if (writeClip.includes(forbidden)) {
    fail(`write_image_and_path must not mention ${forbidden}`);
  }
}

if (!clip.includes("OnceLock")) {
  fail("clipboard HWND must live in a OnceLock for the process");
}
let hwndName = null;
if (clip.includes("fn clipboard_hwnd")) hwndName = "clipboard_hwnd";
else if (clip.includes("fn ensure_hwnd")) hwndName = "ensure_hwnd";
else fail("clipboard.rs must declare clipboard_hwnd or ensure_hwnd");
const hwndBody = rustFnBody(clip, hwndName);
if (!hwndBody) fail(`clipboard.rs must declare fn ${hwndName}`);
if (!hwndBody.includes("CreateWindowExW")) {
  fail(`${hwndName} must CreateWindowExW`);
}
if (writeClip.includes("CreateWindowExW")) {
  fail(`CreateWindowExW must live in ${hwndName}, not write_image_and_path`);
}
const acquire = rustFnBody(clip, "acquire");
if (!acquire) fail("clipboard.rs must declare OpenClip::acquire");
if (acquire.includes("CreateWindowExW")) {
  fail(`CreateWindowExW must live in ${hwndName}, not OpenClip::acquire`);
}
const dropBody = rustFnBody(clip, "drop");
if (!dropBody) fail("clipboard.rs must declare OpenClip::drop");
if (dropBody.includes("DestroyWindow")) {
  fail("OpenClip::drop must not DestroyWindow (HWND survives the write)");
}
if (!dropBody.includes("CloseClipboard")) {
  fail("OpenClip::drop must CloseClipboard");
}

// La chaîne de gates publique est déclarée dans le README (le dépôt public n'a pas de
// `.claude/`) : bloc ```bash qui suit le titre « ## Gates ». Même exigence que pour le
// manifeste privé : les trois gardes nommées y sont, et le compte est exact.
const readmePath = join(root, "README.md");
if (!existsSync(readmePath)) fail("README.md missing (it declares the public gate chain)");
const readme = read("README.md");
const gatesTitle = readme.search(/^## Gates$/m);
if (gatesTitle < 0) fail('README.md must have a "## Gates" section');
const gatesFence = /```bash\n([\s\S]*?)\n```/.exec(readme.slice(gatesTitle));
if (!gatesFence) fail('README.md "## Gates" must hold a ```bash block');
const readmeChecks = gatesFence[1]
  .split("\n")
  .filter((line) => /^\s*node scripts\/check-/.test(line));
for (const name of ["check-perf.mjs", "check-icons.mjs", "check-i18n.mjs"]) {
  if (!readmeChecks.some((line) => line.includes(name))) {
    fail(`README.md § Gates must list node scripts/${name}`);
  }
}
for (const line of readmeChecks) {
  const script = line.trim().split(/\s+/)[1];
  if (!existsSync(join(root, script))) fail(`README.md § Gates lists ${script}, which is missing`);
}
if (readmeChecks.length !== 18) {
  fail(
    `README.md § Gates must list the 18 public check-*.mjs, got ${readmeChecks.length}:\n${readmeChecks.join("\n")}`,
  );
}
// Le manifeste privé (`.claude/PROJECT.md § Gates`, jamais exporté) est gardé par
// `scripts/check-export.mjs`, gate du seul dépôt privé : mêmes trois noms, compte exact (19 =
// ces 18 + check-export), égalité avec ce bloc du README.

const jsConstBody = (src, name) => {
  const needle = `const ${name}`;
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

// Lot 2 — surfaces chaudes (prewarm N, widget hide, marquee local + rAF).
// Oracle : .claude/specs/perf-gel-chaud.md § 2 · CA-2-a…d
const overlayPath = "src-tauri/src/overlay.rs";
const widgetPath = "src-tauri/src/widget.rs";
const overlayTsxPath = "src/overlay.tsx";
if (!existsSync(join(root, overlayPath))) fail(`${overlayPath} missing`);
if (!existsSync(join(root, widgetPath))) fail(`${widgetPath} missing`);
if (!existsSync(join(root, overlayTsxPath))) fail(`${overlayTsxPath} missing`);

const overlayRs = stripRustComments(read(overlayPath));
const overlayProd = overlayRs.split("#[cfg(test)]")[0];
if (/inner_size\(\s*8(\.0)?\s*,\s*8(\.0)?\s*\)/.test(overlayProd)) {
  fail("overlay.rs must not prewarm at inner_size(8.0, 8.0)");
}
const prewarm = rustFnBody(overlayProd, "prewarm");
if (!prewarm) fail("overlay.rs must declare fn prewarm");
if (!prewarm.includes("placements()")) {
  fail("prewarm must call placements() so each attached monitor gets an overlay");
}
if (!prewarm.includes("listed") || (!prewarm.includes("enumerate") && !prewarm.includes("for (k, hit)"))) {
  fail("prewarm must iterate listed (enumerate / for (k, hit)), not attach overlay-0 alone");
}
if (!prewarm.includes("overlay_label(k)")) {
  fail("prewarm must call overlay_label(k) for each listed monitor, not only overlay-0");
}
const attach = rustFnBody(overlayProd, "prewarm_label") ?? prewarm;
if (!attach.includes("PhysicalSize") || !attach.includes("PhysicalPosition")) {
  fail("prewarm must place each overlay at PhysicalSize / PhysicalPosition, never 8×8");
}
if (prewarm.includes(".show()")) {
  fail("prewarm must stay visible: false until freeze_all_then_show");
}

const widgetRs = stripRustComments(read(widgetPath));
const widgetProd = widgetRs.split("#[cfg(test)]")[0];
const widgetClose = rustFnBody(widgetProd, "close");
if (!widgetClose) fail("widget.rs must declare fn close");
if (widgetClose.includes("destroy()")) {
  fail("widget::close must not destroy() — hide, so the next open reuses the webview");
}
if (!widgetClose.includes(".hide()")) {
  fail("widget::close must hide the existing webview");
}
const widgetOpen = rustFnBody(widgetProd, "open");
if (!widgetOpen) fail("widget.rs must declare fn open");
if (!widgetOpen.includes("get_webview_window")) {
  fail("widget::open must reuse get_webview_window(WIDGET_LABEL) when it exists");
}
if (/close\s*\(\s*app\s*\)/.test(widgetOpen)) {
  fail("widget::open must not close(app) before reuse");
}

const overlayTsx = stripBlockComments(stripLineComments(read(overlayTsxPath)));
if (!overlayTsx.includes("requestAnimationFrame")) {
  fail("overlay.tsx must cadence zone_trace with requestAnimationFrame (≤ 16 ms)");
}
if (overlayTsx.includes("cssRect && painted")) {
  fail("the pointer overlay must paint the marquee without waiting for painted");
}
if (
  !/function\s+gestureLocal\s*\(/.test(overlayTsx) &&
  !/const\s+gestureLocal\s*=/.test(overlayTsx)
) {
  fail("overlay.tsx must declare gestureLocal so the pointer screen paints before IPC");
}
const moveBody = jsConstBody(overlayTsx, "onPointerMove");
if (!moveBody) fail("overlay.tsx must declare onPointerMove");
if (moveBody.includes("reportTrace") || moveBody.includes("zone_trace")) {
  fail("onPointerMove must not invoke zone_trace; the rAF helper does");
}
if (!moveBody.includes("scheduleTrace") && !moveBody.includes("requestAnimationFrame")) {
  fail("onPointerMove must schedule the throttled zone_trace");
}
const upBody = jsConstBody(overlayTsx, "onPointerUp");
if (!upBody) fail("overlay.tsx must declare onPointerUp");
const reportAt = upBody.indexOf("reportTrace");
const thenAt = upBody.indexOf(".then");
const commitAt = upBody.indexOf("commit_zone");
if (reportAt < 0 || thenAt < 0 || commitAt < 0 || !(reportAt < thenAt && thenAt < commitAt)) {
  fail("pointerup must reportTrace(...).then before commit_zone");
}
if (!upBody.includes("cancelAnimationFrame") && !upBody.includes("cancelScheduledTrace")) {
  fail("pointerup must cancel the pending rAF so the last point is sent immediately");
}
if (!/zoneHud\(\s*painted\.width\s*,\s*painted\.height\s*\)/.test(overlayTsx)) {
  fail("HUD cotes must stay zoneHud(painted.width, painted.height) — stitch, not the local rect");
}

// Lot 3 — gel chaud (WGC persistante, captures parallèles, Monitor::all une fois).
// Oracle : .claude/specs/perf-gel-chaud.md § 3 · CA-3-a…f
const capturePath = "src-tauri/crates/novashot-windows/src/capture.rs";
const wgcPath = "src-tauri/crates/novashot-windows/src/wgc.rs";
const multiPath = "src-tauri/crates/novashot-core/src/multi.rs";
const sessionPath = "src-tauri/src/session.rs";
const libPath = "src-tauri/src/lib.rs";
const benchPath = "src-tauri/crates/novashot-windows/examples/freeze_bench.rs";
const windowsTomlPath = "src-tauri/crates/novashot-windows/Cargo.toml";
for (const p of [capturePath, wgcPath, multiPath, sessionPath, libPath, benchPath, windowsTomlPath]) {
  if (!existsSync(join(root, p))) fail(`${p} missing`);
}

const captureRs = stripRustComments(read(capturePath));
const captureProd = captureRs.split("#[cfg(test)]")[0];
const captureScreen = rustFnBody(captureProd, "capture_screen");
if (!captureScreen) fail("capture.rs must declare fn capture_screen");
for (const forbidden of [
  "CreateCaptureSession",
  "StartCapture",
  "CreateFreeThreaded",
  "capture_image",
  "Monitor::all",
]) {
  if (captureScreen.includes(forbidden)) {
    fail(`capture_screen hot path must not ${forbidden} (arm may; the hit may not)`);
  }
}
if (!captureScreen.includes("grab_screen")) {
  fail("capture_screen must grab the persistent WGC session (grab_screen)");
}

const findMonitor = rustFnBody(captureProd, "find_monitor");
if (!findMonitor) fail("capture.rs must declare fn find_monitor");
if (findMonitor.includes("Monitor::all")) {
  fail("find_monitor must not call Monitor::all — placements() is the enumerator of begin");
}

const wgcRs = stripRustComments(read(wgcPath));
const grab = rustFnBody(wgcRs, "grab_screen");
if (!grab) fail("wgc.rs must declare fn grab_screen (hot path)");
for (const forbidden of ["CreateCaptureSession", "StartCapture", "CreateFreeThreaded"]) {
  if (grab.includes(forbidden)) {
    fail(`grab_screen hot path must not ${forbidden}`);
  }
}
if (!grab.includes("50") && !grab.includes("from_millis(50)")) {
  fail("grab_screen must wait at most 50 ms for FrameArrived");
}

const arm = rustFnBody(wgcRs, "arm");
if (!arm) fail("wgc.rs must declare fn arm");
for (const needed of ["CreateCaptureSession", "StartCapture", "CreateFreeThreaded"]) {
  if (!arm.includes(needed)) {
    fail(`arm must ${needed} — that is where the triplet is born`);
  }
}

const multiRs = stripRustComments(read(multiPath));
const freeze = rustFnBody(multiRs, "freeze_all_then_show");
if (!freeze) fail("multi.rs must declare fn freeze_all_then_show");
if (!freeze.includes("thread::scope") && !freeze.includes("std::thread::scope")) {
  fail("freeze_all_then_show must capture the N monitors in parallel (thread::scope)");
}

const sessionRs = stripRustComments(read(sessionPath));
const sessionProd = sessionRs.split("#[cfg(test)]")[0];
const monitorPlacements = rustFnBody(sessionProd, "monitor_placements");
if (!monitorPlacements) fail("session.rs must declare fn monitor_placements");
if (!monitorPlacements.includes("WindowsCapture::arm(&listed)")) {
  fail("monitor_placements must arm(&listed) so begin reconciles WGC sessions from that list");
}

const libRs = stripRustComments(read(libPath));
const setupAt = libRs.indexOf(".setup(|app|");
if (setupAt < 0) fail("lib.rs must declare the Tauri setup hook");
const invokeAt = libRs.indexOf(".invoke_handler", setupAt);
const setup = libRs.slice(setupAt, invokeAt < 0 ? undefined : invokeAt);
if (!setup.includes("overlay::prewarm")) {
  fail("setup must prewarm overlays");
}
if (!setup.includes("arm_attached") && !setup.includes("WindowsCapture::arm")) {
  fail("setup must arm WGC sessions beside overlay::prewarm");
}

const bench = stripRustComments(read(benchPath));
for (const needed of ["capture_ms", "encode_ms"]) {
  if (!bench.includes(needed)) {
    fail(`freeze_bench must print ${needed}`);
  }
}
const windowsToml = read(windowsTomlPath);
if (!windowsToml.includes("freeze_bench")) {
  fail("novashot-windows/Cargo.toml must declare the freeze_bench example");
}

// Aucun PNG avant les overlays : ils peignent le Frame gelé en octets bruts (jamais l'écran
// vivant, jamais un fichier relu et décodé). Le PNG d'une session est celui de la validation.
// Remplace l'exigence « convertFileSrc(frozen.path) » : même objet peint (le Frame gelé),
// sans encodage.
if (!/invoke<ArrayBuffer>\(\s*["']overlay_frame["']\s*,\s*\{\s*seq\s*\}\s*\)/.test(overlayTsx)) {
  fail('overlay.tsx must paint invoke<ArrayBuffer>("overlay_frame", { seq }) — the frozen Frame, raw');
}
// Le transport : la mémoire partagée de WebView2, pas un corps IPC de la taille d'un écran
// (banc release du 2026-11-11 : ~95 Mo/s par le corps IPC, 590 ms pour deux écrans).
const sharedRs = stripRustComments(read("src-tauri/src/sharedframe.rs")).split("#[cfg(test)]")[0];
for (const needed of ["CreateSharedBuffer(", "PostSharedBufferToScript("]) {
  if (!sharedRs.includes(needed)) fail(`sharedframe.rs must ${needed} — the frame crosses in shared memory`);
}
if (/\bconvertFileSrc\b/.test(overlayTsx)) {
  fail("overlay.tsx must not load a file: the frozen frame arrives as raw bytes, no PNG");
}
const freezeSig = multiRs.slice(multiRs.indexOf("fn freeze_all_then_show"), multiRs.indexOf("{", multiRs.indexOf("fn freeze_all_then_show")));
if (/\bFiles\b|files\s*:/.test(freezeSig)) {
  fail(`freeze_all_then_show must not take Files — nothing is written before the overlays:\n${freezeSig}`);
}
for (const forbidden of ["write_temp", "encode", "Png"]) {
  if (freeze.includes(forbidden)) {
    fail(`freeze_all_then_show must not ${forbidden} — no PNG on the critical path`);
  }
}
const begin = rustFnBody(sessionProd, "begin");
if (!begin) fail("session.rs must declare fn begin");
for (const forbidden of ["write_temp", "commit_frame", "encode", "asset_protocol_scope", ".png"]) {
  if (begin.includes(forbidden)) {
    fail(`begin must not ${forbidden} — the overlays get raw frames, no PNG before them`);
  }
}
const overlayFrozen = sessionProd.match(/pub struct OverlayFrozen \{[^}]*\}/);
if (!overlayFrozen || /\bpath\b/.test(overlayFrozen[0])) {
  fail("OverlayFrozen must carry no path: no file is shown to the overlays");
}
const commitResolved = rustFnBody(sessionProd, "commit_resolved");
if (!commitResolved || !commitResolved.includes("commit_frame(&frame")) {
  fail("commit_resolved must write the session's one PNG through commit_frame");
}

// Lot 4 — IPC éditeur binaire (Uint8Array raw, 0 number[] JSON, 0 ré-encode disque).
// Oracle : .claude/specs/perf-gel-chaud.md § 4 · CA-4-a…c
const editorTsxPath = "src/editor.tsx";
if (!existsSync(join(root, editorTsxPath))) fail(`${editorTsxPath} missing`);
const editorTsx = stripBlockComments(stripLineComments(read(editorTsxPath)));

if (editorTsx.includes("Array.from(new Uint8Array")) {
  fail("editor.tsx must not Array.from(new Uint8Array — that is JSON number[])");
}
if (/Promise<\s*number\s*\[\s*\]\s*>/.test(editorTsx)) {
  fail("rasterizeAnnotated / pngPayload must not return number[]");
}
if (/invoke\([^)]*\{\s*png\s*\}/.test(editorTsx)) {
  fail("invoke must not pass { png } JSON — send the Uint8Array as the raw body");
}
if (
  !/function\s+rasterizeAnnotated[\s\S]{0,240}Promise<\s*Uint8Array\s*>/.test(editorTsx) &&
  !/function\s+rasterizeAnnotated[\s\S]{0,240}Promise<\s*ArrayBuffer\s*>/.test(editorTsx)
) {
  fail("rasterizeAnnotated must return Promise<Uint8Array> or Promise<ArrayBuffer>");
}
for (const cmd of [
  "copy_annotated",
  "finish_editor",
  "save_annotated",
  "save_annotated_silent",
  "drag_annotated",
]) {
  if (!new RegExp(`invoke\\(\\s*["']${cmd}["']\\s*,\\s*png\\s*\\)`).test(editorTsx)) {
    fail(`invoke("${cmd}", png) must pass the Uint8Array as the raw Tauri 2.11 body`);
  }
}

if (sessionProd.includes("png: Vec<u8>")) {
  fail("annotated IPC must not take png: Vec<u8> (JSON number[]) — raw Request body");
}
const rawPng = rustFnBody(sessionProd, "raw_png");
if (!rawPng) fail("session.rs must declare fn raw_png to extract InvokeBody::Raw");
if (!rawPng.includes("InvokeBody::Raw")) {
  fail("raw_png must match InvokeBody::Raw (Tauri 2.11 Uint8Array body)");
}
if (rawPng.includes("number") && rawPng.includes("Json")) {
  fail("raw_png must refuse a JSON number[] body");
}

const copyPng = rustFnBody(sessionProd, "copy_annotated_png");
if (!copyPng) fail("session.rs must declare fn copy_annotated_png");
if (copyPng.includes("write_temp")) {
  fail("copy_annotated_png must not write_temp — that re-encodes the PNG");
}
if (!copyPng.includes("save_annotated_png") && !copyPng.includes("fs::write")) {
  fail("copy_annotated_png must write the payload bytes as-is (save_annotated_png / fs::write)");
}
if (!copyPng.includes("decode_png") && !copyPng.includes("frame_from_png")) {
  fail("copy_annotated_png must decode once for DIBV5");
}
if (!copyPng.includes("write_image_and_path")) {
  fail("copy_annotated_png must write_image_and_path so clipboard PNG is the file bytes");
}

const dragPng = rustFnBody(sessionProd, "drag_annotated_png");
if (!dragPng) fail("session.rs must declare fn drag_annotated_png");
if (dragPng.includes("write_temp")) {
  fail("drag_annotated_png must not write_temp — that re-encodes the PNG");
}
if (dragPng.includes("decode_png")) {
  fail("drag_annotated_png must not decode — Glisser is a file drag, not DIBV5");
}

for (const name of [
  "invoke_copy_annotated",
  "invoke_finish_editor",
  "invoke_save_annotated",
  "invoke_save_annotated_silent",
  "invoke_drag_annotated",
]) {
  const body = rustFnBody(sessionProd, name);
  if (!body) fail(`session.rs must declare fn ${name}`);
  if (!body.includes("raw_png")) {
    fail(`${name} must read the PNG via raw_png (raw Uint8Array body)`);
  }
  if (body.includes("write_temp")) {
    fail(`${name} must not write_temp (re-encode)`);
  }
}

const copyInvoke = rustFnBody(sessionProd, "invoke_copy_annotated");
if (!copyInvoke.includes("copy_annotated_png")) {
  fail("invoke_copy_annotated must write through copy_annotated_png (0 re-encode)");
}
const finishInvoke = rustFnBody(sessionProd, "invoke_finish_editor");
if (!finishInvoke.includes("copy_annotated_png")) {
  fail("invoke_finish_editor must write through copy_annotated_png (0 re-encode)");
}
const dragInvoke = rustFnBody(sessionProd, "invoke_drag_annotated");
if (!dragInvoke.includes("drag_annotated_png")) {
  fail("invoke_drag_annotated must write through drag_annotated_png (0 re-encode)");
}

console.log("check-perf: ok");
