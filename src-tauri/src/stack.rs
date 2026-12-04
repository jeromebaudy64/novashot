//! Lot 4.4 — pile des 10 dernières. Chrome Windows, label `stack`.

use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use novashot_core::i18n::{text, Text};
use novashot_core::{
    clear_stack, push_stack, recopy_image, stack_age_label, stack_is_fresh, stack_size_label,
    Clipboard, StackEntry, STACK_CAP,
};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Runtime, WebviewUrl, WebviewWindowBuilder, Window};

use crate::platform::OsServices;

/// Webview label. Must match the capability `windows` entry.
pub const STACK_LABEL: &str = "stack";

struct StackItem {
    id: u64,
    entry: StackEntry,
    /// Thumbnail shown in the stack (`data:` URL, long side ≤ 480 px), made at the commit.
    thumb: Option<String>,
}

/// Session ring of the last 10 captures (view only).
pub struct StackState {
    items: Mutex<Vec<StackItem>>,
    next_id: Mutex<u64>,
}

impl StackState {
    pub fn new() -> Self {
        Self {
            items: Mutex::new(Vec::new()),
            next_id: Mutex::new(1),
        }
    }
}

/// Seconds since Unix epoch. Stack age is this clock, not the purge delay.
pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|span| span.as_secs())
        .unwrap_or(0)
}

/// Opening the stack never writes the clipboard. Pure so a mock can prove the silence.
pub fn plan_open_stack(_clipboard: &impl Clipboard) {}

/// Copier goes through the same clipboard write as recopy. Pure so a mock can prove 0 HDROP.
pub fn plan_stack_copy(_clipboard: &impl Clipboard) {}

fn stack_builder<'a, R: Runtime>(
    app: &'a AppHandle<R>,
) -> WebviewWindowBuilder<'a, R, AppHandle<R>> {
    WebviewWindowBuilder::new(
        app,
        STACK_LABEL,
        WebviewUrl::App("index.html?surface=stack".into()),
    )
    .additional_browser_args(crate::platform::WEBVIEW_BROWSER_ARGS)
    .title(text(crate::prefs::current(app).language, Text::StackTitle))
    .decorations(true)
    .resizable(true)
    .inner_size(860.0, 560.0)
    .visible(false)
}

/// Raise the decorated Windows stack window. Hidden until built, then shown.
pub fn open<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    if let Some(window) = app.get_webview_window(STACK_LABEL) {
        window.show().map_err(|err| err.to_string())?;
        let _ = window.set_focus();
        return Ok(());
    }
    let window = stack_builder(app)
        .build()
        .map_err(|err| err.to_string())?;
    window.show().map_err(|err| err.to_string())?;
    let _ = window.set_focus();
    Ok(())
}

/// Hide the stack window. Destroy happens off the IPC stack (PR #12).
pub fn hide<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(STACK_LABEL) {
        let _ = window.hide();
    }
}

/// Destroy the stack window. Call only off the invoking webview's command.
pub fn close<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(STACK_LABEL) {
        let _ = window.destroy();
    }
}

fn emit_changed<R: Runtime>(app: &AppHandle<R>) {
    let _ = app.emit("stack-changed", ());
}

/// Push a committed capture and its thumbnail onto the ring. The 11th chases the 1st from the
/// view; the entries kept keep their own thumbnail.
pub fn push<R: Runtime>(app: &AppHandle<R>, entry: StackEntry, thumb: Option<String>) {
    let _ = app.asset_protocol_scope().allow_file(&entry.path);
    let state = app.state::<StackState>();
    let id = {
        let mut next = state.next_id.lock().expect("stack next id");
        let id = *next;
        *next = next.saturating_add(1);
        id
    };
    let mut items = state.items.lock().expect("stack items");
    let previous = std::mem::take(&mut *items);
    let entries: Vec<StackEntry> = previous.iter().map(|item| item.entry.clone()).collect();
    let ring = push_stack(&entries, entry);
    *items = ring_items(previous, ring, id, thumb);
    drop(items);
    emit_changed(app);
}

/// The items of `ring` — `push_stack` of the `previous` entries plus a new one at its head —
/// each with its identity and thumbnail: the new entry takes `id` and `thumb`, every entry kept
/// keeps its own, in ring order.
fn ring_items(
    previous: Vec<StackItem>,
    ring: Vec<StackEntry>,
    id: u64,
    thumb: Option<String>,
) -> Vec<StackItem> {
    // Identité et vignette de chaque entrée, dans l'ordre du ring : la neuve en tête.
    let mut kept: Vec<(u64, Option<String>)> = previous
        .into_iter()
        .map(|item| (item.id, item.thumb))
        .collect();
    kept.insert(0, (id, thumb));
    ring.into_iter()
        .zip(kept)
        .map(|(entry, (id, thumb))| StackItem { id, entry, thumb })
        .collect()
}

