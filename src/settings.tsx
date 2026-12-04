import { useEffect, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  comboFromEvent,
  comboLabel,
  comboRefusal,
  editorShortcuts,
  refusalMessage,
  replyMessage,
  saveFailureMessage,
} from "./hotkeycombo";
import { purgeFailureText } from "./failures";
import { LANGS, LANG_NAMES, langFromLocale, type Lang, type Strings } from "./i18n";
import { useLang } from "./uselang";
import "./settings.css";

type Prefs = {
  widget: boolean;
  open_editor: boolean;
  format: "png" | "jpeg";
  quality: "standard" | "high" | "max";
  scale: "origin" | "1x";
  corner: "TopLeft" | "TopRight" | "BottomLeft" | "BottomRight";
  purge_days: number;
  purge_enabled: boolean;
  filename_pattern: string;
  save_dir: string;
  combo: string;
  auto_update_check: boolean;
  language: Lang;
};

type UpdateInfo = {
  version: string;
  notes: string | null;
};

type HotkeySnapshot = {
  combo: string;
  hits: number;
  registered: boolean;
  refusal: string | null;
};

// Valeurs d'attente avant la réponse de `prefs_snapshot` : le motif vide (Rust le remplit dans
// la langue des préférences), la langue devinée par la même règle que Rust.
const PLACEHOLDER: Prefs = {
  widget: true,
  open_editor: false,
  format: "png",
  quality: "high",
  scale: "origin",
  corner: "BottomLeft",
  purge_days: 7,
  purge_enabled: true,
  filename_pattern: "",
  save_dir: "",
  combo: "Alt+S",
  auto_update_check: true,
  language: langFromLocale(typeof navigator === "undefined" ? null : navigator.language),
};

type Occupation = {
  count: number;
  bytes: number;
  path: string;
  label: string;
  failed: number;
};

const EMPTY_OCCUPATION: Occupation = {
  count: 0,
  bytes: 0,
  path: "",
  label: "",
  failed: 0,
};

/** Message kept as a function of the catalogue: an open Réglages re-reads it in a new language. */
type Note = (t: Strings) => string | null;

function formatBytes(bytes: number, t: Strings): string {
  if (bytes < 1024) return t.settings.bytes(bytes);
  if (bytes < 1024 * 1024) return t.settings.kilobytes(Math.floor(bytes / 1024));
  if (bytes < 1024 * 1024 * 1024) return t.settings.megabytes(Math.floor(bytes / (1024 * 1024)));
  return t.settings.gigabytes(Math.floor(bytes / (1024 * 1024 * 1024)));
}

