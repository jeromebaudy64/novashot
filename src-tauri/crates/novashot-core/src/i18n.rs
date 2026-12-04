//! Langue de l'interface : un domaine fermé à deux valeurs, la règle par défaut, et le
//! catalogue des textes que le côté Rust montre (menu de notification, titres natifs, pile,
//! occupation du dossier temporaire, motif de nom par défaut).
//!
//! Le catalogue est déclaré par une seule macro : chaque clé porte son texte français ET son
//! texte anglais sur la même ligne, et `Text::ALL` les énumère toutes. Aucune clé ne peut
//! exister dans une langue et manquer dans l'autre.

/// Interface language. Closed: French or English, nothing else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lang {
    Fr,
    En,
}

impl Lang {
    /// Every language, in the order the settings segment shows them.
    pub const ALL: [Lang; 2] = [Lang::Fr, Lang::En];

    /// Code written in `prefs.json` and sent to the webviews.
    pub fn code(self) -> &'static str {
        match self {
            Lang::Fr => "fr",
            Lang::En => "en",
        }
    }

    /// Language of an exact code; `None` for anything else (case included).
    pub fn from_code(code: &str) -> Option<Lang> {
        Lang::ALL.into_iter().find(|lang| lang.code() == code)
    }

    /// Default rule: French when the display language is French, English otherwise —
    /// unreadable included. Only the primary language subtag counts (`fr-CA`, `fr_FR`).
    pub fn from_locale(locale: Option<&str>) -> Lang {
        let primary = locale
            .map(str::trim)
            .and_then(|name| name.split(['-', '_']).next())
            .unwrap_or("");
        if primary.eq_ignore_ascii_case("fr") {
            Lang::Fr
        } else {
            Lang::En
        }
    }
}

macro_rules! catalogue {
    ($($(#[$doc:meta])* $key:ident => $fr:literal, $en:literal;)*) => {
        /// Key of a user-visible Rust text.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Text {
            $($(#[$doc])* $key,)*
        }

        impl Text {
            /// Every key, in declaration order.
            pub const ALL: &'static [Text] = &[$(Text::$key,)*];
        }

        /// Text of `key` in `lang`.
        pub fn text(lang: Lang, key: Text) -> &'static str {
            match (lang, key) {
                $((Lang::Fr, Text::$key) => $fr,
                  (Lang::En, Text::$key) => $en,)*
            }
        }
    };
}

catalogue! {
    /// Tray menu: open the settings window.
    MenuSettings => "Réglages…", "Settings…";
    /// Tray menu: open the stack window.
    MenuStack => "Les 10 dernières", "Last 10";
    /// Tray menu: quit the app.
    MenuQuit => "Quitter NovaShot", "Quit NovaShot";
    /// Native title of the settings window.
    SettingsTitle => "Réglages", "Settings";
    /// Native title of the stack window.
    StackTitle => "Les 10 dernières", "Last 10";
    /// Native title of an editor window.
    EditorTitle => "Capture {date} à {time} — {width} × {height}",
        "Screenshot {date} at {time} — {width} × {height}";
    /// File name pattern never chosen by the user.
    FilenamePattern => "Capture {date} à {heure}", "Screenshot {date} at {time}";
    /// Stack age, under a minute.
    AgeNow => "à l'instant", "just now";
    /// Stack age, in minutes.
    AgeMinutes => "il y a {n} min", "{n} min ago";
    /// Stack age, in hours.
    AgeHours => "il y a {n} h", "{n} h ago";
    /// Stack age, one day.
    AgeYesterday => "hier", "yesterday";
    /// Stack age, in days.
    AgeDays => "il y a {n} j", "{n} d ago";
    /// Temp occupation: exactly one file.
    FileOne => "1 fichier", "1 file";
    /// Temp occupation: any other count.
    FileMany => "{n} fichiers", "{n} files";
    /// Size under 1 KiB.
    Bytes => "{n} o", "{n} B";
    /// Size in KiB.
    KiloBytes => "{n} Ko", "{n} KB";
    /// Size in MiB.
    MegaBytes => "{n} Mo", "{n} MB";
    /// Size in GiB.
    GigaBytes => "{n} Go", "{n} GB";
}

/// `template` with every `{name}` replaced by its value.
pub fn fill(template: &str, values: &[(&str, &str)]) -> String {
    values
        .iter()
        .fold(template.to_string(), |text, (name, value)| {
            text.replace(&format!("{{{name}}}"), value)
        })
}

/// Size in the largest binary unit under the value, floored: `486 Ko` / `486 KB`.
pub fn format_bytes(lang: Lang, bytes: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = 1024 * 1024;
    const GIB: u64 = 1024 * 1024 * 1024;
    let (key, n) = if bytes < KIB {
        (Text::Bytes, bytes)
    } else if bytes < MIB {
        (Text::KiloBytes, bytes / KIB)
    } else if bytes < GIB {
        (Text::MegaBytes, bytes / MIB)
    } else {
        (Text::GigaBytes, bytes / GIB)
    };
    fill(text(lang, key), &[("n", &n.to_string())])
}

/// `1 fichier` / `N fichiers` — `1 file` / `N files`.
pub fn file_count(lang: Lang, count: u32) -> String {
    if count == 1 {
        text(lang, Text::FileOne).to_string()
    } else {
        fill(text(lang, Text::FileMany), &[("n", &count.to_string())])
    }
}
