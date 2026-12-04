// Lot 5.1 — MSI seul, hook Authenticode no-op, fonts embarquées.
// Oracle : .claude/specs/phase-5-packaging.md § 5.1 · CA-5.1-a…e
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, extname, join, relative, resolve } from "node:path";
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
const sha256 = (buf) => createHash("sha256").update(buf).digest("hex");

const FONT_PACKAGES = [
  "@fontsource/ibm-plex-sans",
  "@fontsource/jetbrains-mono",
  "@fontsource/space-grotesk",
];
const FONT_TOKENS = {
  "--ns-font-display": "'Space Grotesk',system-ui,sans-serif",
  "--ns-font-ui": "'IBM Plex Sans',system-ui,sans-serif",
  "--ns-font-mono": "'JetBrains Mono',ui-monospace,monospace",
};

const confPath = join(root, "src-tauri/tauri.conf.json");
if (!existsSync(confPath)) fail("src-tauri/tauri.conf.json missing");
const conf = JSON.parse(read("src-tauri/tauri.conf.json"));
if (!conf.bundle || typeof conf.bundle !== "object") {
  fail("tauri.conf.json: bundle object missing");
}

eq(conf.productName, "NovaShot", "productName must stay NovaShot");
eq(conf.identifier, "com.novashot.desktop", "identifier must stay com.novashot.desktop");
eq(conf.bundle.targets, ["msi"], 'bundle.targets must be the array ["msi"] (not "all", not nsis)');

// Valeurs EXACTES : publisher, copyright et licence ne nomment que l'éditeur, aucun autre
// produit de la famille (NovaShot est livré seul). L'égalité exacte remplace l'ancienne
// recherche d'un nom de produit interdit, qu'elle contient.
eq(conf.bundle.publisher, "Digital Novator", "bundle.publisher");
eq(conf.bundle.copyright, "© 2026 Digital Novator", "bundle.copyright");
eq(conf.bundle.category, "Productivity", "bundle.category");
// Licence MIT, titulaire Digital Novator (l'éditeur déclaré du MSI), année 2026 — décision
// opérateur du 2026-12-04. Valeur exacte : « MIT » et rien d'autre.
eq(conf.bundle.license, "MIT", "bundle.license must be the SPDX id MIT");

// LICENSE à la racine : texte MIT, titulaire et année exacts. Les clauses sont comparées
// espaces normalisés, pour survivre à un autre enroulement des lignes.
const licensePath = join(root, "LICENSE");
if (!existsSync(licensePath)) fail("LICENSE missing at the repository root");
const licenseLines = read("LICENSE").split("\n");
eq(licenseLines[0], "MIT License", "LICENSE first line");
if (!licenseLines.includes("Copyright (c) 2026 Digital Novator")) {
  fail('LICENSE must carry the line "Copyright (c) 2026 Digital Novator"');
}
const licenseFlat = read("LICENSE").replace(/\s+/g, " ");
for (const clause of [
  "Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the \"Software\"), to deal in the Software without restriction",
  "The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.",
  "THE SOFTWARE IS PROVIDED \"AS IS\", WITHOUT WARRANTY OF ANY KIND",
]) {
  if (!licenseFlat.includes(clause)) fail(`LICENSE must contain the MIT clause: ${clause}`);
}

// package.json et son verrou portent la même licence.
eq(JSON.parse(read("package.json")).license, "MIT", 'package.json "license"');
eq(
  JSON.parse(read("package-lock.json")).packages[""].license,
  "MIT",
  'package-lock.json packages[""].license (kept in step with package.json)',
);

// Chaque Cargo.toml du workspace : liste ÉNUMÉRÉE, puis balayage de `crates/` pour qu'une
// crate ajoutée ne passe pas à côté de l'énumération.
const CARGO_MANIFESTS = [
  "src-tauri/Cargo.toml",
  "src-tauri/crates/novashot-core/Cargo.toml",
  "src-tauri/crates/novashot-macos/Cargo.toml",
  "src-tauri/crates/novashot-windows/Cargo.toml",
];
const crateDirs = readdirSync(join(root, "src-tauri/crates"), { withFileTypes: true })
  .filter((entry) => entry.isDirectory())
  .map((entry) => `src-tauri/crates/${entry.name}/Cargo.toml`)
  .filter((p) => existsSync(join(root, p)));