export default function Settings() {
  const { lang, t } = useLang();
  const [prefs, setPrefs] = useState<Prefs>(PLACEHOLDER);
  const [defaults, setDefaults] = useState<Prefs>(PLACEHOLDER);
  const [listening, setListening] = useState(false);
  const [registered, setRegistered] = useState(true);
  const [hotkeyError, setHotkeyError] = useState<Note | null>(null);
  const [occupation, setOccupation] = useState<Occupation>(EMPTY_OCCUPATION);
  const [confirming, setConfirming] = useState(false);
  const [purgeNote, setPurgeNote] = useState<Note | null>(null);
  const [appVersion, setAppVersion] = useState<string | null>(null);
  const [available, setAvailable] = useState<UpdateInfo | null>(null);
  const [updateChecked, setUpdateChecked] = useState(false);
  const [installing, setInstalling] = useState(false);
  const [progress, setProgress] = useState<number | null>(null);
  const [updateFailed, setUpdateFailed] = useState(false);

  useEffect(() => {
    let cancelled = false;
    invoke<Prefs>("prefs_defaults")
      .then((value) => {
        if (!cancelled) setDefaults(value);
      })
      .catch(() => {
        /* hors runtime Tauri */
      });
    invoke<Prefs>("prefs_snapshot")
      .then((value) => {
        if (cancelled) return;
        setPrefs(value);
        if (!value.auto_update_check) return;
        invoke<UpdateInfo | null>("check_for_update")
          .then((info) => {
            if (cancelled) return;
            setAvailable(info);
            setUpdateChecked(true);
            setUpdateFailed(false);
          })
          .catch(() => {
            if (cancelled) return;
            setUpdateFailed(true);
          });
      })
      .catch(() => {
        /* hors runtime Tauri */
      });
    getVersion()
      .then((version) => {
        if (!cancelled) setAppVersion(version);
      })
      .catch(() => {
        /* hors runtime Tauri */
      });
    invoke<HotkeySnapshot>("hotkey_snapshot")
      .then((snap) => {
        if (cancelled) return;
        setRegistered(snap.registered);
        setPrefs((current) => ({ ...current, combo: snap.combo || current.combo }));
      })
      .catch(() => {
        /* hors runtime Tauri */
      });
    const unlistenFail = listen<{ combo: string; reason: string }>("hotkey-failed", (event) => {
      if (cancelled) return;
      setRegistered(false);
      if (event.payload.combo) {
        setPrefs((current) => ({ ...current, combo: event.payload.combo }));
      }
    });
    const unlistenDir = listen<string>("save-dir-picked", (event) => {
      if (cancelled) return;
      setPrefs((current) => ({ ...current, save_dir: event.payload }));
    });
    const unlistenProgress = listen<number>("update://progress", (event) => {
      if (cancelled) return;
      setProgress(event.payload);
    });
    return () => {
      cancelled = true;
      unlistenFail.then((fn) => fn());
      unlistenDir.then((fn) => fn());
      unlistenProgress.then((fn) => fn());
    };
  }, []);

  // L'occupation est libellée par Rust dans la langue des préférences : relue à l'ouverture et
  // à chaque langue.
  useEffect(() => {
    let cancelled = false;
    invoke<Occupation>("temp_occupation")
      .then((value) => {
        if (!cancelled) setOccupation(value);
      })
      .catch(() => {
        /* hors runtime Tauri */
      });
    return () => {
      cancelled = true;
    };
  }, [lang]);

  useEffect(() => {
    if (!listening) return;
    // Le raccourci courant est suspendu pendant l'écoute : chaque sortie le rend, soit par
    // resume_hotkey (Échap, refus de la page), soit par set_hotkey (qui repart de l'ancien).
    const resume = (then?: (snap: HotkeySnapshot) => void) => {
      invoke<HotkeySnapshot>("resume_hotkey")
        .then((snap) => {
          setRegistered(snap.registered);
          then?.(snap);
        })
        .catch(() => {
          /* hors runtime Tauri */
        });
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        setListening(false);
        resume();
        return;
      }
      const combo = comboFromEvent(event);
      if (!combo) return;
      event.preventDefault();
      setListening(false);
      const refusal = comboRefusal(combo);
      if (refusal !== null) {
        resume((snap) =>
          setHotkeyError(() => (tr: Strings) => refusalMessage(refusal, combo, snap.combo, tr)),
        );
        return;
      }
      invoke<HotkeySnapshot>("set_hotkey", { combo })
        .then((snap) => {
          setPrefs((current) => ({ ...current, combo: snap.combo }));
          setRegistered(snap.registered);
          setHotkeyError(() => (tr: Strings) => replyMessage(snap, combo, tr));
        })
        .catch(() => {
          setRegistered(false);
          resume();
        });
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [listening]);

  const onModify = () => {
    setHotkeyError(null);
    setListening(true);
    invoke("suspend_hotkey").catch(() => {
      /* hors runtime Tauri */
    });
  };

  const onDone = () => {
    void (async () => {
      try {
        await invoke("save_prefs", { prefs });
      } catch (code) {
        // Combinaison refusée : les autres réglages sont écrits avec l'ancienne, qui reste
        // active. Erreur d'écriture : l'erreur elle-même. Réglages le dit et reste ouvert.
        const snap = await invoke<HotkeySnapshot>("hotkey_snapshot").catch(() => null);
        const kept = snap?.combo ?? "";
        if (kept) setPrefs((current) => ({ ...current, combo: kept }));
        const attempted = prefs.combo;
        setHotkeyError(
          () => (tr: Strings) => saveFailureMessage(String(code), attempted, kept, tr),
        );
        return;
      }
      await invoke("close_settings");
    })();
  };

  // Langue : enregistrée tout de suite par la commande des préférences, qui bascule en direct
  // chaque fenêtre ouverte. La réponse porte le motif de nom suivant la langue, s'il n'a jamais
  // été choisi.
  const onLanguage = (language: Lang) => {
    if (language === prefs.language) return;
    const next = { ...prefs, language };
    setPrefs(next);
    invoke<Prefs>("save_prefs", { prefs: next })
      .then((saved) => setPrefs(saved))
      .catch(() => {
        invoke<Prefs>("prefs_snapshot")
          .then((saved) => setPrefs(saved))
          .catch(() => {
            /* hors runtime Tauri */
          });
      });
  };

  const onPickDir = () => {
    void invoke("pick_save_dir");
  };

  const onReset = () => setPrefs(defaults);

  const onToggleAutoUpdate = () => {
    const next = { ...prefs, auto_update_check: !prefs.auto_update_check };
    setPrefs(next);
    void invoke("save_prefs", { prefs: next });
    if (!next.auto_update_check) {
      setAvailable(null);
      setUpdateChecked(false);
      setUpdateFailed(false);
      return;
    }
    invoke<UpdateInfo | null>("check_for_update")
      .then((info) => {
        setAvailable(info);
        setUpdateChecked(true);
        setUpdateFailed(false);
      })
      .catch(() => {
        setUpdateFailed(true);
      });
  };

  const onInstallUpdate = () => {
    setInstalling(true);
    setUpdateFailed(false);
    invoke("install_update").catch(() => {
      setInstalling(false);
      setUpdateFailed(true);
    });
  };

  const onReveal = () => {
    void invoke("reveal_temp");
  };

  const onPurgeNow = () => {
    setConfirming(true);
  };

  const onCancelPurge = () => {
    setConfirming(false);
  };

  const onConfirmPurge = () => {
    void (async () => {
      try {
        const next = await invoke<Occupation>("purge_temp");
        setOccupation(next);
        setPurgeNote(() => (tr: Strings) => purgeFailureText(next.failed, tr));
      } catch {
        setPurgeNote(() => (tr: Strings) => tr.failures.purgeRefused);
      }
      setConfirming(false);
    })();
  };

  const png = prefs.format === "png";
  const hotkeyText = hotkeyError ? hotkeyError(t) : null;
  const purgeText = purgeNote ? purgeNote(t) : null;

  return (
    <div className="ns-settings">
      <h1 className="ns-settings-title">{t.settings.title}</h1>

      <div className="grp">{t.settings.groupLanguage}</div>
      <div className="row">
        <div className="row-l">
          <span className="row-t">{t.settings.language}</span>
          <span className="row-s">{t.settings.languageHint}</span>
        </div>
        <div className="seg">
          {LANGS.map((code) => (
            <button
              key={code}
              type="button"
              lang={code}
              className={prefs.language === code ? "on" : ""}
              aria-pressed={prefs.language === code}
              onClick={() => onLanguage(code)}
            >
              {LANG_NAMES[code]}
            </button>
          ))}
        </div>
      </div>

      <div className="grp">{t.settings.groupShortcut}</div>
      <div className="row">
        <div className="row-l">
          <span className="row-t">{t.settings.trigger}</span>
          <span className="row-s">{t.settings.triggerHint}</span>
        </div>
        <kbd className="on">{comboLabel(prefs.combo || "Alt+S", t)}</kbd>
        <button type="button" className="btn b-gho" onClick={onModify}>
          {t.settings.modify}
        </button>
      </div>
      {hotkeyText && <p className="fail">{hotkeyText}</p>}
      {!registered && <p className="fail">{t.settings.registrationFailed}</p>}
      <div className="row">
        <div className="row-l">
          <span className="row-t">{t.settings.editorShortcuts}</span>
          <span className="row-s">{t.settings.editorShortcutsHint}</span>
        </div>
        <div className="kbds">
          {editorShortcuts(t).map((shortcut) => (
            <kbd key={shortcut}>{shortcut}</kbd>
          ))}
        </div>
      </div>

      <div className="grp">{t.settings.groupDestination}</div>
      <div className="row">
        <div className="row-l">
          <span className="row-t">{t.settings.clipboard}</span>
          <span className="row-s">
            {t.settings.clipboardHint} <b>{t.settings.clipboardAlways}</b>
            {t.settings.clipboardWhy}
          </span>
        </div>
        <span className="mono">{t.settings.clipboardForms}</span>
        <button type="button" role="switch" aria-checked="true" disabled className="sw on"></button>
      </div>
      <div className="row">
        <div className="row-l">
          <span className="row-t">{t.settings.saveDir}</span>
          <span className="row-s">{t.settings.saveDirHint}</span>
        </div>
        <span className="fld" title={prefs.save_dir}>
          {prefs.save_dir}
        </span>
        <button type="button" className="btn b-sec" onClick={onPickDir}>
          {t.settings.choose}
        </button>
      </div>
      <div className="row">
        <div className="row-l">
          <span className="row-t">{t.settings.fileName}</span>
          <span className="row-s">{t.settings.fileNameHint}</span>
        </div>
        <span className="fld">
          <input
            value={prefs.filename_pattern}
            onChange={(event) =>
              setPrefs((current) => ({ ...current, filename_pattern: event.target.value }))
            }
            spellCheck={false}
          />
        </span>
      </div>
      <div className="row">
        <div className="row-l">
          <span className="row-t">{t.settings.openEditor}</span>
          <span className="row-s">{t.settings.openEditorHint}</span>
        </div>
        <button
          type="button"
          role="switch"
          aria-checked={prefs.open_editor}
          className={prefs.open_editor ? "sw on" : "sw"}
          onClick={() => setPrefs((current) => ({ ...current, open_editor: !current.open_editor }))}
        ></button>
      </div>
      <div className="row">
        <div className="row-l">
          <span className="row-t">{t.settings.showWidget}</span>
          <span className="row-s">{t.settings.showWidgetHint}</span>
        </div>
        <button
          type="button"
          role="switch"
          aria-checked={prefs.widget}
          className={prefs.widget ? "sw on" : "sw"}
          onClick={() => setPrefs((current) => ({ ...current, widget: !current.widget }))}
        ></button>
      </div>
      <div className="row">
        <div className="row-l">
          <span className="row-t">{t.settings.corner}</span>
          <span className="row-s">
            {t.settings.cornerHintBefore}
            <b>{t.settings.bottomLeft}</b>
            {t.settings.cornerHintMiddle}
            <span className="mono">16 px</span>
            {t.settings.cornerHintAfter}
          </span>
        </div>
        <span className={prefs.widget ? "crn" : "crn dis"}>
          <i className="mnb" />
          <i className="dck" />
          <button
            type="button"
            className={prefs.corner === "TopLeft" ? "tl on" : "tl"}
            title={t.settings.topLeft}
            aria-label={t.settings.topLeft}
            aria-pressed={prefs.corner === "TopLeft"}
            disabled={!prefs.widget}
            onClick={() => setPrefs((current) => ({ ...current, corner: "TopLeft" }))}
          ></button>
          <button
            type="button"
            className={prefs.corner === "TopRight" ? "tr on" : "tr"}
            title={t.settings.topRight}
            aria-label={t.settings.topRight}
            aria-pressed={prefs.corner === "TopRight"}
            disabled={!prefs.widget}
            onClick={() => setPrefs((current) => ({ ...current, corner: "TopRight" }))}
          ></button>
          <button
            type="button"
            className={prefs.corner === "BottomLeft" ? "bl on" : "bl"}
            title={t.settings.bottomLeft}
            aria-label={t.settings.bottomLeft}
            aria-pressed={prefs.corner === "BottomLeft"}
            disabled={!prefs.widget}
            onClick={() => setPrefs((current) => ({ ...current, corner: "BottomLeft" }))}
          ></button>
          <button
            type="button"
            className={prefs.corner === "BottomRight" ? "br on" : "br"}
            title={t.settings.bottomRight}
            aria-label={t.settings.bottomRight}
            aria-pressed={prefs.corner === "BottomRight"}
            disabled={!prefs.widget}
            onClick={() => setPrefs((current) => ({ ...current, corner: "BottomRight" }))}
          ></button>
        </span>
      </div>

      <div className="grp">{t.settings.groupFormat}</div>
      <div className="row">
        <div className="row-l">
          <span className="row-t">{t.settings.format}</span>
          <span className="row-s">{t.settings.formatHint}</span>
        </div>
        <div className="seg">
          <button
            type="button"
            className={prefs.format === "png" ? "on" : ""}
            onClick={() => setPrefs((current) => ({ ...current, format: "png" }))}
          >
            PNG
          </button>
          <button
            type="button"
            className={prefs.format === "jpeg" ? "on" : ""}
            onClick={() => setPrefs((current) => ({ ...current, format: "jpeg" }))}
          >
            JPEG
          </button>
        </div>
      </div>
      <div className="row">
        <div className="row-l">
          <span className="row-t">{t.settings.quality}</span>
          <span className="row-s">{t.settings.qualityHint}</span>
        </div>
        <div className={png ? "seg dis" : "seg"}>
          <button
            type="button"
            className={prefs.quality === "standard" ? "on" : ""}
            disabled={prefs.format === "png"}
            onClick={() => setPrefs((current) => ({ ...current, quality: "standard" }))}
          >
            {t.settings.qualityStandard}
          </button>
          <button
            type="button"
            className={prefs.quality === "high" ? "on" : ""}
            disabled={prefs.format === "png"}
            onClick={() => setPrefs((current) => ({ ...current, quality: "high" }))}
          >
            {t.settings.qualityHigh}
          </button>
          <button
            type="button"
            className={prefs.quality === "max" ? "on" : ""}
            disabled={prefs.format === "png"}
            onClick={() => setPrefs((current) => ({ ...current, quality: "max" }))}
          >
            {t.settings.qualityMax}
          </button>
        </div>
      </div>
      <div className="row">
        <div className="row-l">
          <span className="row-t">{t.settings.scale}</span>
          <span className="row-s">{t.settings.scaleHint}</span>
        </div>
        <div className="seg">
          <button
            type="button"
            className={prefs.scale === "1x" ? "on" : ""}
            onClick={() => setPrefs((current) => ({ ...current, scale: "1x" }))}
          >
            @1x
          </button>
          <button
            type="button"
            className={prefs.scale === "origin" ? "on" : ""}
            onClick={() => setPrefs((current) => ({ ...current, scale: "origin" }))}
          >
            {t.settings.scaleOrigin}
          </button>
        </div>
      </div>

      <div className="grp danger">{t.settings.groupTemp}</div>
      <div className="row">
        <div className="row-l">
          <span className="row-t">{t.settings.tempFiles}</span>
          <span className="row-s">
            {t.settings.tempFilesBefore}
            <b>{t.settings.tempFilesPath}</b>
            {t.settings.tempFilesAfter}
          </span>
        </div>
        <span className="fld" title={occupation.path}>
          {occupation.path}
        </span>
        <button type="button" className="btn b-sec" onClick={onReveal}>
          {t.settings.reveal}
        </button>
      </div>
      <div className="row">
        <div className="row-l">
          <span className="row-t">{t.settings.autoPurge}</span>
          <span className="row-s">{t.settings.autoPurgeHint}</span>
        </div>
        <div className={prefs.purge_enabled ? "seg" : "seg dis"}>
          <button
            type="button"
            className={prefs.purge_days === 1 ? "on" : ""}
            onClick={() => setPrefs((current) => ({ ...current, purge_days: 1 }))}
          >
            {t.settings.hours24}
          </button>
          <button
            type="button"
            className={prefs.purge_days === 7 ? "on" : ""}
            onClick={() => setPrefs((current) => ({ ...current, purge_days: 7 }))}
          >
            {t.settings.days7}
          </button>
          <button
            type="button"
            className={prefs.purge_days === 30 ? "on" : ""}
            onClick={() => setPrefs((current) => ({ ...current, purge_days: 30 }))}
          >
            {t.settings.days30}
          </button>
        </div>
        <button
          type="button"
          role="switch"
          aria-checked={prefs.purge_enabled}
          className={prefs.purge_enabled ? "sw on" : "sw"}
          onClick={() =>
            setPrefs((current) => ({ ...current, purge_enabled: !current.purge_enabled }))
          }
        ></button>
      </div>
      <div className="row">
        <div className="row-l">
          <span className="row-t">{t.settings.occupation}</span>
          {purgeText ? (
            <span className="row-s fail" role="alert">
              {purgeText}
            </span>
          ) : (
            <span className="row-s">{t.settings.occupationHint}</span>
          )}
        </div>
        <span className="mono">{occupation.label}</span>
        <button type="button" className="btn b-dan" onClick={onPurgeNow}>
          {t.settings.purgeNow}
        </button>
      </div>

      <section className="ns-updates">
        <h2 className="ns-updates-title">{t.settings.updates}</h2>
        <div className="row">
          <div className="row-l">
            <span className="row-t">{t.settings.autoUpdate}</span>
            <span className="row-s">{t.settings.autoUpdateHint}</span>
          </div>
          <button
            type="button"
            role="switch"
            aria-checked={prefs.auto_update_check}
            aria-label={t.settings.autoUpdate}
            className={prefs.auto_update_check ? "sw on" : "sw"}
            onClick={onToggleAutoUpdate}
          ></button>
        </div>
        <div className="row">
          <div className="row-l">
            <span className="row-t">{t.settings.installedVersion}</span>
            <span className="row-s">
              {appVersion
                ? t.settings.installedVersionIs(appVersion)
                : t.settings.installedVersion}
            </span>
          </div>
          <span className="mono">{appVersion ? `v${appVersion}` : "—"}</span>
        </div>
        <div className="row">
          <div className="row-l">
            {updateFailed ? (
              <span className="fail">{t.settings.checkFailed}</span>
            ) : available ? (
              <>
                <span className="row-t">{t.settings.available(available.version)}</span>
                <span className="row-s">
                  {available.notes ? available.notes : t.settings.newerReady}
                </span>
              </>
            ) : updateChecked ? (
              <span className="row-t">{t.settings.upToDate}</span>
            ) : (
              <span className="row-s">
                {prefs.auto_update_check ? t.settings.checkPending : t.settings.checkOff}
              </span>
            )}
            {installing ? (
              <span className="row-s">
                {t.settings.downloading}
                {progress !== null ? ` ${Math.round(progress)}%` : ""}
              </span>
            ) : null}
          </div>
          {available ? (
            <button
              type="button"
              className="btn b-pri"
              disabled={installing}
              onClick={onInstallUpdate}
            >
              {t.settings.install}
            </button>
          ) : null}
        </div>
      </section>

      {confirming && (
        <div className="ns-modal-back">
          <div className="ns-modal" role="dialog" aria-labelledby="ns-purge-title">
            <h2 id="ns-purge-title">{t.settings.purgeTitle}</h2>
            <p>
              <b>{t.settings.files(occupation.count)}</b> {t.settings.and}{" "}
              <b>{formatBytes(occupation.bytes, t)}</b> {t.settings.purgeBody}
            </p>
            <p>{t.settings.purgeDangling}</p>
            <div className="ns-modal-foot">
              <button type="button" className="btn b-gho" onClick={onCancelPurge}>
                {t.common.cancel}
              </button>
              <button type="button" className="btn b-dan" onClick={onConfirmPurge}>
                {t.settings.purge}
              </button>
            </div>
          </div>
        </div>
      )}

      <div className="ns-settings-foot">
        <button type="button" className="btn b-gho" onClick={onReset}>
          {t.settings.reset}
        </button>
        <button type="button" className="btn b-pri" onClick={onDone}>
          {t.common.done}
        </button>
      </div>
    </div>
  );
}
