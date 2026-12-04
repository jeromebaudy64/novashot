// Lot 5.3 — publication (release.ps1, triple version, latest.json).
// Oracle : .claude/specs/phase-5-packaging.md § 5.3 · CA-5.3-a…c
import { spawnSync } from "node:child_process";
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const fail = (msg) => {
  console.error(msg);
  process.exit(1);
};
const read = (p) => readFileSync(join(root, p), "utf8").replace(/\r\n/g, "\n");
const stripPsComments = (src) => src.replace(/(^|[\t ])#[^\n]*/gm, "$1");

const scriptPath = join(root, "scripts/release.ps1");
if (!existsSync(scriptPath)) fail("scripts/release.ps1 missing");
const src = read("scripts/release.ps1");
const code = stripPsComments(src);

// Script recopié d'un autre produit : chaque dépôt `*-releases`, chaque MSI `Nova*_` et chaque
// clé `*-updater.key` du code (hors commentaires) doit être celui de NovaShot. On balaie toutes
// les occurrences au lieu de nommer l'autre produit : n'importe quel nom étranger fait rougir.
const foreign = (text, re, own) =>
  [...text.matchAll(re)].map((m) => m[0]).filter((token) => token.toLowerCase() !== own.toLowerCase());

if (!/\[string\]\$Repo\s*=\s*"jeromebaudy64\/nova-shot-releases"/.test(src)) {
  fail('release.ps1 default -Repo must be "jeromebaudy64/nova-shot-releases"');
}
const otherRepos = foreign(code, /[\w.-]+-releases\b/gi, "nova-shot-releases");
if (otherRepos.length > 0) {
  fail(`release.ps1 must not target another product's releases repo: ${otherRepos.join(", ")}`);
}
if (/build-gpu/.test(code)) {
  fail("release.ps1 must not call build-gpu.ps1 (NovaShot is CPU npx tauri build)");
}
if (!/npx\s+tauri\s+build/.test(code)) {
  fail("release.ps1 must invoke npx tauri build");
}
if (!code.includes("NovaShot_")) {
  fail("release.ps1 MSI name must be NovaShot_<Version>_x64_en-US.msi");
}
const otherMsi = foreign(code, /\bNova[A-Za-z]*_/g, "NovaShot_");
if (otherMsi.length > 0) {
  fail(`release.ps1 must not name the MSI after another product: ${otherMsi.join(", ")}`);
}
if (!code.includes("CARGO_TARGET_DIR")) {
  fail("release.ps1 must look for the MSI under CARGO_TARGET_DIR as well as src-tauri/target");
}
if (!/gh\s+release\s+create/.test(code)) {
  fail("release.ps1 prod flow must call gh release create");
}
if (!/\$SkipBuild/.test(src)) {
  fail("release.ps1 must expose -SkipBuild so latest.json is testable without compiling");
}

const pathLoad =
  /TAURI_SIGNING_PRIVATE_KEY\s*=\s*\(\s*Get-Content\s+\$env:TAURI_SIGNING_PRIVATE_KEY_PATH/.test(
    src,
  );
if (!pathLoad) {
  fail(
    "release.ps1 must load TAURI_SIGNING_PRIVATE_KEY from TAURI_SIGNING_PRIVATE_KEY_PATH (Tauri v2 ignores _PATH)",
  );
}
if (!/TAURI_SIGNING_PRIVATE_KEY_PASSWORD\s*=\s*""/.test(src)) {
  fail('release.ps1 must default TAURI_SIGNING_PRIVATE_KEY_PASSWORD to ""');
}
if (!src.includes("novashot-updater.key")) {
  fail("release.ps1 must name novashot-updater.key in the missing-key example");
}
const otherKeys = foreign(code, /[\w.-]+-updater\.key\b/gi, "novashot-updater.key");
if (otherKeys.length > 0) {
  fail(`release.ps1 must not point at another product's updater key: ${otherKeys.join(", ")}`);
}
if (code.includes("untrusted comment: minisign secret")) {
  fail("release.ps1 must not embed a minisign secret");
}

const pkgVersion = JSON.parse(read("package.json")).version;
const confVersion = JSON.parse(read("src-tauri/tauri.conf.json")).version;
const cargoMatch = read("src-tauri/Cargo.toml").match(/^\s*version\s*=\s*"([^"]+)"/m);
const cargoVersion = cargoMatch ? cargoMatch[1] : null;
if (!pkgVersion || !confVersion || !cargoVersion) {
  fail("unable to read the three product versions for the harness");
}

runHarness({ pkgVersion, confVersion, cargoVersion });
console.log("ok release");

function harnessEnv(overrides) {
  const env = { ...process.env };
  delete env.TAURI_SIGNING_PRIVATE_KEY;
  delete env.TAURI_SIGNING_PRIVATE_KEY_PATH;
  delete env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD;
  env.NODE_OPTIONS = `--require ${join(root, "scripts/force-ipv4.cjs")}`;
  return { ...env, ...overrides };
}

function output(result) {
  return `${result.stdout ?? ""}\n${result.stderr ?? ""}`;
}

function writeSpy(folder, name) {
  const marker = join(folder, `${name}-called.txt`);
  const ps1 = join(folder, `${name}.ps1`);
  const cmd = join(folder, `${name}.cmd`);
  const escaped = marker.replace(/'/g, "''");
  writeFileSync(
    ps1,
    `Set-Content -LiteralPath '${escaped}' -Value '${name}'\r\nexit 0\r\n`,
  );
  writeFileSync(
    cmd,
    `@echo off\r\necho ${name}> "${marker}"\r\nexit /b 0\r\n`,
  );
  return marker;
}

function plantMsi(cargoTarget, version, sigBody) {
  const bundle = join(cargoTarget, "release", "bundle", "msi");
  mkdirSync(bundle, { recursive: true });
  const msiName = `NovaShot_${version}_x64_en-US.msi`;
  const msi = join(bundle, msiName);
  const sig = `${msi}.sig`;
  writeFileSync(msi, Buffer.from("novashot-release-harness-msi"));
  writeFileSync(sig, sigBody);
  return { bundle, msi, sig, msiName };
}

function runRelease(args, envOverrides) {
  return spawnSync(
    "powershell.exe",
    [
      "-NoProfile",
      "-NonInteractive",
      "-ExecutionPolicy",
      "Bypass",
      "-File",
      scriptPath,
      ...args,
    ],
    {
      cwd: root,
      encoding: "utf8",
      env: harnessEnv(envOverrides),
      windowsHide: true,
      timeout: 20000,
    },
  );
}

function runHarness(versions) {
  const dir = mkdtempSync(join(tmpdir(), "ns-rel-"));
  try {
    testRefuseWithoutKey(dir, versions.pkgVersion);
    testVersionMismatch(dir, versions);
    testLatestJson(dir, versions.pkgVersion);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

function testRefuseWithoutKey(dir, version) {
  const spyFolder = join(dir, "bin-a");
  mkdirSync(spyFolder, { recursive: true });
  const markers = ["npx", "gh", "tauri"].map((name) => writeSpy(spyFolder, name));
  const cargoTarget = join(dir, "ct-a");
  const sigBody = "untrusted comment: signature from minisign secret key\nRWSfixtureA\n";
  plantMsi(cargoTarget, version, sigBody);

  const result = runRelease(["-Version", version, "-Notes", "ca-5.3-a"], {
    PATH: `${spyFolder};${process.env.PATH ?? ""}`,
    Path: `${spyFolder};${process.env.PATH ?? ""}`,
    CARGO_TARGET_DIR: cargoTarget,
  });
  const text = output(result);
  if (result.status === 0) {
    fail(
      `CA-5.3-a: without TAURI_SIGNING_PRIVATE_KEY(_PATH) must exit non-zero\n  ${text}`,
    );
  }
  if (!/TAURI_SIGNING_PRIVATE_KEY/.test(text)) {
    fail(`CA-5.3-a: missing-key message must name TAURI_SIGNING_PRIVATE_KEY\n  ${text}`);
  }
  if (!/novashot-updater\.key/.test(text)) {
    fail(`CA-5.3-a: missing-key message must example novashot-updater.key\n  ${text}`);
  }
  const called = markers.filter((m) => existsSync(m));
  if (called.length > 0) {
    fail(
      `CA-5.3-a: must not call tauri build nor gh release create (spies: ${called.join(", ")})`,
    );
  }
}

function testVersionMismatch(dir, versions) {
  const spyFolder = join(dir, "bin-b");
  mkdirSync(spyFolder, { recursive: true });
  const markers = ["npx", "gh", "tauri"].map((name) => writeSpy(spyFolder, name));
  const dummyKey = join(dir, "dummy-b.key");
  writeFileSync(
    dummyKey,
    "untrusted comment: minisign secret key\nRWRfixtureNovaShotReleasePrivateKeyMustNotLeakB\n",
  );

  const result = runRelease(["-Version", "9.9.9", "-SkipBuild"], {
    PATH: `${spyFolder};${process.env.PATH ?? ""}`,
    Path: `${spyFolder};${process.env.PATH ?? ""}`,
    TAURI_SIGNING_PRIVATE_KEY_PATH: dummyKey,
    CARGO_TARGET_DIR: join(dir, "ct-b"),
  });
  const text = output(result);
  if (result.status === 0) {
    fail(`CA-5.3-b: mismatched -Version must exit non-zero\n  ${text}`);
  }
  const required = [
    ["package.json", versions.pkgVersion],
    ["src-tauri/Cargo.toml", versions.cargoVersion],
    ["src-tauri/tauri.conf.json", versions.confVersion],
  ];
  for (const [path, value] of required) {
    if (!text.includes(path)) {
      fail(`CA-5.3-b: message must enumerate ${path}\n  ${text}`);
    }
    if (!text.includes(String(value))) {
      fail(`CA-5.3-b: message must show the value read from ${path} (${value})\n  ${text}`);
    }
  }
  const called = markers.filter((m) => existsSync(m));
  if (called.length > 0) {
    fail(`CA-5.3-b: must not call tauri/gh on a version mismatch (spies: ${called.join(", ")})`);
  }
}

function testLatestJson(dir, version) {
  const spyFolder = join(dir, "bin-c");
  mkdirSync(spyFolder, { recursive: true });
  const markers = ["npx", "gh", "tauri"].map((name) => writeSpy(spyFolder, name));
  const cargoTarget = join(dir, "ct-c");
  const sigTrimmed =
    "untrusted comment: signature from minisign secret key\nRWSfixtureNovaShotLatestSignature";
  const sigBody = `\r\n${sigTrimmed}  \r\n`;
  const { bundle } = plantMsi(cargoTarget, version, sigBody);
  const dummyKey = join(dir, "dummy-c.key");
  const privateBody =
    "untrusted comment: minisign secret key\nRWRfixtureNovaShotReleasePrivateKeyMustNotLeakC";
  writeFileSync(dummyKey, `${privateBody}\n`);

  const notes = "harness-latest-json";
  const result = runRelease(
    [
      "-Version",
      version,
      "-Notes",
      notes,
      "-Repo",
      "jeromebaudy64/nova-shot-releases",
      "-SkipBuild",
    ],
    {
      PATH: `${spyFolder};${process.env.PATH ?? ""}`,
      Path: `${spyFolder};${process.env.PATH ?? ""}`,
      TAURI_SIGNING_PRIVATE_KEY_PATH: dummyKey,
      CARGO_TARGET_DIR: cargoTarget,
    },
  );
  const text = output(result);
  if (result.status !== 0) {
    fail(`CA-5.3-c: SkipBuild latest.json generation must exit 0\n  ${text}`);
  }
  const called = markers.filter((m) => existsSync(m));
  if (called.length > 0) {
    fail(`CA-5.3-c: -SkipBuild must not call tauri/gh (spies: ${called.join(", ")})`);
  }

  const latestPath = join(bundle, "latest.json");
  if (!existsSync(latestPath)) {
    fail(`CA-5.3-c: latest.json missing at ${latestPath}`);
  }
  const raw = readFileSync(latestPath, "utf8");
  if (raw.charCodeAt(0) === 0xfeff) {
    fail("CA-5.3-c: latest.json must not start with a UTF-8 BOM");
  }
  let latest;
  try {
    latest = JSON.parse(raw);
  } catch (err) {
    fail(`CA-5.3-c: latest.json is not JSON: ${err}\n  ${raw}`);
  }
  if (latest.version !== version) {
    fail(`CA-5.3-c: latest.json version\n  got  ${latest.version}\n  want ${version}`);
  }
  if (latest.notes !== notes) {
    fail(`CA-5.3-c: latest.json notes\n  got  ${JSON.stringify(latest.notes)}\n  want ${notes}`);
  }
  if (typeof latest.pub_date !== "string" || !/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$/.test(latest.pub_date)) {
    fail(`CA-5.3-c: pub_date must be ISO-8601 Z, got ${JSON.stringify(latest.pub_date)}`);
  }
  const platforms = latest.platforms;
  if (!platforms || typeof platforms !== "object" || Array.isArray(platforms)) {
    fail("CA-5.3-c: platforms must be an object");
  }
  const keys = Object.keys(platforms);
  if (!(keys.length === 1 && keys[0] === "windows-x86_64")) {
    fail(
      `CA-5.3-c: platforms must have exactly windows-x86_64, got ${JSON.stringify(keys)}`,
    );
  }
  const win = platforms["windows-x86_64"];
  const wantUrl = `https://github.com/jeromebaudy64/nova-shot-releases/releases/download/v${version}/NovaShot_${version}_x64_en-US.msi`;
  if (win.url !== wantUrl) {
    fail(`CA-5.3-c: url\n  got  ${win.url}\n  want ${wantUrl}`);
  }
  if (!String(win.url).endsWith(`NovaShot_${version}_x64_en-US.msi`)) {
    fail(`CA-5.3-c: url must end with NovaShot_${version}_x64_en-US.msi`);
  }
  if (win.signature !== sigTrimmed) {
    fail(
      `CA-5.3-c: signature must equal the trimmed .sig\n  got  ${JSON.stringify(win.signature)}\n  want ${JSON.stringify(sigTrimmed)}`,
    );
  }
  if (raw.includes(privateBody) || raw.includes("RWRfixtureNovaShotReleasePrivateKeyMustNotLeakC")) {
    fail("CA-5.3-c: latest.json must not contain the signing private key");
  }
  if (/untrusted comment: minisign secret/.test(raw)) {
    fail("CA-5.3-c: latest.json must not contain a minisign secret comment");
  }
  const otherMsiInJson = foreign(raw, /\bNova[A-Za-z]*_/g, "NovaShot_");
  if (otherMsiInJson.length > 0) {
    fail(`CA-5.3-c: latest.json must not name another product's MSI: ${otherMsiInJson.join(", ")}`);
  }
}
