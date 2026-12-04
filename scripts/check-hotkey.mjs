import { readFileSync, readdirSync, statSync } from "node:fs";
import { dirname, extname, join, relative } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const fail = (msg) => {
  console.error(msg);
  process.exit(1);
};

const walkTs = (dir, acc = []) => {
  for (const name of readdirSync(dir)) {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) walkTs(p, acc);
    else if (extname(p) === ".ts" || extname(p) === ".tsx") acc.push(p);
  }
  return acc;
};

const srcFiles = walkTs(join(root, "src"));
if (srcFiles.length === 0) fail("no src/**/*.ts(x) files");

const forbidden = [
  ["globalShortcut", /globalShortcut/],
  ["plugin-global-shortcut", /plugin-global-shortcut/],
  ["register(", /\bregister\s*\(/],
];

for (const file of srcFiles) {
  const text = readFileSync(file, "utf8");
  const rel = relative(root, file).replaceAll("\\", "/");
  for (const [label, re] of forbidden) {
    if (re.test(text)) fail(`${rel} must not contain ${label}`);
  }
}

const pkg = JSON.parse(readFileSync(join(root, "package.json"), "utf8"));
const jsDeps = { ...pkg.dependencies, ...pkg.devDependencies };
if (jsDeps["@tauri-apps/plugin-global-shortcut"]) {
  fail("JS must not depend on @tauri-apps/plugin-global-shortcut");
}

const cargo = readFileSync(join(root, "src-tauri/Cargo.toml"), "utf8");
const pin = cargo.split(/\r?\n/).some(
  (line) =>
    line.includes("tauri-plugin-global-shortcut") && line.includes("2.3.2"),
);
if (!pin) {
  fail("src-tauri/Cargo.toml must depend on tauri-plugin-global-shortcut 2.3.2");
}

console.log("ok hotkey");
