# NovaShot

NovaShot is a screenshot tool for Windows. Press `Alt+S`, pick an area, a window or a whole
screen, and the screenshot lands on the clipboard **in two forms at once**: the image and the
path of the file it was saved to. Paste into an email or a chat and you get the image; paste
into a terminal (for example a coding agent's prompt) and you get the path.

NovaShot runs on **Windows only** today. A macOS port is planned but not started: the
`novashot-macos` crate is a placeholder whose functions are not implemented.

## What it does

- **One global shortcut**, `Alt+S` by default (changeable in Settings). It freezes every
  screen under a neutral veil, so what you capture is what was on screen when you pressed.
- **Three modes** on the frozen screens:
  - **Area**: click and drag; the size is shown in physical pixels.
  - **Window**: `Space` switches to window mode (and back); hover a window, click to take it.
  - **Full screen**: `Enter` takes the screen under the pointer.
  - `Esc` cancels without touching the clipboard.
- **Clipboard in two forms**: the PNG image and the file path, written together. The file
  is written to NovaShot's temporary folder.
- **Floating widget** after each capture, in the corner of your choice: a thumbnail and the
  actions *Copy* (copies the image and path again), *Annotate*, *Save* (save dialog), and
  drag-out (drag the widget body into another app to drop the file). `Enter` annotates,
  `Esc` closes it.
- **Annotation editor**: arrow, rectangle, text and blur; six colors and three stroke
  widths; undo / redo; zoom (100 % is 1:1, up to 200 %, *Fit*). It opens at a fixed size,
  centered on the screen under the pointer. *Copy* puts the annotated image on the clipboard, *Save* writes it to the save folder without asking, *Save as…*
  opens a dialog, *Drag* drags the annotated file out, *Done* copies the annotated image and
  closes the editor.
- **Last 10**: the notification-area icon opens the ten most recent screenshots; hover an
  entry to copy, annotate or save it.
- **French and English** interface, switchable live in Settings.

## Shortcuts

| Where | Key | Action |
|---|---|---|
| Anywhere | `Alt+S` | Take a screenshot (the only global shortcut; can be changed) |
| Frozen screen | drag | Select an area |
| Frozen screen | `Space` | Toggle window mode |
| Frozen screen | `Enter` | Take the screen under the pointer |
| Frozen screen | `Esc` | Cancel |
| Widget | `Enter` | Annotate |
| Widget | `Esc` | Close the widget |
| Editor | `1` `2` `3` `4` | Arrow, Rectangle, Text, Blur |
| Editor | `Ctrl+Z` / `Ctrl+Shift+Z` | Undo / Redo |
| Editor | `Ctrl+C` | Copy the annotated image |
| Editor | `Ctrl+S` | Save as… |
| Editor | `Esc` | Close the editor |

The editor keys are fixed; they only act inside an annotation window.

## Settings

Open them from the notification-area icon (*Settings…*). The icon's menu also holds
*Last 10* and *Quit NovaShot*.

- **Language**: *Français* or *English*. Applies right away to every open NovaShot window, the
  notification-area menu and the window titles, without a restart. Until you choose, NovaShot
  follows the Windows display language: French for a French display language, English
  otherwise.
- **Shortcut**: the capture shortcut (*Change…* records a new one; combinations that would
  clash, such as `Ctrl+Alt` (AltGr) or a single key, are refused and the current shortcut
  stays active). The editor shortcuts are listed, not editable.
- **Destination**: the two-form clipboard is always on. Save folder (default
  `Pictures\NovaShot` in your user folder); file name pattern (default
  `Screenshot {date} at {time}` in English, `Capture {date} à {heure}` in French; a default
  pattern follows the language, a pattern you typed is never rewritten; `{date}`, `{time}`
  and `{heure}` are filled in both languages); open the
  editor after each capture (off by default); show the floating widget (on by default) and
  its corner (bottom left by default).
- **Format and quality**: PNG (default, lossless) or JPEG with three qualities; scale of the
  source screen or `@1x`.
- **Temporary folder**: every screenshot writes a file there, since a terminal can only paste
  a path to a file that exists. Settings show the current usage, *Reveal* the folder,
  purge files automatically after 24 h, 7 days (default) or 30 days, or *Purge now*. Files you
  saved elsewhere are never touched.
- **Updates**: check automatically at startup and every 30 minutes (can be turned off);
  *Install and restart* when a newer version is ready.

## Install

Download the MSI installer (`NovaShot_<version>_x64_en-US.msi`) from the
[releases page](https://github.com/jeromebaudy64/nova-shot-releases/releases) and run it. The
installer is per-machine and asks for elevation. The MSI is **not code-signed** yet: Windows
SmartScreen shows "Windows protected your PC" on first launch; choose *More info* then
*Run anyway*. Uninstalling keeps your settings and stack in `%APPDATA%\com.novashot.desktop`.

## Build from source

Prerequisites: Windows 10 or 11, [Node.js](https://nodejs.org) 20 or later, Rust stable with
the MSVC toolchain, and the [Tauri prerequisites for Windows](https://tauri.app/start/prerequisites/)
(Microsoft C++ Build Tools, WebView2).

```powershell
npm ci
npx tauri dev      # run in development; Alt+S opens the capture overlay
```

Installer build: `bundle.createUpdaterArtifacts` is on, so a plain `npx tauri build` needs the
release signing key. Without it, build the MSI with updater artifacts turned off:

```powershell
npx tauri build --config '{"bundle":{"createUpdaterArtifacts":false}}'
```

The MSI lands under `src-tauri\target\release\bundle\msi\` (or under `CARGO_TARGET_DIR` when
it is set). Packaging details, in French: [`docs/packaging.md`](docs/packaging.md).

## Gates

The checks below must all pass. The 18 `node scripts/check-*.mjs` scripts are structural
guards over the sources (design tokens, IPC wiring, settings, editor, packaging, translation
catalogs, and so on); they need no running app. The `cargo` commands run the Rust tests and
builds.

```bash
node scripts/check-ns-tokens.mjs
node scripts/check-scaffold.mjs
node scripts/check-hotkey.mjs
node scripts/check-drag.mjs
node scripts/check-select.mjs
node scripts/check-widget.mjs
node scripts/check-overlay.mjs
node scripts/check-modes.mjs
node scripts/check-window.mjs
node scripts/check-editor.mjs
node scripts/check-settings.mjs
node scripts/check-stack.mjs
node scripts/check-icons.mjs
node scripts/check-packaging.mjs
node scripts/check-updater.mjs
node scripts/check-release.mjs
node scripts/check-perf.mjs
node scripts/check-i18n.mjs
npx tsc --noEmit
npx eslint .
cargo test -p novashot-core
cargo test -p novashot-windows
cargo build -p novashot-windows --features wgc
cargo build -p novashot-windows --no-default-features
cargo test --manifest-path src-tauri/Cargo.toml --lib
cargo check --manifest-path src-tauri/Cargo.toml
```

Where to run them from:

| Commands | Directory |
|---|---|
| `node scripts/check-*.mjs`, `npx tsc`, `npx eslint` | repository root, after `npm ci` |
| `cargo test -p …`, `cargo build -p …` | `src-tauri/` (the Cargo workspace lives there) |
| the two `--manifest-path src-tauri/Cargo.toml` commands | repository root |

## Repository layout

- `src/`: the React 19 / TypeScript front end (overlays, widget, editor, settings, stack).
- `src-tauri/`: the Tauri 2 app (`src/`) and three crates: `novashot-core` (OS-agnostic
  traits and logic), `novashot-windows` (Windows capture, clipboard, files, windowing),
  `novashot-macos` (placeholder).
- `maquette/`: the three design mockups — Design System, Widget, App (`.dc.html`, readable in
  any browser) — and the NovaShot mark. The brand palette they quote is copied, exact, in the
  Design System.
  The design tokens in `src/tokens.css` are extracted from the Design System mockup by
  `node scripts/extract-ns-tokens.mjs`, never edited by hand.
- `scripts/`: the gates above, the token extractor, the tray-icon generator, the signing
  hook and the release script.

Code identifiers and doc comments are in English; inline comments and the docs under `docs/`
are in French.

## License

[MIT](LICENSE) © 2026 Digital Novator.