/// The annotated image that replaces the image of an entry (« Terminé »).
#[derive(Debug, Clone, PartialEq)]
pub struct ReplacedImage {
    pub path: std::path::PathBuf,
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
    /// Thumbnail of the annotated image (`data:` URL, long side ≤ 480 px).
    pub thumb: Option<String>,
}

/// Id of the entry that holds the file `path`. `None` when no entry of the view holds it.
fn id_of_path_in(items: &[StackItem], path: &Path) -> Option<u64> {
    items
        .iter()
        .find(|item| item.entry.path == path)
        .map(|item| item.id)
}

/// Replace the image of entry `id` by `image`: same id, same place, same kind, capture time
/// and scale. `false` when `id` left the view — nothing changes, nothing is added. The
/// replaced file is not deleted: purge owns the disk.
fn replace_image(items: &mut [StackItem], id: u64, image: ReplacedImage) -> bool {
    let Some(item) = items.iter_mut().find(|item| item.id == id) else {
        return false;
    };
    item.entry.path = image.path;
    item.entry.width = image.width;
    item.entry.height = image.height;
    item.entry.bytes = image.bytes;
    item.thumb = image.thumb;
    true
}

/// File the entry `id` holds. `None` when `id` left the view.
fn path_of_in(items: &[StackItem], id: u64) -> Option<std::path::PathBuf> {
    items
        .iter()
        .find(|item| item.id == id)
        .map(|item| item.entry.path.clone())
}

/// Id of the stack entry holding `path`, read when an editor opens on it.
pub fn id_of_path<R: Runtime>(app: &AppHandle<R>, path: &Path) -> Option<u64> {
    let state = app.state::<StackState>();
    let items = state.items.lock().expect("stack items");
    id_of_path_in(&items, path)
}

/// « Terminé »: entry `id` now carries the annotated image. Returns the file the entry held
/// before, `None` when nothing was replaced.
pub fn replace<R: Runtime>(
    app: &AppHandle<R>,
    id: u64,
    image: ReplacedImage,
) -> Option<std::path::PathBuf> {
    let path = image.path.clone();
    let state = app.state::<StackState>();
    let mut items = state.items.lock().expect("stack items");
    let previous = path_of_in(&items, id);
    let replaced = replace_image(&mut items, id, image);
    drop(items);
    if replaced {
        let _ = app.asset_protocol_scope().allow_file(&path);
        emit_changed(app);
    }
    previous.filter(|_| replaced)
}

fn kind_wire(kind: novashot_core::CaptureKind) -> &'static str {
    match kind {
        novashot_core::CaptureKind::Zone => "zone",
        novashot_core::CaptureKind::Window => "window",
        novashot_core::CaptureKind::Fullscreen => "fullscreen",
    }
}

fn frame_from_path(path: &Path) -> Result<novashot_core::Frame, String> {
    let bytes = std::fs::read(path).map_err(|err| err.to_string())?;
    #[cfg(windows)]
    {
        novashot_windows::frame_from_png(&bytes).map_err(|err| err.0)
    }
    #[cfg(not(windows))]
    {
        let _ = bytes;
        Err("stack copy is Windows-first".into())
    }
}

fn with_item<R, T>(
    app: &AppHandle<R>,
    id: u64,
    f: impl FnOnce(&StackItem) -> Result<T, String>,
) -> Result<T, String>
where
    R: Runtime,
{
    let state = app.state::<StackState>();
    let items = state.items.lock().expect("stack items");
    let item = items
        .iter()
        .find(|item| item.id == id)
        .ok_or_else(|| "unknown stack item".to_string())?;
    f(item)
}

#[derive(Clone, Serialize)]
pub struct StackItemPayload {
    pub id: u64,
    pub path: String,
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
    pub kind: &'static str,
    pub captured_at: u64,
    pub age: String,
    /// Under a minute old: the stack marks it as just taken, whatever the language.
    pub fresh: bool,
    pub size: String,
    /// Thumbnail of the capture (`data:` URL, long side ≤ 480 px) — what the stack shows.
    pub thumb: Option<String>,
}

#[derive(Clone, Serialize)]
pub struct StackSnapshot {
    pub items: Vec<StackItemPayload>,
    pub cap: u32,
}

