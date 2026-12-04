// Lot 5.2 — updater intégré (plugin, prefs opt-out, ACL settings seule).
// Oracle : .claude/specs/phase-5-packaging.md § 5.2 · CA-5.2-a…i
import { spawnSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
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

const ENDPOINT =
  "https://github.com/jeromebaudy64/nova-shot-releases/releases/latest/download/latest.json";
const INTERVAL_MS = "1_800_000";
const CAPTURE_FILES = [
  "src-tauri/src/session.rs",
  "src-tauri/src/overlay.rs",
  "src-tauri/src/widget.rs",
  "src-tauri/src/editor.rs",
  "src-tauri/src/drag.rs",
  "src-tauri/src/hotkey.rs",
  "src-tauri/crates/novashot-windows/src/capture.rs",
  "src-tauri/crates/novashot-windows/src/clipboard.rs",
];

const stripLineComments = (src) => src.replace(/(^|[^:])\/\/[^\n]*/g, "$1");
const stripBlockComments = (src) => src.replace(/\/\*[\s\S]*?\*\//g, "");
const stripRustComments = (src) => stripLineComments(stripBlockComments(src));
const stripTomlComments = (src) => src.replace(/#.*$/gm, "");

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

const cargoPath = join(root, "src-tauri/Cargo.toml");
if (!existsSync(cargoPath)) fail("src-tauri/Cargo.toml missing");
const cargo = stripTomlComments(read("src-tauri/Cargo.toml"));
if (!/tauri-plugin-updater/.test(cargo)) {
  fail("src-tauri/Cargo.toml must depend on tauri-plugin-updater");
}

const libPath = join(root, "src-tauri/src/lib.rs");
if (!existsSync(libPath)) fail("src-tauri/src/lib.rs missing");
const libRs = read("src-tauri/src/lib.rs");
const libCode = stripRustComments(libRs);
if (!libCode.includes(".plugin(tauri_plugin_updater::")) {
  fail("lib.rs must register .plugin(tauri_plugin_updater::…)");
}
if (!/mod\s+updater\s*;/.test(libCode)) {
  fail("lib.rs must declare mod updater");
}
if (!libCode.includes("check_for_update")) {
  fail("lib.rs generate_handler! must register check_for_update");
}
if (!libCode.includes("install_update")) {
  fail("lib.rs generate_handler! must register install_update");
}
if (!libRs.includes("prefs::load_into")) {
  fail("lib.rs setup must call prefs::load_into before the updater tick");
}
const loadAt = libRs.indexOf("prefs::load_into");
const spawnNeedles = ["updater::spawn", "updater::arm", "updater::start", "spawn_background"];
const spawnAt = spawnNeedles
  .map((n) => libRs.indexOf(n))
  .filter((i) => i >= 0)
  .sort((a, b) => a - b)[0];
if (spawnAt === undefined) {
  fail(
    "lib.rs setup must spawn the updater check after prefs::load_into (updater::spawn* / spawn_background)",
  );
}
if (!(loadAt >= 0 && spawnAt > loadAt)) {
  fail("updater spawn must run after prefs::load_into (no ghost check on Default)");
}

const updaterPath = join(root, "src-tauri/src/updater.rs");
if (!existsSync(updaterPath)) fail("src-tauri/src/updater.rs missing");
const updaterRs = read("src-tauri/src/updater.rs");
const updaterProd = stripRustComments(updaterRs.split("#[cfg(test)]")[0]);
if (!updaterProd.includes("download_and_install")) {
  fail("updater.rs must call download_and_install (plugin minisign verify, 0 bypass)");
}
if (!updaterProd.includes("restart()")) {
  fail("updater.rs must call app.restart() (or restart()) after install");
}
if (!updaterProd.includes("update://progress")) {
  fail('updater.rs must emit event "update://progress"');
}
if (!updaterProd.includes(INTERVAL_MS)) {
  fail(`updater.rs must name the 30 min interval as ${INTERVAL_MS} ms (not an anonymous magic)`);
}
if (!/const\s+[A-Z0-9_]+\s*(?::\s*[A-Za-z0-9:<>]+)?\s*=\s*1_800_000/.test(updaterProd)) {
  fail("the 1_800_000 ms interval must be a named const, not an inline magic number");
}

const homemade = [
  "minisign::",
  "ed25519_dalek",
  "fn verify_signature",
  "fn verify_minisign",
  "fn check_signature",
];
for (const needle of homemade) {
  if (updaterProd.includes(needle)) {
    fail(`updater.rs must not home-grow minisign verify (${needle}) — the plugin verifies`);
  }
}

const shouldBody = rustFnBody(updaterProd, "should_check_updates");
if (!shouldBody) fail("updater.rs must expose fn should_check_updates");
if (!shouldBody.includes("auto_update_check")) {
  fail("should_check_updates must read prefs.auto_update_check (not a frozen true)");
}
if (/^\s*true\s*$/.test(shouldBody.trim())) {
  fail("should_check_updates must not ignore the pref (true en dur)");
}

const tickMentions =
  updaterProd.includes("prefs::current") || updaterProd.includes("crate::prefs::current");
if (!tickMentions) {
  fail("the 30 min tick must re-read prefs::current() (hot opt-out, not a copy frozen at boot)");
}
if (!updaterProd.includes("should_check_updates")) {
  fail("setup/tick must call should_check_updates (the same predicate the unit test pins)");
}

const prefsPath = join(root, "src-tauri/src/prefs.rs");
if (!existsSync(prefsPath)) fail("src-tauri/src/prefs.rs missing");
const prefs = read("src-tauri/src/prefs.rs");
const prefsProd = prefs.split("#[cfg(test)]")[0];
if (!/auto_update_check\s*:\s*bool/.test(prefsProd)) {
  fail("Prefs must declare auto_update_check: bool");
}
const defaultBody = rustFnBody(prefsProd, "default");
if (!defaultBody) fail("Prefs must impl Default with fn default");
if (!/auto_update_check\s*:\s*true/.test(defaultBody)) {
  fail("Prefs::default() must set auto_update_check: true (opt-out)");
}
if (/auto_update_check\s*:\s*false/.test(defaultBody)) {
  fail("Prefs::default() must not set auto_update_check: false");
}

const tsxPath = join(root, "src/settings.tsx");
if (!existsSync(tsxPath)) fail("src/settings.tsx missing");
const tsx = read("src/settings.tsx");
if (/@tauri-apps\/plugin-updater/.test(tsx)) {
  fail("settings.tsx must not import @tauri-apps/plugin-updater — invoke Rust commands");
}

// Libellés : le catalogue (`src/i18n.ts`, sans import, transpilé seul). Chaque libellé est
// asserté par sa valeur française exacte ET anglaise, et settings.tsx doit rendre sa clé.
const tsc = (await import("typescript")).default;
const catalogJs = tsc.transpileModule(read("src/i18n.ts"), {
  compilerOptions: { module: tsc.ModuleKind.ESNext, target: tsc.ScriptTarget.ES2020 },
}).outputText;
const { CATALOG } = await import(
  `data:text/javascript;base64,${Buffer.from(catalogJs).toString("base64")}`
);
const FR = CATALOG.fr.settings;
const EN = CATALOG.en.settings;

const REQUIRED_LABELS = [
  ["autoUpdate", "Vérifier automatiquement les mises à jour", "Check for updates automatically"],
  ["installedVersion", "Version installée", "Installed version"],
  ["upToDate", "NovaShot est à jour.", "NovaShot is up to date."],
  ["install", "Installer et relancer", "Install and restart"],
  ["downloading", "Téléchargement…", "Downloading…"],
  ["updates", "Mises à jour", "Updates"],
  ["checkFailed", "Vérification impossible — réessayez plus tard", "Couldn't check — try again later"],
];
for (const [key, french, english] of REQUIRED_LABELS) {
  if (FR[key] !== french) fail(`catalogue fr.settings.${key} must be "${french}", got ${JSON.stringify(FR[key])}`);
  if (EN[key] !== english) fail(`catalogue en.settings.${key} must be "${english}", got ${JSON.stringify(EN[key])}`);
  if (!new RegExp(`\\bt\\.settings\\.${key}\\b(?!\\()`).test(tsx)) {
    fail(`src/settings.tsx must show the exact label "${french}" (t.settings.${key})`);
  }
}
if (FR.available("1.2.3") !== "Version 1.2.3 disponible" || EN.available("1.2.3") !== "Version 1.2.3 available") {
  fail('the catalogue must say "Version <v> disponible" / "Version <v> available"');
}
if (!/t\.settings\.available\(available\.version\)/.test(tsx)) {
  fail('src/settings.tsx must show "Version <v> disponible" when an update exists (t.settings.available(available.version))');
}

// Aucune action « Vérifier » manuelle : le seul libellé du catalogue qui contienne le verbe est
// celui de l'interrupteur, dans les deux langues, et aucun bouton ne le rend.
for (const [lang, table, verb] of [["fr", FR, /\bVérifier\b/], ["en", EN, /^Check\b/]]) {
  const hits = Object.entries(table)
    .filter(([, value]) => typeof value === "string" && verb.test(value))
    .map(([key]) => key);
  if (JSON.stringify(hits) !== JSON.stringify(["autoUpdate"])) {
    fail(`no manual "Vérifier" action: ${lang}.settings keys starting with the verb must be ["autoUpdate"], got ${JSON.stringify(hits)}`);
  }
}
const withoutToggle = tsx.replaceAll("Vérifier automatiquement les mises à jour", "");
if (/\bVérifier\b/.test(withoutToggle)) {
  fail(
    'no manual "Vérifier" action (the word in the auto-check toggle is OK; 0 bouton Vérifier)',
  );
}
const buttons = jsxButtons(tsx);
for (const button of buttons) {
  if (button.text === "Vérifier" || /^Vérifier(\s|$)/.test(button.text) || button.text === "{t.settings.autoUpdate}") {
    fail(`no manual Vérifier button, got <button> "${button.text}"`);
  }
}

const tempAt = tsx.indexOf("{t.settings.groupTemp}");
const updatesAt = tsx.indexOf("{t.settings.updates}");
const footAt = tsx.indexOf("ns-settings-foot");
if (tempAt < 0) fail("the 4 product groups (DOSSIER TEMPORAIRE) must stay");
if (footAt < 0) fail("ns-settings-foot (Réinitialiser / Terminé) must stay");
if (!(tempAt < updatesAt && updatesAt < footAt)) {
  fail("the Mises à jour block must sit under the 4 groups and before ns-settings-foot");
}
const updatesSlice = tsx.slice(updatesAt - 80, footAt);
if (/className=["']grp/.test(updatesSlice) || /className=["']grp ["']/.test(tsx.slice(updatesAt - 120, updatesAt))) {
  fail(
    'Mises à jour is infrastructure, not a 5th product group (no className="grp" RACCOURCI-like heading)',
  );
}

if (!/auto_update_check:\s*true/.test(tsx) && !/auto_update_check:\s*!/.test(tsx)) {
  fail("settings PLACEHOLDER / Default must set auto_update_check: true");
}
if (!/auto_update_check/.test(tsx)) {
  fail("settings Prefs type must include auto_update_check");
}

const checkInvokeAt = tsx.indexOf('"check_for_update"');
if (checkInvokeAt < 0) {
  fail('settings.tsx may invoke("check_for_update") when the toggle is ON (to show status)');
}
const checkWindow = tsx.slice(Math.max(0, checkInvokeAt - 600), checkInvokeAt);
if (!/auto_update_check/.test(checkWindow)) {
  fail("opening Réglages must not invoke check_for_update when auto_update_check is OFF");
}
if (!tsx.includes('"install_update"')) {
  fail('Installer et relancer must invoke("install_update")');
}
if (!tsx.includes("update://progress")) {
  fail("settings.tsx must listen to update://progress for Téléchargement… N%");
}
if (!/getVersion/.test(tsx) || !/@tauri-apps\/api\/app/.test(tsx)) {
  fail("Version installée must come from @tauri-apps/api/app getVersion");
}

const httpInTsx = tsx.match(/https?:\/\/[^\s"'`]+/g) ?? [];
if (httpInTsx.length > 0) {
  fail(`settings updater UI must not embed a URL: ${httpInTsx.join(", ")}`);
}

const trayPath = join(root, "src-tauri/src/tray.rs");
if (!existsSync(trayPath)) fail("src-tauri/src/tray.rs missing");
const tray = read("src-tauri/src/tray.rs");
const trayProd = tray.split("#[cfg(test)]")[0];
// La mise à jour vit dans Réglages, jamais dans le menu de l'icône. Menu arrêté le 2026-11-11
// (décision opérateur, oracle .claude/specs/fix_tray_icon_and_menu.md) : trois items exactement.
const menuBody = rustFnBody(trayProd, "tray_menu");
if (!menuBody) fail("tray.rs must define tray_menu()");
// Chaque item lit son libellé au catalogue Rust : la clé `Text::X` de tray.rs est résolue dans
// novashot-core/src/i18n.rs, valeur française.
const i18nRs = read("src-tauri/crates/novashot-core/src/i18n.rs");
const menuLabels = [...menuBody.matchAll(/\(\s*"[^"]+"\s*,\s*text\(\s*lang\s*,\s*Text::(\w+)\s*\)\s*\)/g)].map((m) => {
  const entry = i18nRs.match(new RegExp(`\\b${m[1]} => "([^"]+)", "[^"]+";`));
  return entry ? entry[1] : `?${m[1]}`;
});
if (JSON.stringify(menuLabels) !== JSON.stringify(["Réglages…", "Les 10 dernières", "Quitter NovaShot"])) {
  fail(
    `tray_menu() must be exactly Réglages…, Les 10 dernières, Quitter NovaShot — no update item; got ${JSON.stringify(menuLabels)}`,
  );
}

const captureNeedles = ["updater", "check_for_update", "install_update"];
for (const rel of CAPTURE_FILES) {
  if (!existsSync(join(root, rel))) fail(`${rel} missing`);
  const prod = stripRustComments(read(rel).split("#[cfg(test)]")[0]);
  for (const needle of captureNeedles) {
    // Substring, not \\b: `tauri_plugin_updater` must bite (underscore is a word char).
    if (prod.includes(needle)) {
      fail(
        `capture-path ${rel} must not mention ${needle} (product code, comments stripped)`,
      );
    }
  }
}

const defaultCapPath = join(root, "src-tauri/capabilities/default.json");
if (!existsSync(defaultCapPath)) fail("src-tauri/capabilities/default.json missing");
const defaultCapText = read("src-tauri/capabilities/default.json");
const defaultCap = JSON.parse(defaultCapText);
for (const banned of ["updater:default", "allow-check-for-update", "allow-install-update"]) {
  if (defaultCapText.includes(banned)) {
    fail(`capabilities/default.json must not contain ${banned}`);
  }
  const perms = defaultCap.permissions ?? [];
  if (perms.includes(banned)) {
    fail(`capabilities/default.json permissions must not include ${banned}`);
  }
}

const capDir = join(root, "src-tauri/capabilities");
const capFiles = readdirSync(capDir).filter((name) => name.endsWith(".json"));
const updaterCaps = [];
for (const name of capFiles) {
  if (name === "default.json") continue;
  const body = read(`src-tauri/capabilities/${name}`);
  if (body.includes("allow-check-for-update") || body.includes("allow-install-update")) {
    updaterCaps.push({ name, json: JSON.parse(body), body });
  }
}
if (updaterCaps.length === 0) {
  fail(
    'a distinct capability file (e.g. capabilities/settings-updater.json) must grant allow-check-for-update + allow-install-update',
  );
}
if (updaterCaps.length !== 1) {
  fail(
    `exactly one capability file must grant updater allows, got ${updaterCaps.map((c) => c.name).join(", ")}`,
  );
}
const updaterCap = updaterCaps[0].json;
const updaterCapBody = updaterCaps[0].body;
eq(updaterCap.windows, ["settings"], "updater capability windows must be [\"settings\"] only");
const forbiddenWindows = ["main", "widget", "overlay", "overlay-*", "editor", "editor-*", "stack"];
for (const w of updaterCap.windows ?? []) {
  if (forbiddenWindows.includes(w)) {
    fail(`updater capability must not include window "${w}"`);
  }
}
const perms = updaterCap.permissions ?? [];
// Identifiers must appear in this file. They are NOT registered via
// src-tauri/permissions/*.toml: that would set Tauri 2.11 has_app_acl_manifest
// and deny every overlay/widget command (NovaShot has no APP_COMMANDS mirror).
if (!updaterCapBody.includes("allow-check-for-update")) {
  fail("updater capability must include allow-check-for-update");
}
if (!updaterCapBody.includes("allow-install-update")) {
  fail("updater capability must include allow-install-update");
}
if (perms.includes("updater:default")) {
  fail("updater capability must not include updater:default");
}
if (perms.includes("allow-check-for-update") || perms.includes("allow-install-update")) {
  fail(
    "do not put allow-check-for-update / allow-install-update in the Tauri permissions array (unknown IDs require an app ACL manifest that would deny overlay/widget)",
  );
}

// Fichiers `*.key` versionnés. Dans un dépôt git dont CE dossier est la racine : `git ls-files`.
// Dans un arbre sans git (l'export public avant son premier commit) : tout fichier de l'arbre
// sera versionné, donc on les parcourt tous, hors `node_modules` et `.git`.
const gitTop = spawnSync("git", ["rev-parse", "--show-toplevel"], {
  cwd: root,
  encoding: "utf8",
  windowsHide: true,
});
const isGitRoot =
  gitTop.status === 0 && resolve(gitTop.stdout.trim()).toLowerCase() === resolve(root).toLowerCase();
let trackedKeys;
if (isGitRoot) {
  const keys = spawnSync("git", ["ls-files", "--", "*.key"], {
    cwd: root,
    encoding: "utf8",
    windowsHide: true,
  });
  if (keys.status !== 0) fail(`git ls-files *.key failed (exit ${keys.status})`);
  trackedKeys = keys.stdout.split(/\r?\n/).map((l) => l.trim()).filter(Boolean);
} else {
  const treeFiles = (dir, out = []) => {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      if (entry.isDirectory() && (entry.name === "node_modules" || entry.name === ".git")) continue;
      const p = join(dir, entry.name);
      if (entry.isDirectory()) treeFiles(p, out);
      else out.push(p);
    }
    return out;
  };
  trackedKeys = treeFiles(root)
    .filter((p) => p.toLowerCase().endsWith(".key"))
    .map((p) => relative(root, p).split("\\").join("/"));
}
if (trackedKeys.length > 0) {
  fail(`versioned *.key files forbidden: ${trackedKeys.join(", ")}`);
}

const confPath = join(root, "src-tauri/tauri.conf.json");
if (!existsSync(confPath)) fail("src-tauri/tauri.conf.json missing");
const conf = JSON.parse(read("src-tauri/tauri.conf.json"));
eq(conf.bundle?.createUpdaterArtifacts, true, "bundle.createUpdaterArtifacts");
const updaterConf = conf.plugins?.updater;
if (!updaterConf || typeof updaterConf !== "object") {
  fail("plugins.updater missing");
}
const pubkey = updaterConf.pubkey;
if (typeof pubkey !== "string" || pubkey.trim() === "") {
  fail("plugins.updater.pubkey must be a non-empty base64 string");
}
const trimmedPub = pubkey.trim();
if (trimmedPub.startsWith("RWR")) {
  fail("plugins.updater.pubkey looks like a minisign secret (starts with RWR)");
}
if (trimmedPub.includes("untrusted comment: minisign secret")) {
  fail("plugins.updater.pubkey contains a minisign secret comment");
}
let decoded = "";
try {
  decoded = Buffer.from(trimmedPub, "base64").toString("utf8");
} catch {
  fail("plugins.updater.pubkey must be base64");
}
if (decoded.includes("untrusted comment: minisign secret")) {
  fail("plugins.updater.pubkey decodes to a minisign secret key");
}
if (!trimmedPub.startsWith("dW50cnVzdGVk")) {
  fail(
    "plugins.updater.pubkey must be a Tauri minisign public key (base64 starting with dW50cnVzdGVk)",
  );
}
eq(updaterConf.endpoints, [ENDPOINT], "plugins.updater.endpoints");

console.log("ok updater");
