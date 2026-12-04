import { readFileSync, existsSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const ds = readFileSync(join(root, "maquette/NovaShot Design System.dc.html"), "utf8");
const rootBlock = ds.match(/:root\s*\{([\s\S]*?)\n\s*\}/);
if (!rootBlock) { console.error("DS :root not found"); process.exit(1); }
const names = [...rootBlock[1].matchAll(/--ns-[a-z0-9-]+/g)].map(m => m[0]);
const unique = [...new Set(names)];
if (unique.length !== 112) {
  console.error(`expected 112 --ns-* in DS :root, got ${unique.length}`);
  process.exit(1);
}
const cssPath = join(root, "src/tokens.css");
if (!existsSync(cssPath)) { console.error("src/tokens.css missing"); process.exit(1); }
const css = readFileSync(cssPath, "utf8");
const got = [...new Set([...css.matchAll(/--ns-[a-z0-9-]+/g)].map(m => m[0]))];
const missing = unique.filter(n => !got.includes(n));
const extra = got.filter(n => !unique.includes(n));
if (missing.length || extra.length) {
  console.error(JSON.stringify({ missing, extra }, null, 2));
  process.exit(1);
}
console.log("ok 112");
