//! Instantiation of the four OS trait implementations for the Tauri host.

#[cfg(windows)]
mod imp {
    use novashot_windows::{WindowsCapture, WindowsClipboard, WindowsFiles, WindowsWindowing};

    /// Live OS backends held by the Tauri app.
    #[allow(dead_code)]
    pub struct OsServices {
        pub capture: WindowsCapture,
        pub clipboard: WindowsClipboard,
        pub windowing: WindowsWindowing,
        pub files: WindowsFiles,
    }

    impl OsServices {
        pub fn new() -> Self {
            Self {
                capture: WindowsCapture::new(),
                clipboard: WindowsClipboard,
                windowing: WindowsWindowing::new(),
                files: WindowsFiles::new(),
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use novashot_macos::{MacosCapture, MacosClipboard, MacosFiles, MacosWindowing};

    /// Live OS backends held by the Tauri app.
    #[allow(dead_code)]
    pub struct OsServices {
        pub capture: MacosCapture,
        pub clipboard: MacosClipboard,
        pub windowing: MacosWindowing,
        pub files: MacosFiles,
    }

    impl OsServices {
        pub fn new() -> Self {
            Self {
                capture: MacosCapture,
                clipboard: MacosClipboard,
                windowing: MacosWindowing,
                files: MacosFiles,
            }
        }
    }
}

pub use imp::OsServices;

/// WebView2 arguments of EVERY webview — `main` (`tauri.conf.json`) and each
/// `WebviewWindowBuilder`. wry's defaults are repeated (passing arguments replaces them), plus
/// `msEdgeLens`, which takes Alt+Shift+S before the page. WebView2 refuses to create a webview
/// whose arguments differ from the others of the same process. No effect off Windows.
pub const WEBVIEW_BROWSER_ARGS: &str =
    "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,msEdgeLens";

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::Path;

    /// wry 0.55.1 defaults (`webview2/mod.rs`, `default_args`): passing arguments REPLACES
    /// them, so they are repeated — then `msEdgeLens`, which swallows Alt+Shift+S before the
    /// page (constaté au banc le 2026-10-16 sur une autre application Tauri 2 ; jamais rejoué
    /// dans NovaShot, banc opérateur dû).
    const EXPECTED: &str =
        "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,msEdgeLens";

    /// The call every production builder must chain — one source for every webview.
    const ARGS_CALL: &str = ".additional_browser_args(crate::platform::WEBVIEW_BROWSER_ARGS)";

    /// Declared enumeration, written by hand on purpose (never derived from the sweep): the
    /// production files that build a webview window (2026-11-11). A new builder makes the
    /// sweep below disagree with this list until it gets the arguments AND is listed here.
    const BUILDER_FILES: [&str; 5] = [
        "editor.rs",
        "overlay.rs",
        "settings.rs",
        "stack.rs",
        "widget.rs",
    ];

    const QUOTE: u8 = 0x22;
    const APOSTROPHE: u8 = 0x27;
    const BACKSLASH: u8 = 0x5c;

    /// Index just past the brace closing the one at `open`; braces inside string and char
    /// literals do not count.
    fn matching_brace(text: &str, open: usize) -> usize {
        let bytes = text.as_bytes();
        let mut depth = 0i32;
        let mut i = open;
        while i < bytes.len() {
            let byte = bytes[i];
            if byte == QUOTE {
                i += 1;
                while i < bytes.len() && bytes[i] != QUOTE {
                    if bytes[i] == BACKSLASH {
                        i += 1;
                    }
                    i += 1;
                }
            } else if byte == APOSTROPHE && i + 2 < bytes.len() && bytes[i + 2] == APOSTROPHE {
                i += 2;
            } else if byte == APOSTROPHE
                && i + 3 < bytes.len()
                && bytes[i + 1] == BACKSLASH
                && bytes[i + 3] == APOSTROPHE
            {
                i += 3;
            } else if byte == b'{' {
                depth += 1;
            } else if byte == b'}' {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
            }
            i += 1;
        }
        bytes.len()
    }

    /// Production text: every `#[cfg(test)]` item skipped by structure (to its `;` or its
    /// matching brace), never cut at the first marker; `//` comments removed. Shared with the
    /// sweep of `hotkey.rs`.
    pub(crate) fn production(src: &str) -> String {
        let src = src.replace("\r\n", "\n");
        let marker = "#[cfg(test)]";
        let mut out = String::new();
        let mut rest = src.as_str();
        while let Some(at) = rest.find(marker) {
            out.push_str(&rest[..at]);
            let item = &rest[at + marker.len()..];
            let end = match (item.find(';'), item.find('{')) {
                (Some(semi), Some(brace)) if semi < brace => semi + 1,
                (_, Some(brace)) => matching_brace(item, brace),
                (Some(semi), None) => semi + 1,
                (None, None) => item.len(),
            };
            rest = &item[end..];
        }
        out.push_str(rest);
        strip_line_comments(&out)
    }

    /// `text` without its `//` comments. A `//` inside a string literal stays: cutting
    /// `"update://progress"` would leave a string open, and every brace after it unmatched.
    fn strip_line_comments(text: &str) -> String {
        let bytes = text.as_bytes();
        let mut out = String::with_capacity(text.len());
        let (mut i, mut kept) = (0, 0);
        while i < bytes.len() {
            let byte = bytes[i];
            if byte == QUOTE {
                i += 1;
                while i < bytes.len() && bytes[i] != QUOTE {
                    if bytes[i] == BACKSLASH {
                        i += 1;
                    }
                    i += 1;
                }
            } else if byte == APOSTROPHE && i + 2 < bytes.len() && bytes[i + 2] == APOSTROPHE {
                i += 2;
            } else if byte == APOSTROPHE
                && i + 3 < bytes.len()
                && bytes[i + 1] == BACKSLASH
                && bytes[i + 3] == APOSTROPHE
            {
                i += 3;
            } else if byte == b'/' && bytes.get(i + 1) == Some(&b'/') {
                out.push_str(&text[kept..i]);
                i = text[i..].find('\n').map_or(bytes.len(), |at| i + at);
                kept = i;
                continue;
            }
            i += 1;
        }
        out.push_str(&text[kept.min(bytes.len())..]);
        out
    }

    fn squash(text: &str) -> String {
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// Lot raccourci (2026-11-11), spec point 10. WebView2 refuses to create, in one process,
    /// two webviews whose environment options differ: `main` and every window Rust builds
    /// carry the same arguments, from one constant.
    #[test]
    fn every_webview_disables_msedgelens_with_the_wry_defaults() {
        let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");

        // 1. The single source.
        let platform =
            std::fs::read_to_string(src_dir.join("platform.rs")).expect("platform.rs");
        assert!(
            squash(&production(&platform)).contains(&format!(
                "pub const WEBVIEW_BROWSER_ARGS: &str = \"{EXPECTED}\";"
            )),
            "platform.rs must declare WEBVIEW_BROWSER_ARGS = {EXPECTED:?}"
        );

        // 2. `main`, created by tauri from the configuration.
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).expect("tauri.conf.json");
        let windows = conf["app"]["windows"].as_array().expect("app.windows");
        assert!(!windows.is_empty(), "tauri.conf.json declares no window");
        for window in windows {
            assert_eq!(
                window["additionalBrowserArgs"].as_str(),
                Some(EXPECTED),
                "tauri.conf.json window {:?} must carry additionalBrowserArgs = {EXPECTED:?}",
                window["title"]
            );
        }

        // 3. Every production `WebviewWindowBuilder::new`, swept over the whole `src/`.
        let mut files_read = 0;
        let mut sites: Vec<(String, bool)> = Vec::new();
        for entry in std::fs::read_dir(&src_dir).expect("src dir") {
            let path = entry.expect("entry").path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("rs") {
                continue;
            }
            files_read += 1;
            let name = path.file_name().expect("name").to_string_lossy().into_owned();
            let prod = production(&std::fs::read_to_string(&path).expect("read"));
            let mut from = 0;
            while let Some(rel) = prod[from..].find("WebviewWindowBuilder::new(") {
                let start = from + rel;
                let stmt = &prod[start..];
                let end = [stmt.find(';'), stmt.find("\n}")]
                    .into_iter()
                    .flatten()
                    .min()
                    .unwrap_or(stmt.len());
                sites.push((name.clone(), squash(&stmt[..end]).contains(ARGS_CALL)));
                from = start + 1;
            }
        }
        assert!(files_read >= 15, "the sweep read only {files_read} .rs files");
        assert!(
            sites.len() >= BUILDER_FILES.len(),
            "the sweep found {} builders, fewer than the {} declared",
            sites.len(),
            BUILDER_FILES.len()
        );
        let found: BTreeSet<&str> = sites.iter().map(|(file, _)| file.as_str()).collect();
        let declared: BTreeSet<&str> = BUILDER_FILES.into_iter().collect();
        assert_eq!(
            found, declared,
            "a webview builder appeared or vanished: give it {ARGS_CALL} and update BUILDER_FILES"
        );
        for (file, carries) in &sites {
            assert!(
                carries,
                "{file}: WebviewWindowBuilder::new without {ARGS_CALL} — msEdgeLens eats \
                 Alt+Shift+S, and WebView2 refuses a webview whose arguments differ from main"
            );
        }
    }

    /// Calls that start a native window or a webview. `WindowBuilder::new(` also matches
    /// `WebviewWindowBuilder::new(`.
    const WINDOW_STARTS: [&str; 4] = [
        "WindowBuilder::new(",
        "WebviewBuilder::new(",
        "WebviewWindow::builder(",
        "Window::builder(",
    ];

    /// Declared enumeration, written by hand on purpose (never derived from the sweep): the
    /// registered commands that create a window on their own stack (2026-11-11). A new one makes
    /// the sweep disagree with this list until it is async AND listed here.
    const WINDOW_COMMANDS: [&str; 4] = [
        "session::invoke_open_editor",
        "settings::invoke_open_settings",
        "stack::invoke_open_stack",
        "stack::invoke_stack_annotate",
    ];

    /// Declared witnesses: the functions that build a window today. If one of them is no longer
    /// seen as creating a window, the sweep has gone blind, not the code safe.
    const WINDOW_OPENERS: [&str; 6] = [
        "editor::open",
        "overlay::open_all",
        "overlay::prewarm_label",
        "settings::open",
        "stack::open",
        "widget::open",
    ];

    /// One production `fn` item: async or not, `#[tauri::command]` or not, and its body with
    /// every closure handed to a `spawn(` removed (it runs on another thread or task).
    struct FnItem {
        runs_off_loop: bool,
        command: bool,
        body: String,
    }

    fn is_ident(byte: u8) -> bool {
        byte.is_ascii_alphanumeric() || byte == b'_'
    }

    /// Index just past the parenthesis closing the one at `open`; parentheses inside string
    /// and char literals do not count.
    fn matching_paren(text: &str, open: usize) -> usize {
        let swapped: String = text[open..]
            .chars()
            .map(|ch| match ch {
                '(' => '{',
                ')' => '}',
                '{' | '}' => ' ',
                other => other,
            })
            .collect();
        open + matching_brace(&swapped, 0)
    }

    /// `body` without the arguments of every `spawn(`: what they run leaves this stack.
    fn without_spawned(body: &str) -> String {
        let needle = "spawn(";
        let mut out = String::new();
        let mut rest = body;
        while let Some(at) = rest.find(needle) {
            let open = at + needle.len() - 1;
            if at > 0 && is_ident(rest.as_bytes()[at - 1]) {
                out.push_str(&rest[..=open]);
                rest = &rest[open + 1..];
                continue;
            }
            out.push_str(&rest[..open]);
            rest = &rest[matching_paren(rest, open)..];
        }
        out.push_str(rest);
        out
    }

    /// Every `fn` with a body in the production text of `module`, keyed `module::name`.
    fn fn_items(module: &str, prod: &str, into: &mut BTreeMap<String, Vec<FnItem>>) {
        let bytes = prod.as_bytes();
        let mut from = 0;
        while let Some(rel) = prod[from..].find("fn ") {
            let at = from + rel;
            from = at + 3;
            if at > 0 && is_ident(bytes[at - 1]) {
                continue;
            }
            let name_end = prod[from..]
                .find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_'))
                .map_or(prod.len(), |i| from + i);
            let name = &prod[from..name_end];
            let signature = &prod[name_end..];
            let Some(brace) = signature.find('{') else {
                continue;
            };
            if name.is_empty() || signature.find(';').is_some_and(|semi| semi < brace) {
                continue;
            }
            let open = name_end + brace;
            let head_start = prod[..at]
                .rfind(|ch: char| ch == '}' || ch == ';')
                .map_or(0, |i| i + 1);
            let head = &prod[head_start..at];
            let attribute = head.find("#[tauri::command").map(|i| {
                let attr = &head[i..];
                &attr[..attr.find(']').unwrap_or(attr.len())]
            });
            let async_fn = head.split_whitespace().any(|word| word == "async");
            into.entry(format!("{module}::{name}")).or_default().push(FnItem {
                runs_off_loop: async_fn || attribute.is_some_and(|attr| attr.contains("async")),
                command: attribute.is_some(),
                body: without_spawned(&prod[open..matching_brace(prod, open)]),
            });
        }
    }

    /// `module::name` of every free-function call in `body`: `name(` resolves in `module`,
    /// `m::name(` / `crate::m::name(` in `m` when `m` is a module. Method calls (`.x(`) and
    /// type paths (`Type::x(`) are not followed — a limit declared, held by WINDOW_OPENERS.
    fn calls(module: &str, body: &str, modules: &BTreeSet<String>) -> BTreeSet<String> {
        let bytes = body.as_bytes();
        let mut out = BTreeSet::new();
        for (paren, _) in body.match_indices('(') {
            let mut start = paren;
            while start > 0 && is_ident(bytes[start - 1]) {
                start -= 1;
            }
            if start == paren || (start > 0 && bytes[start - 1] == b'.') {
                continue;
            }
            let name = &body[start..paren];
            if start >= 2 && &body[start - 2..start] == "::" {
                let mut qual = start - 2;
                while qual > 0 && is_ident(bytes[qual - 1]) {
                    qual -= 1;
                }
                let owner = &body[qual..start - 2];
                if modules.contains(owner) {
                    out.insert(format!("{owner}::{name}"));
                }
            } else {
                out.insert(format!("{module}::{name}"));
            }
        }
        out
    }

    /// wry#583: a sync Tauri command runs on the event-loop thread, and building a webview
    /// there waits for WebView2, which needs that same loop — the app stops answering
    /// (real bench, 2026-11-11: Annoter left a blank, hidden editor, then no command
    /// answered). Swept over EVERY command registered in `lib.rs`: a command that reaches a
    /// window build on its own stack, through any chain of free functions, must be async.
    #[test]
    fn every_command_that_raises_a_window_is_async() {
        let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let lib = production(&std::fs::read_to_string(src_dir.join("lib.rs")).expect("lib.rs"));
        let mut modules: BTreeSet<String> = lib
            .lines()
            .filter_map(|line| line.trim().strip_prefix("mod "))
            .filter_map(|rest| rest.strip_suffix(';'))
            .map(str::to_string)
            .collect();
        assert!(modules.len() >= 15, "lib.rs declares only {} modules", modules.len());
        let mut items = BTreeMap::new();
        fn_items("lib", &lib, &mut items);
        for module in modules.clone() {
            let text = std::fs::read_to_string(src_dir.join(format!("{module}.rs")))
                .unwrap_or_else(|err| panic!("{module}.rs: {err}"));
            fn_items(&module, &production(&text), &mut items);
        }
        modules.insert("lib".into());

        // 1. The sweep sees every registered command, and nothing else is a command.
        let handler_at = lib.find("generate_handler![").expect("generate_handler!");
        let handler = &lib[handler_at..];
        let registered: BTreeSet<String> = handler[handler.find('[').expect("[") + 1
            ..handler.find(']').expect("]")]
            .split(',')
            .map(|entry| entry.trim().to_string())
            .filter(|entry| !entry.is_empty())
            .collect();
        let commands: BTreeSet<String> = items
            .iter()
            .filter(|(_, fns)| fns.iter().any(|item| item.command))
            .map(|(key, _)| key.clone())
            .collect();
        assert!(registered.len() >= 40, "only {} commands registered", registered.len());
        assert_eq!(commands, registered, "the sweep must see exactly the registered commands");

        // 2. What builds a window, then everything that reaches it on its own stack.
        let starts = |key: &String| {
            items[key]
                .iter()
                .any(|item| WINDOW_STARTS.iter().any(|start| item.body.contains(start)))
        };
        let direct: BTreeSet<String> = items.keys().filter(|key| starts(key)).cloned().collect();
        let mut raising: BTreeSet<String> = items
            .iter()
            .filter(|(key, fns)| {
                fns.iter().any(|item| {
                    item.body.contains(".build()")
                        && (direct.contains(*key)
                            || !calls(module_of(key), &item.body, &modules).is_disjoint(&direct))
                })
            })
            .map(|(key, _)| key.clone())
            .collect();
        loop {
            let reached: Vec<String> = items
                .iter()
                .filter(|(key, fns)| {
                    !raising.contains(*key)
                        && fns.iter().any(|item| {
                            !calls(module_of(key), &item.body, &modules).is_disjoint(&raising)
                        })
                })
                .map(|(key, _)| key.clone())
                .collect();
            if reached.is_empty() {
                break;
            }
            raising.extend(reached);
        }
        for opener in WINDOW_OPENERS {
            assert!(
                raising.contains(opener),
                "the sweep no longer sees {opener} build a window: it went blind"
            );
        }

        // 3. Every command on that set runs off the event loop.
        let window_commands: BTreeSet<&str> = commands
            .iter()
            .filter(|key| raising.contains(*key))
            .map(String::as_str)
            .collect();
        let sync: Vec<&str> = window_commands
            .iter()
            .copied()
            .filter(|key| items[*key].iter().any(|item| !item.runs_off_loop))
            .collect();
        assert!(
            sync.is_empty(),
            "sync commands that create a window on the event-loop thread (wry#583, the app \
             stops answering): {sync:?} — make them `pub async fn`"
        );
        assert_eq!(
            window_commands,
            WINDOW_COMMANDS.into_iter().collect::<BTreeSet<_>>(),
            "a command that creates a window appeared or vanished: make it async and update \
             WINDOW_COMMANDS"
        );
    }

    /// Hardened after mutation (the per-line cut survived the sweep above by luck): a `//`
    /// inside a string is not a comment, or the string stays open and every brace after it
    /// is misread — `updater.rs` emits `"update://progress"`.
    #[test]
    fn production_keeps_a_double_slash_inside_a_string() {
        let src = "fn a() { emit(\"update://progress\"); } // note {\nfn b() { x('\"'); }\n";
        assert_eq!(
            production(src),
            "fn a() { emit(\"update://progress\"); } \nfn b() { x('\"'); }\n"
        );
    }

    fn module_of(key: &str) -> &str {
        key.split("::").next().unwrap_or("")
    }
}