for (const manifest of crateDirs) {
  if (!CARGO_MANIFESTS.includes(manifest)) {
    fail(`${manifest} is not in the enumerated CARGO_MANIFESTS of the license guard`);
  }
}
for (const manifest of CARGO_MANIFESTS) {
  if (!existsSync(join(root, manifest))) fail(`${manifest} missing`);
  const text = read(manifest);
  const start = text.indexOf("[package]");
  if (start < 0) fail(`${manifest}: [package] section missing`);
  const rest = text.slice(start + "[package]".length);
  const next = rest.search(/^\[/m);
  const section = next < 0 ? rest : rest.slice(0, next);
  if (!/^license = "MIT"$/m.test(section)) {
    fail(`${manifest}: [package] must declare license = "MIT"`);
  }
}

const short = conf.bundle.shortDescription;
const long = conf.bundle.longDescription;
if (typeof short !== "string" || short.trim() === "") {
  fail("bundle.shortDescription must be a non-empty string");
}
if (!/novashot/i.test(short)) {
  fail("bundle.shortDescription must mention NovaShot");
}
if (typeof long !== "string" || long.trim() === "") {
  fail("bundle.longDescription must be a non-empty string");
}
if (!/novashot/i.test(long)) {
  fail("bundle.longDescription must mention NovaShot");
}

eq(
  conf.bundle.createUpdaterArtifacts,
  true,
  "bundle.createUpdaterArtifacts must be true",
);
const updater = conf.plugins && conf.plugins.updater;
if (!updater || typeof updater !== "object") {
  fail("plugins.updater missing");
}
if (typeof updater.pubkey !== "string" || updater.pubkey.trim() === "") {
  fail("plugins.updater.pubkey must be a non-empty string");
}
eq(
  updater.endpoints,
  [
    "https://github.com/jeromebaudy64/nova-shot-releases/releases/latest/download/latest.json",
  ],
  "plugins.updater.endpoints",
);

const win = conf.bundle.windows;
if (!win || typeof win !== "object") fail("bundle.windows missing");
const sign = win.signCommand;
if (!sign || typeof sign !== "object") fail("bundle.windows.signCommand missing");
eq(sign.cmd, "powershell", "bundle.windows.signCommand.cmd");
if (!Array.isArray(sign.args)) fail("bundle.windows.signCommand.args must be an array");
if (!sign.args.includes("-File")) {
  fail('signCommand.args must contain "-File"');
}
if (!sign.args.some((a) => typeof a === "string" && a.includes("sign-windows.ps1"))) {
  fail("signCommand.args must contain sign-windows.ps1");
}
if (!sign.args.includes("%1")) {
  fail('signCommand.args must contain "%1"');
}

const webview = win.webviewInstallMode;
if (!webview || typeof webview !== "object") {
  fail("bundle.windows.webviewInstallMode missing");
}
eq(webview.type, "downloadBootstrapper", "bundle.windows.webviewInstallMode.type");

const hookPath = join(root, "scripts/sign-windows.ps1");
if (!existsSync(hookPath)) fail("scripts/sign-windows.ps1 missing");
if (!existsSync(join(root, "scripts/release.ps1"))) {
  fail("scripts/release.ps1 missing (lot 5.3)");
}

const pkg = JSON.parse(read("package.json"));
const depNames = [
  ...Object.keys(pkg.dependencies ?? {}),
  ...Object.keys(pkg.devDependencies ?? {}),
].filter((name) => name.startsWith("@fontsource"));
eq(
  [...new Set(depNames)].sort(),
  FONT_PACKAGES.slice().sort(),
  "package.json must depend on exactly the 3 @fontsource packages",
);

const indexCss = read("src/index.css");
const fontsImported = /@import\s+["']\.\/fonts\.css["']/.test(indexCss);
let entryCss = indexCss;
if (fontsImported) {
  if (!existsSync(join(root, "src/fonts.css"))) {
    fail("src/index.css imports ./fonts.css but src/fonts.css is missing");
  }
  entryCss = `${read("src/fonts.css")}\n${indexCss}`;
}
const importSpecs = [];
const importRe = /@import\s+(?:url\(\s*)?(?:["']([^"']+)["']|([^\s;)]+))/g;
let importHit;
while ((importHit = importRe.exec(entryCss))) {
  importSpecs.push(importHit[1] || importHit[2]);
}
for (const name of FONT_PACKAGES) {
  if (!importSpecs.some((spec) => spec.includes(name))) {
    fail(`entry CSS must @import ${name} (src/index.css or src/fonts.css imported from it)`);
  }
}

const tokens = read("src/tokens.css");
for (const [name, value] of Object.entries(FONT_TOKENS)) {
  const tokenRe = new RegExp(`${name.replace(/-/g, "\\-")}:\\s*([^;]+);`);
  const hit = tokenRe.exec(tokens);
  if (!hit) fail(`${name} missing from src/tokens.css`);
  if (hit[1].trim() !== value) {
    fail(`${name} must stay ${value}\n  got ${hit[1].trim()}`);
  }
}

const stripCssComments = (src) => src.replace(/\/\*[\s\S]*?\*\//g, "");
const stripHtmlComments = (src) => src.replace(/<!--[\s\S]*?-->/g, "");
const stripLineComments = (src) => src.replace(/(^|[^:])\/\/[^\n]*/g, "$1");

const walk = (dir, out = []) => {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const p = join(dir, entry.name);
    if (entry.isDirectory()) walk(p, out);
    else out.push(p);
  }
  return out;
};

const cdnNeedles = ["fonts.googleapis.com", "fonts.gstatic.com"];
const productFront = [
  ...walk(join(root, "src")),
  join(root, "index.html"),
];
for (const file of productFront) {
  const ext = extname(file).toLowerCase();
  if (![".css", ".html", ".tsx", ".ts", ".jsx", ".js"].includes(ext)) continue;
  let body = readFileSync(file, "utf8").replace(/\r\n/g, "\n");
  if (ext === ".css") body = stripCssComments(body);
  else if (ext === ".html") body = stripHtmlComments(body);
  else body = stripLineComments(stripCssComments(body));
  for (const needle of cdnNeedles) {
    if (body.includes(needle)) {
      fail(`CDN font ${needle} in ${relative(root, file)} (product front, comments stripped)`);
    }
  }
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

const secretNeedles = ["TAURI_SIGNING_PRIVATE_KEY"];
const secretFiles = [];
for (const p of [
  join(root, "src-tauri/tauri.conf.json"),
  join(root, "package.json"),
  join(root, "scripts/sign-windows.ps1"),
]) {
  if (existsSync(p)) secretFiles.push(p);
}
for (const dir of [join(root, "src"), join(root, "src-tauri/src"), join(root, "src-tauri/crates")]) {
  if (existsSync(dir)) secretFiles.push(...walk(dir));
}
for (const file of secretFiles) {
  const ext = extname(file).toLowerCase();
  if (![".rs", ".ts", ".tsx", ".js", ".mjs", ".json", ".ps1", ".toml", ".css"].includes(ext)) {
    continue;
  }
  let body = readFileSync(file, "utf8").replace(/\r\n/g, "\n");
  if (ext === ".ps1") {
    body = body.replace(/(^|[\s])#[^\n]*/g, "$1");
  } else if (ext === ".rs" || ext === ".ts" || ext === ".tsx" || ext === ".js" || ext === ".mjs") {
    body = stripLineComments(stripCssComments(body));
  } else if (ext === ".css") {
    body = stripCssComments(body);
  }
  for (const needle of secretNeedles) {
    if (body.includes(needle)) {
      fail(`${needle} in product source ${relative(root, file)} (docs that set it as env are elsewhere)`);
    }
  }
}

const packing = join(root, "docs/packaging.md");
if (!existsSync(packing)) fail("docs/packaging.md missing");
const packingDoc = read("docs/packaging.md");
for (const needle of ["WiX", "WebView2", "SmartScreen", "com.novashot.desktop", "NOVASHOT_SIGN_THUMBPRINT"]) {
  if (!packingDoc.includes(needle)) {
    fail(`docs/packaging.md must enumerate "${needle}"`);
  }
}
if (!packingDoc.includes("1603")) {
  fail("docs/packaging.md must record unelevated msiexec /qn → 1603");
}

runHookTests();
console.log("ok packaging");

function hookEnv(overrides = {}) {
  const env = { ...process.env };
  // Environnement hermétique : aucune variable `NOVA*_SIGN_*` du poste (NovaShot ou une app
  // sœur) ne fuit dans le banc du hook.
  for (const key of Object.keys(env)) {
    if (/^NOVA[A-Z0-9]*_SIGN_/i.test(key)) delete env[key];
  }
  return { ...env, ...overrides };
}

function runHook(fileArgs, envOverrides) {
  return spawnSync(
    "powershell.exe",
    [
      "-NoProfile",
      "-NonInteractive",
      "-ExecutionPolicy",
      "Bypass",
      "-File",
      hookPath,
      ...fileArgs,
    ],
    {
      encoding: "utf8",
      env: hookEnv(envOverrides),
      windowsHide: true,
    },
  );
}

function runHookTests() {
  const dir = mkdtempSync(join(tmpdir(), "ns-sign-"));
  try {
    testNoopUnsigned(dir);
    testDummyThumbprintPropagates(dir);
    testMissingToolFails(dir);
    testEmptyPathFails();
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

function testNoopUnsigned(dir) {
  const artifact = join(dir, "artifact.bin");
  const payload = Buffer.from("novashot-sign-noop");
  writeFileSync(artifact, payload);
  const before = sha256(payload);

  const spyFolder = join(dir, "bin");
  mkdirSync(spyFolder, { recursive: true });
  const spyMarker = join(dir, "signtool-called.txt");
  const spyCmd = join(spyFolder, "signtool.cmd");
  writeFileSync(
    spyCmd,
    `@echo off\r\necho CALLED> "${spyMarker}"\r\nexit /b 0\r\n`,
  );

  const result = runHook(["-Path", artifact], {
    PATH: `${spyFolder};${process.env.PATH ?? ""}`,
  });
  const text = `${result.stdout ?? ""}\n${result.stderr ?? ""}`;
  if (result.status !== 0) {
    fail(
      `sign-windows.ps1 without thumbprint must exit 0 (unsigned no-op)\n  exit ${result.status}\n  ${text}`,
    );
  }
  if (!/unsigned/i.test(text)) {
    fail(`sign-windows.ps1 without thumbprint must print "unsigned"\n  ${text}`);
  }
  if (existsSync(spyMarker)) {
    fail("sign-windows.ps1 without thumbprint must not invoke signtool");
  }
  const after = sha256(readFileSync(artifact));
  if (after !== before) {
    fail("sign-windows.ps1 no-op must leave the artifact hash unchanged");
  }
}

function testDummyThumbprintPropagates(dir) {
  const artifact = join(dir, "signed.bin");
  writeFileSync(artifact, Buffer.from("novashot-sign-stub"));
  const marker = join(dir, "stub-invoked.txt");
  const stub = join(dir, "fake-signtool.cmd");
  writeFileSync(
    stub,
    `@echo off\r\necho invoked> "${marker}"\r\nexit /b 1\r\n`,
  );
  const result = runHook(["-Path", artifact], {
    NOVASHOT_SIGN_THUMBPRINT: "DEADBEEFDEADBEEFDEADBEEFDEADBEEFDEADBEEF",
    NOVASHOT_SIGN_TOOL: stub,
  });
  if (result.status === 0) {
    fail(
      "sign-windows.ps1 with a dummy thumbprint must exit non-zero (must not swallow signtool failure)",
    );
  }
  if (!existsSync(marker)) {
    fail("sign-windows.ps1 with a dummy thumbprint must invoke NOVASHOT_SIGN_TOOL (marker missing)");
  }
}

function testMissingToolFails(dir) {
  const artifact = join(dir, "missing-tool.bin");
  writeFileSync(artifact, Buffer.from("novashot-sign-missing"));
  const missing = join(dir, "no-such-signtool.exe");
  const result = runHook(["-Path", artifact], {
    NOVASHOT_SIGN_THUMBPRINT: "DEADBEEFDEADBEEFDEADBEEFDEADBEEFDEADBEEF",
    NOVASHOT_SIGN_TOOL: missing,
  });
  if (result.status === 0) {
    fail(
      "sign-windows.ps1 must not swallow a missing signtool (catch must exit non-zero, banc à blanc)",
    );
  }
}

function testEmptyPathFails() {
  const result = runHook([], {});
  if (result.status === 0) {
    fail("sign-windows.ps1 with an empty artifact path must exit 1");
  }
}