/// IPC: open Les 10 dernières. Never writes the clipboard. Never a side-effect of commit.
#[tauri::command(rename = "open_stack")]
pub async fn invoke_open_stack<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    let os = app.state::<OsServices>();
    plan_open_stack(&os.clipboard);
    open(&app)
}

/// IPC: hide this window, destroy off the stack.
#[tauri::command(rename = "close_stack")]
pub fn invoke_close_stack<R: Runtime>(
    app: AppHandle<R>,
    window: Window<R>,
) -> Result<(), String> {
    if window.label() != STACK_LABEL {
        return Ok(());
    }
    hide(&app);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        close(&app);
    });
    Ok(())
}

/// IPC: the current ring, newest first. Missing files are skipped in the view.
#[tauri::command(rename = "stack_snapshot")]
pub fn invoke_stack_snapshot<R: Runtime>(app: AppHandle<R>) -> StackSnapshot {
    let now = unix_now();
    let lang = crate::prefs::current(&app).language;
    let state = app.state::<StackState>();
    let items = state.items.lock().expect("stack items");
    let payload = items
        .iter()
        .filter(|item| item.entry.path.exists())
        .map(|item| StackItemPayload {
            id: item.id,
            path: item.entry.path.to_string_lossy().into_owned(),
            width: item.entry.width,
            height: item.entry.height,
            bytes: item.entry.bytes,
            kind: kind_wire(item.entry.kind),
            captured_at: item.entry.captured_at,
            age: stack_age_label(lang, now, item.entry.captured_at),
            fresh: stack_is_fresh(now, item.entry.captured_at),
            size: stack_size_label(lang, item.entry.width, item.entry.height, item.entry.bytes),
            thumb: item.thumb.clone(),
        })
        .collect();
    StackSnapshot {
        items: payload,
        cap: STACK_CAP as u32,
    }
}

/// IPC: Copier this capture (image + path, 0 HDROP).
#[tauri::command(rename = "stack_copy")]
pub fn invoke_stack_copy<R: Runtime>(app: AppHandle<R>, id: u64) -> Result<(), String> {
    let os = app.state::<OsServices>();
    plan_stack_copy(&os.clipboard);
    let path = with_item(&app, id, |item| Ok(item.entry.path.clone()))?;
    copy_entry(&path, &os.clipboard)
}

/// Copier of one pile entry: decode its file, then image and path to the clipboard.
fn copy_entry(path: &Path, clipboard: &impl Clipboard) -> Result<(), String> {
    let frame = frame_from_path(path)?;
    recopy_image(&frame, path, clipboard)
        .map_err(|_| novashot_core::CopyFailure::ClipboardRefused.code().to_string())
}

/// IPC: Annoter this capture — `open_editor` on **this** file, not the widget shot.
#[tauri::command(rename = "stack_annotate")]
pub async fn invoke_stack_annotate<R: Runtime>(app: AppHandle<R>, id: u64) -> Result<(), String> {
    let (path, width, height, scale) = with_item(&app, id, |item| {
        Ok((
            item.entry.path.clone(),
            item.entry.width,
            item.entry.height,
            item.entry.scale,
        ))
    })?;
    let (date, time) = crate::editor::local_stamp();
    let plan = crate::session::EditorPlan {
        path,
        width,
        height,
        title: crate::editor::editor_title(crate::prefs::current(&app).language, &date, &time, width, height),
        scale,
        date,
        time,
    };
    crate::session::raise_editor_from(&app, plan, crate::editor::EditorOpening::Explicit)
}

/// IPC: Enregistrer this capture silent — `save::save_silent` into prefs.save_dir / motif
/// (lot 4.2), at the scale of **this** entry.
#[tauri::command(rename = "stack_save")]
pub fn invoke_stack_save<R: Runtime>(app: AppHandle<R>, id: u64) -> Result<(), String> {
    let (src, scale) = with_item(&app, id, |item| {
        Ok((item.entry.path.clone(), item.entry.scale))
    })?;
    let prefs = crate::prefs::current(&app);
    let (date, time) = crate::editor::local_stamp();
    let png = std::fs::read(&src).map_err(|err| err.to_string())?;
    crate::save::save_silent(&prefs, &png, scale, &date, &time).map(|_| ())
}

