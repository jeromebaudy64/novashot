import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { CATALOG, LANGUAGE_EVENT, asLang, langFromLocale, type Lang, type Strings } from "./i18n";

/** First guess before the prefs answer: the same rule Rust applies to a fresh install. */
function guessLang(): Lang {
  return langFromLocale(typeof navigator === "undefined" ? null : navigator.language);
}

/**
 * Interface language of this webview, and its catalogue. Starts from the prefs, then follows
 * the signal Rust sends **this** window (`emit_to` by label) when Réglages saves another
 * language. Keeps `<html lang>` in step.
 */
export function useLang(): { lang: Lang; t: Strings } {
  const [lang, setLang] = useState<Lang>(guessLang);

  useEffect(() => {
    let gone = false;
    invoke<{ language?: unknown }>("prefs_snapshot")
      .then((prefs) => {
        const known = asLang(prefs.language);
        if (!gone && known) setLang(known);
      })
      .catch(() => {
        /* hors runtime Tauri */
      });
    let unlisten: Promise<() => void> | null = null;
    try {
      // Écoute ciblée : la fenêtre courante, pas la diffusion à toutes.
      unlisten = getCurrentWebviewWindow().listen<string>(LANGUAGE_EVENT, (event) => {
        const known = asLang(event.payload);
        if (!gone && known) setLang(known);
      });
    } catch {
      /* hors runtime Tauri */
    }
    return () => {
      gone = true;
      void unlisten?.then((fn) => fn());
    };
  }, []);

  useEffect(() => {
    document.documentElement.lang = lang;
  }, [lang]);

  return { lang, t: CATALOG[lang] };
}
