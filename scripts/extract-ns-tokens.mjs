import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const dsPath = join(root, "maquette/NovaShot Design System.dc.html");
const ds = readFileSync(dsPath, "utf8");
const rootBlock = ds.match(/:root\s*\{([\s\S]*?)\n\s*\}/);
if (!rootBlock) {
  console.error("DS :root not found");
  process.exit(1);
}

const uncommented = rootBlock[1].replace(/\/\*[\s\S]*?\*\//g, "");
const decls = [...uncommented.matchAll(/--ns-[a-z0-9-]+\s*:\s*[^;]+;/g)].map((m) => {
  const text = m[0];
  const colon = text.indexOf(":");
  const name = text.slice(0, colon).trim();
  const value = text.slice(colon + 1).replace(/;$/, "").trim();
  return `  ${name}: ${value};`;
});

if (decls.length !== 112) {
  console.error(`expected 112 --ns-* declarations in DS :root, got ${decls.length}`);
  process.exit(1);
}

const outDir = join(root, "src");
mkdirSync(outDir, { recursive: true });
const css = [
  "/* generated — do not edit. source: maquette/NovaShot Design System.dc.html :root */",
  ":root {",
  ...decls,
  "}",
  "",
].join("\n");

writeFileSync(join(outDir, "tokens.css"), css, "utf8");
console.log("wrote src/tokens.css (112)");
