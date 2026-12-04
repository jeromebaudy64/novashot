import { readFileSync, existsSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const fail = (msg) => {
  console.error(msg);
  process.exit(1);
};
const read = (p) => readFileSync(join(root, p), "utf8");
const majorMinor = (v) => {
  const m = String(v).match(/(\d+)\.(\d+)/);
  return m ? { major: Number(m[1]), minor: Number(m[2]) } : null;
};

if (!existsSync(join(root, "src"))) fail("src/ missing");
if (!existsSync(join(root, "src-tauri"))) fail("src-tauri/ missing");

const pkg = JSON.parse(read("package.json"));
const react = majorMinor(pkg.dependencies?.react);
if (!react || react.major !== 19) {
  fail(`react must be 19.x, got ${pkg.dependencies?.react}`);
}
if (!pkg.devDependencies?.typescript) fail("typescript missing");
if (!pkg.devDependencies?.vite) fail("vite missing");
if (pkg.scripts?.tauri !== "tauri") fail("scripts.tauri must be 'tauri' (npx tauri build)");
const cli = majorMinor(pkg.devDependencies?.["@tauri-apps/cli"]);
if (!cli || cli.major !== 2 || cli.minor < 11) {
  fail(`@tauri-apps/cli must be 2.11+, got ${pkg.devDependencies?.["@tauri-apps/cli"]}`);
}

const cargo = read("src-tauri/Cargo.toml");
const tauriVer = cargo.match(/^\s*tauri\s*=\s*\{[^}]*version\s*=\s*"([^"]+)"/m);
if (!tauriVer) fail("tauri dependency missing in src-tauri/Cargo.toml");
const tv = majorMinor(tauriVer[1]);
if (!tv || tv.major !== 2 || tv.minor < 11) {
  fail(`tauri crate must be 2.11+, got ${tauriVer[1]}`);
}

const css = read("src/tokens.css");
if (!/--ns-bg\s*:\s*#08090b\b/i.test(css)) fail("--ns-bg must be #08090b in src/tokens.css");

const app = read("src/App.tsx");
if (!/var\(--ns-bg\)/.test(app)) fail("App.tsx must paint with var(--ns-bg)");
if ((app.match(/<button\b/g) || []).length !== 1) fail("expected exactly 1 button in App.tsx");
// Le libellé du banc vient du catalogue : le bouton rend `t.bench.title`, qui vaut « Banc »
// en français (« Bench » en anglais).
if (!/\bt\.bench\.title\b/.test(app)) fail("bench button must mention Banc (t.bench.title)");
if (!/bench:\s*\{\s*title:\s*"Banc",/.test(read("src/i18n.ts"))) {
  fail('the catalogue must name the bench "Banc" in French (bench.title)');
}
for (const leak of ["overlay", "widget", "éditeur", "editeur", "annotat"]) {
  if (new RegExp(leak, "i").test(app)) fail(`product UI leak in App.tsx: ${leak}`);
}

const indexCss = read("src/index.css");
if (!/\.ns-shell\s*\{[^}]*background:\s*var\(--ns-bg\)/s.test(indexCss)) {
  fail(".ns-shell must use background: var(--ns-bg)");
}

const conf = JSON.parse(read("src-tauri/tauri.conf.json"));
const windows = conf.app?.windows;
if (!Array.isArray(windows) || windows.length !== 1) {
  fail(`expected exactly 1 tauri window, got ${windows?.length}`);
}
if (String(windows[0].backgroundColor).toLowerCase() !== "#08090b") {
  fail(`window backgroundColor must be #08090b, got ${windows[0].backgroundColor}`);
}
if (conf.productName !== "NovaShot") fail(`productName must be NovaShot, got ${conf.productName}`);
if (conf.identifier !== "com.novashot.desktop") {
  fail(`identifier must be com.novashot.desktop, got ${conf.identifier}`);
}

const lib = read("src-tauri/src/lib.rs");
if (/WebviewWindow|create_overlay|create_widget/.test(lib)) {
  fail("product window API in src-tauri/src/lib.rs (lot 0.1 forbids overlay/widget)");
}

console.log("ok scaffold");