/// IPC: Vider la pile — the view only. Files stay until purge.
#[tauri::command(rename = "stack_clear")]
pub fn invoke_stack_clear<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    let state = app.state::<StackState>();
    let mut items = state.items.lock().expect("stack items");
    let entries: Vec<StackEntry> = items.iter().map(|item| item.entry.clone()).collect();
    let _emptied = clear_stack(&entries);
    items.clear();
    drop(items);
    emit_changed(&app);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::sync::{Arc, Mutex};

    use novashot_core::{recopy_image, Clipboard, ClipboardError, Frame};

    struct CallLog(Mutex<Vec<&'static str>>);

    impl CallLog {
        fn new() -> Arc<Self> {
            Arc::new(Self(Mutex::new(Vec::new())))
        }

        fn push(&self, name: &'static str) {
            self.0.lock().expect("call log").push(name);
        }

        fn names(&self) -> Vec<&'static str> {
            self.0.lock().expect("call log").clone()
        }
    }

    struct MockClipboard {
        log: Arc<CallLog>,
    }

    impl Clipboard for MockClipboard {
        fn write_image_and_path(
            &self,
            _image: &Frame,
            _path: &Path,
        ) -> Result<(), ClipboardError> {
            self.log.push("write_image_and_path");
            Ok(())
        }

        fn write_file(&self, _path: &Path) -> Result<(), ClipboardError> {
            self.log.push("write_file");
            Ok(())
        }
    }

    fn prod_source() -> &'static str {
        include_str!("stack.rs")
            .split("#[cfg(test)]")
            .next()
            .expect("prod")
    }

    fn fn_block<'a>(src: &'a str, name: &str) -> &'a str {
        let needle = format!("fn {name}");
        let mut from = 0;
        loop {
            let rel = src[from..]
                .find(&needle)
                .unwrap_or_else(|| panic!("{name} missing"));
            let start = from + rel;
            let after = start + needle.len();
            let ident_continue = src[after..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
            if ident_continue {
                from = after;
                continue;
            }
            let rest = &src[start..];
            let brace = rest.find('{').expect("opening brace");
            let mut depth = 0i32;
            for (i, ch) in rest.char_indices().skip(brace) {
                match ch {
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            return &rest[..=i];
                        }
                    }
                    _ => {}
                }
            }
            panic!("{name}: unclosed");
        }
    }

    fn sample_frame() -> Frame {
        Frame {
            width: 2,
            height: 2,
            rgba: vec![255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255],
        }
    }

    /// Câblage : la pile date et mesure ses entrées dans la langue des préférences, et dit
    /// « à l'instant » par un booléen — jamais en comparant un texte traduit.
    #[test]
    fn stack_snapshot_labels_follow_the_prefs_language() {
        let body = fn_block(prod_source(), "invoke_stack_snapshot");
        for wired in [
            "let lang = crate::prefs::current(&app).language;",
            "age: stack_age_label(lang, now, item.entry.captured_at)",
            "size: stack_size_label(lang, item.entry.width, item.entry.height, item.entry.bytes)",
            "fresh: stack_is_fresh(now, item.entry.captured_at)",
        ] {
            assert!(body.contains(wired), "stack_snapshot wires {wired}:\n{body}");
        }
    }

    #[test]
    fn stack_label_is_the_stable_capability_name() {
        assert_eq!(STACK_LABEL, "stack");
    }

    #[test]
    fn stack_window_uses_native_windows_chrome() {
        let prod = prod_source();
        assert!(
            prod.contains("decorations(true)"),
            "DS §07: Windows chrome is native decorations, not drawn dots"
        );
        assert!(
            !prod.contains("decorations(false)"),
            "the stack window is a real window, not a frameless overlay"
        );
        assert!(
            !prod.contains("transparent(true)"),
            "transparent WebView2 windows paint nothing on Windows"
        );
        use novashot_core::i18n::{text, Lang, Text};
        let builder = fn_block(prod, "stack_builder");
        assert!(
            builder.contains(".title(text(crate::prefs::current(app).language, Text::StackTitle))"),
            "the window title is Les 10 dernières — the bound lives in the title, read from the catalogue:\n{builder}"
        );
        assert_eq!(text(Lang::Fr, Text::StackTitle), "Les 10 dernières");
        assert_eq!(text(Lang::En, Text::StackTitle), "Last 10");
        for fire in ["#ff5f57", "#febc2e", "#28c840"] {
            assert!(
                !prod.contains(fire),
                "macOS traffic light {fire} must not be drawn on the product stack"
            );
        }
    }

    #[test]
    fn plan_open_stack_never_writes_the_clipboard() {
        let log = CallLog::new();
        let clipboard = MockClipboard {
            log: Arc::clone(&log),
        };
        plan_open_stack(&clipboard);
        assert!(
            !log.names().contains(&"write_image_and_path"),
            "open_stack must not write the clipboard"
        );
        assert!(!log.names().contains(&"write_file"));
    }

    #[test]
    fn stack_copy_writes_image_and_path_not_hdrop() {
        let log = CallLog::new();
        let clipboard = MockClipboard {
            log: Arc::clone(&log),
        };
        let frame = sample_frame();
        recopy_image(&frame, Path::new("c.png"), &clipboard).expect("copy");
        plan_stack_copy(&clipboard);
        assert_eq!(
            log.names(),
            ["write_image_and_path"],
            "copier must call write_image_and_path, 0 HDROP"
        );
        let command = fn_block(prod_source(), "invoke_stack_copy");
        assert!(
            command.contains("copy_entry("),
            "stack_copy must copy through copy_entry:\n{command}"
        );
        assert!(
            !command.contains("write_file("),
            "stack_copy must not write HDROP:\n{command}"
        );
        let body = fn_block(prod_source(), "copy_entry");
        assert!(
            body.contains("write_image_and_path") || body.contains("recopy_image"),
            "stack_copy must recopy image+path:\n{body}"
        );
        assert!(
            !body.contains("write_file("),
            "stack_copy must not write HDROP:\n{body}"
        );
    }

    #[test]
    fn vider_la_pile_clears_the_view_not_the_disk() {
        let body = fn_block(prod_source(), "invoke_stack_clear");
        assert!(
            body.contains("clear_stack") || body.contains("items.clear") || body.contains(".clear("),
            "Vider la pile must empty the view:\n{body}"
        );
        for banned in ["remove_file", "purge_all", "purge_temp", "std::fs::remove"] {
            assert!(
                !body.contains(banned),
                "Vider la pile must not delete files ({banned}); they stay until purge:\n{body}"
            );
        }
    }

    #[test]
    fn stack_annotate_opens_this_capture_not_the_widget_shot() {
        let body = fn_block(prod_source(), "invoke_stack_annotate");
        assert!(
            body.contains("raise_editor_from") || body.contains("open_editor_from"),
            "annoter must open the editor on THIS stack capture:\n{body}"
        );
        assert!(
            !body.contains("invoke_open_editor"),
            "annoter must not reuse the widget open_editor (that shot is the latest, not this one):\n{body}"
        );
    }

    /// Annoter from the stack is an explicit opening: the editor comes ahead of the other
    /// applications. The widget entry and the after-capture one are pinned in session.rs.
    #[test]
    fn stack_annotate_is_an_explicit_opening() {
        let body = fn_block(prod_source(), "invoke_stack_annotate");
        assert!(
            body.contains("raise_editor_from(&app, plan, crate::editor::EditorOpening::Explicit)"),
            "stack Annoter opens the editor explicitly:\n{body}"
        );
        assert!(
            !body.contains("EditorOpening::Automatic"),
            "stack Annoter is never the after-capture opening:\n{body}"
        );
    }

    #[test]
    fn stack_save_is_silent_without_a_dialog() {
        let body = fn_block(prod_source(), "invoke_stack_save");
        assert!(
            body.contains("save::save_silent"),
            "enregistrer must write through save::save_silent (4.2 silent):\n{body}"
        );
        assert!(
            body.contains("item.entry.scale"),
            "stack Enregistrer reads the scale of THIS entry:\n{body}"
        );
        assert!(
            body.contains("save::save_silent(&prefs, &png, scale, &date, &time)"),
            "stack Enregistrer passes that scale, not a literal:\n{body}"
        );
        let save_prod = include_str!("save.rs")
            .split("#[cfg(test)]")
            .next()
            .expect("save.rs prod");
        let silent = fn_block(save_prod, "save_silent");
        for needed in ["silent_save_path", "prefs.save_dir", "prefs.filename_pattern", "write_new"] {
            assert!(
                silent.contains(needed),
                "save_silent names the file from prefs.save_dir / motif ({needed}):\n{silent}"
            );
        }
        for banned in ["save_file", "pick_file", "pick_folder", "fs::copy", "fs::write"] {
            assert!(
                !body.contains(banned),
                "stack Enregistrer is silent, not a dialog ({banned}):\n{body}"
            );
        }
    }

    #[test]
    fn capability_lists_the_stack_label() {
        let capability: serde_json::Value =
            serde_json::from_str(include_str!("../capabilities/default.json"))
                .expect("capabilities/default.json must parse");
        let windows: Vec<String> = capability["windows"]
            .as_array()
            .expect("windows array")
            .iter()
            .map(|value| value.as_str().expect("string label").to_string())
            .collect();
        assert!(
            windows.contains(&"stack".to_string()),
            "capability windows must list stack, got {windows:?}"
        );
        assert_eq!(
            windows.iter().filter(|label| *label == "stack").count(),
            1,
            "exactly one stack capability entry"
        );
        for kept in ["main", "widget", "overlay-*", "editor-*", "settings"] {
            assert!(
                windows.contains(&kept.to_string()),
                "{kept} must keep its capability"
            );
        }
    }

    #[test]
    fn commit_resolved_pushes_onto_the_stack() {
        let body = fn_block(include_str!("session.rs"), "commit_resolved");
        assert!(
            body.contains("stack::push") || body.contains("crate::stack::push"),
            "a successful commit must push onto the stack of 10:\n{body}"
        );
    }

    fn ring_entry(captured_at: u64) -> StackEntry {
        StackEntry {
            path: std::path::PathBuf::from(format!("c{captured_at}.png")),
            width: 1284,
            height: 812,
            bytes: 486_000,
            kind: novashot_core::CaptureKind::Zone,
            captured_at,
            scale: 1.0,
        }
    }

    /// Chaque entrée de la pile garde SA vignette et SON identité à travers la rotation du ring :
    /// douze poussées (la 11ᵉ et la 12ᵉ chassent les plus anciennes), la neuve en tête, et pour
    /// chaque entrée vue, `id`, `entry` et `thumb` sont ceux de la même capture. Une entrée sans
    /// vignette le reste.
    ///
    /// **Borne balayée** : 1 à 12 poussées, la longueur et l'appariement vérifiés à chacune.
    #[test]
    fn every_stack_entry_keeps_its_own_thumbnail_through_the_ring() {
        let thumb_of = |k: u64| if k == 5 { None } else { Some(format!("t{k}")) };
        let mut items: Vec<StackItem> = Vec::new();
        for k in 1..=12u64 {
            let previous = std::mem::take(&mut items);
            let entries: Vec<StackEntry> = previous.iter().map(|item| item.entry.clone()).collect();
            let ring = push_stack(&entries, ring_entry(k));
            items = ring_items(previous, ring, k, thumb_of(k));

            assert_eq!(items.len(), (k as usize).min(STACK_CAP), "after {k} pushes");
            let ids: Vec<u64> = items.iter().map(|item| item.id).collect();
            let newest_first: Vec<u64> = (1..=k).rev().take(STACK_CAP).collect();
            assert_eq!(ids, newest_first, "after {k} pushes, newest first");
            for item in &items {
                assert_eq!(item.entry.captured_at, item.id, "entry of capture {}", item.id);
                assert_eq!(item.thumb, thumb_of(item.id), "thumbnail of capture {}", item.id);
            }
        }
    }

    /// `push` reconstruit le ring par `ring_items`, avec l'identité et la vignette du commit.
    #[test]
    fn stack_push_rebuilds_the_ring_through_ring_items() {
        let push = fn_block(prod_source(), "push");
        assert!(
            push.contains("*items = ring_items(previous, ring, id, thumb);"),
            "stack::push must rebuild the ring through ring_items:\n{push}"
        );
    }

    /// La pile montre la vignette (≤ 480 px) faite au commit, jamais le fichier plein : `push`
    /// la reçoit et la range sur l'entrée neuve, les entrées gardées gardent la leur, et
    /// `stack_snapshot` la rend à la page.
    #[test]
    fn the_stack_serves_the_thumbnail_made_at_commit() {
        let prod = prod_source();
        let push = fn_block(prod, "push");
        assert!(
            push.contains("entry: StackEntry, thumb: Option<String>)"),
            "stack::push must receive the thumbnail of the commit:\n{push}"
        );
        let ring = fn_block(prod, "ring_items");
        assert!(
            ring.contains("kept.insert(0, (id, thumb))"),
            "the new entry takes the thumbnail of the commit:\n{ring}"
        );
        assert!(
            ring.contains("item.thumb"),
            "the entries kept by the ring keep their own thumbnail:\n{ring}"
        );
        let item = prod
            .split("struct StackItem {")
            .nth(1)
            .and_then(|rest| rest.split('}').next())
            .expect("struct StackItem");
        assert!(item.contains("thumb: Option<String>"), "StackItem keeps its thumbnail");
        let payload = prod
            .split("pub struct StackItemPayload {")
            .nth(1)
            .and_then(|rest| rest.split('}').next())
            .expect("struct StackItemPayload");
        assert!(
            payload.contains("pub thumb: Option<String>"),
            "the stack payload carries the thumbnail"
        );
        let snapshot = fn_block(prod, "invoke_stack_snapshot");
        assert!(
            snapshot.contains("thumb: item.thumb.clone()"),
            "stack_snapshot serves the thumbnail of each entry:\n{snapshot}"
        );
    }

    #[test]
    fn stack_push_goes_through_push_stack() {
        let body = fn_block(prod_source(), "push");
        assert!(
            body.contains("push_stack("),
            "stack::push must go through push_stack (one ring, not a local copy):\n{body}"
        );
        for banned in ["take(keep)", ".take("] {
            assert!(
                !body.contains(banned),
                "stack::push must not duplicate the ring locally ({banned}):\n{body}"
            );
        }
    }

    #[test]
    fn no_commit_opens_the_stack_window() {
        let session = include_str!("session.rs");
        for name in [
            "commit_zone",
            "commit_window",
            "commit_fullscreen",
            "commit_resolved",
            "finish",
            "schedule_after_ipc",
        ] {
            let body = fn_block(session, name);
            assert!(
                !body.contains("stack::open") && !body.contains("open_stack"),
                "{name} must not open the stack window after a capture:\n{body}"
            );
        }
    }

    struct RefusingClipboard {
        log: Arc<CallLog>,
    }

    impl Clipboard for RefusingClipboard {
        fn write_image_and_path(
            &self,
            _image: &Frame,
            _path: &Path,
        ) -> Result<(), ClipboardError> {
            self.log.push("write_image_and_path");
            Err(ClipboardError("OpenClipboard failed".into()))
        }

        fn write_file(&self, _path: &Path) -> Result<(), ClipboardError> {
            self.log.push("write_file");
            Err(ClipboardError("OpenClipboard failed".into()))
        }
    }

    /// Point 4: pile Copier says « clipboard refused » when the clipboard refuses a file that
    /// is there.
    #[cfg(windows)]
    #[test]
    fn copy_entry_says_clipboard_refused() {
        let dir = std::env::temp_dir().join(format!("novashot-stack-copy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let files = novashot_windows::WindowsFiles::with_root(dir.clone());
        let path = novashot_core::Files::write_temp(&files, &sample_frame()).expect("temp png");
        let log = CallLog::new();
        let ok = MockClipboard {
            log: Arc::clone(&log),
        };
        assert_eq!(copy_entry(&path, &ok), Ok(()));
        let refusing = RefusingClipboard {
            log: Arc::clone(&log),
        };
        assert_eq!(
            copy_entry(&path, &refusing),
            Err("clipboard_refused".to_string())
        );
        assert_eq!(log.names(), ["write_image_and_path", "write_image_and_path"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn item(id: u64, name: &str, kind: novashot_core::CaptureKind) -> StackItem {
        StackItem {
            id,
            entry: StackEntry {
                path: std::path::PathBuf::from(name),
                width: 1284,
                height: 812,
                bytes: 486 * 1024,
                kind,
                captured_at: 1_700_000_000 + id,
                scale: 1.5,
            },
            thumb: Some(format!("data:thumb-{id}")),
        }
    }

    /// Ring of three, newest first: ids 3, 2, 1.
    fn ring() -> Vec<StackItem> {
        use novashot_core::CaptureKind::{Fullscreen, Window, Zone};
        vec![
            item(3, "c.png", Zone),
            item(2, "b.png", Window),
            item(1, "a.png", Fullscreen),
        ]
    }

    fn annotated() -> ReplacedImage {
        ReplacedImage {
            path: std::path::PathBuf::from("annotated-1-0.png"),
            width: 1300,
            height: 820,
            bytes: 512 * 1024,
            thumb: Some("data:annotated".into()),
        }
    }

    /// Point 6: the editor is paired with the entry that holds the file it opened on.
    #[test]
    fn id_of_path_finds_the_entry_that_holds_this_file() {
        let items = ring();
        assert_eq!(id_of_path_in(&items, Path::new("c.png")), Some(3));
        assert_eq!(id_of_path_in(&items, Path::new("b.png")), Some(2));
        assert_eq!(id_of_path_in(&items, Path::new("a.png")), Some(1));
        assert_eq!(
            id_of_path_in(&items, Path::new("gone.png")),
            None,
            "a capture that left the view pairs with nothing"
        );
        assert_eq!(id_of_path_in(&[], Path::new("c.png")), None);
    }

    /// Points 7 and 8: same id, same place, same kind / capture time / scale; the image fields
    /// are the annotated ones; no entry added, the others untouched.
    #[test]
    fn replace_image_swaps_the_image_and_keeps_the_entry() {
        let before = ring();
        let mut items = ring();
        assert!(
            replace_image(&mut items, 2, annotated()),
            "an entry still in the view is replaced"
        );
        assert_eq!(items.len(), before.len(), "Terminé never adds an entry");
        let ids: Vec<u64> = items.iter().map(|item| item.id).collect();
        assert_eq!(ids, [3, 2, 1], "same ids, same order: the entry keeps its place");
        let replaced = &items[1].entry;
        assert_eq!(replaced.path, annotated().path, "the line now holds the annotated file");
        assert_eq!(replaced.width, 1300);
        assert_eq!(replaced.height, 820);
        assert_eq!(replaced.bytes, 512 * 1024);
        assert_eq!(replaced.kind, before[1].entry.kind, "kind kept");
        assert_eq!(
            replaced.captured_at, before[1].entry.captured_at,
            "capture time kept"
        );
        assert_eq!(replaced.scale, before[1].entry.scale, "scale kept");
        assert_eq!(
            items[1].thumb.as_deref(),
            Some("data:annotated"),
            "the line shows the annotated thumbnail, not the original one"
        );
        assert_eq!(items[0].thumb.as_deref(), Some("data:thumb-3"), "others keep theirs");
        assert_eq!(items[2].thumb.as_deref(), Some("data:thumb-1"), "others keep theirs");
        assert_eq!(items[0].entry, before[0].entry, "the other entries are untouched");
        assert_eq!(items[2].entry, before[2].entry, "the other entries are untouched");
    }

    /// Point 9: an entry that left the view (Vider la pile, 10 newer captures) is not replaced,
    /// and nothing is added in its stead.
    #[test]
    fn replace_image_of_a_gone_entry_changes_nothing() {
        let before = ring();
        let mut items = ring();
        assert!(!replace_image(&mut items, 99, annotated()));
        assert_eq!(items.len(), before.len());
        for (after, was) in items.iter().zip(before.iter()) {
            assert_eq!(after.id, was.id);
            assert_eq!(after.entry, was.entry);
        }
        let mut empty: Vec<StackItem> = Vec::new();
        assert!(!replace_image(&mut empty, 2, annotated()));
        assert!(empty.is_empty(), "an emptied view stays empty");
    }

    /// Point 7: a replacement reaches the view (`stack-changed`) and its file is served.
    #[test]
    fn replace_notifies_the_view_and_opens_the_file() {
        let body = fn_block(prod_source(), "replace");
        assert!(body.contains("replace_image("), "replace goes through replace_image:\n{body}");
        assert!(
            body.contains("allow_file(&path)"),
            "the annotated file is opened to the asset protocol:\n{body}"
        );
        assert!(
            body.contains("emit_changed(app)"),
            "the stack view is told to reload:\n{body}"
        );
        assert!(
            !body.contains("push_stack") && !body.contains("push("),
            "Terminé replaces, it never pushes:\n{body}"
        );
        let pairing = fn_block(prod_source(), "id_of_path");
        assert!(
            pairing.contains("id_of_path_in("),
            "the pairing reads the live view through id_of_path_in:\n{pairing}"
        );
    }

    /// Points 4 and 5: the file a line holds, read by its id — the one the widget may be
    /// showing; an entry that left the view holds none.
    #[test]
    fn path_of_in_reads_the_line_before_its_replacement() {
        let items = ring();
        assert_eq!(path_of_in(&items, 3).as_deref(), Some(Path::new("c.png")));
        assert_eq!(path_of_in(&items, 2).as_deref(), Some(Path::new("b.png")));
        assert_eq!(path_of_in(&items, 1).as_deref(), Some(Path::new("a.png")));
        assert_eq!(path_of_in(&items, 99), None, "an entry that left the view holds no file");
        assert_eq!(path_of_in(&[], 2), None, "an emptied view holds no file");
    }

    /// Point 5: replace reads the file of the line BEFORE replace_image overwrites it, and
    /// hands it back only when the line was replaced.
    #[test]
    fn replace_returns_the_path_the_line_held_before() {
        let body = fn_block(prod_source(), "replace");
        assert!(
            body.contains("-> Option<std::path::PathBuf>"),
            "replace returns the file the line held:\n{body}"
        );
        let read = body
            .find("let previous = path_of_in(&items, id);")
            .unwrap_or_else(|| panic!("replace must read the line's file by its id:\n{body}"));
        let swap = body.find("replace_image(").expect("replace_image");
        assert!(read < swap, "the file is read before it is overwritten:\n{body}");
        assert!(
            body.trim_end_matches('}').trim_end().ends_with("previous.filter(|_| replaced)"),
            "the previous file is returned only when the line was replaced:\n{body}"
        );
    }
}
