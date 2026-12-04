import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const fail = (msg) => {
  console.error(msg);
  process.exit(1);
};
const read = (p) => readFileSync(join(root, p), "utf8");

const app = read("src/App.tsx");
if (!/\bonMouseDown\b/.test(app)) {
  fail("src/App.tsx must have onMouseDown");
}
if (!/invoke\(\s*["']start_drag_out["']/.test(app)) {
  fail('src/App.tsx must invoke("start_drag_out")');
}
const buttonOpen = app.match(/<button\b[^>]*>/);
if (buttonOpen && /\bonClick\b/.test(buttonOpen[0])) {
  fail("drag bench button must not keep onClick (mousedown/click conflict)");
}

const cargo = read("src-tauri/Cargo.toml");
const pin = cargo.split(/\r?\n/).some(
  (line) => line.includes("tauri-plugin-drag") && line.includes("2.1.1"),
);
if (!pin) {
  fail("src-tauri/Cargo.toml must depend on tauri-plugin-drag 2.1.1");
}

const conf = JSON.parse(read("src-tauri/tauri.conf.json"));
const dde = conf.app?.windows?.[0]?.dragDropEnabled;
if (typeof dde !== "boolean") {
  fail("tauri.conf.json window must set dragDropEnabled explicitly");
}

console.log("ok drag");
