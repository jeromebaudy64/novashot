import { useCallback, useEffect, useState, type MouseEvent } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { copyFailureText, failureCode } from "./failures";
import { useLang } from "./uselang";
import styles from "./widget.module.css";

type Snapshot = {
  path: string | null;
  error: boolean;
  /** Vignette de la capture (URL data:, grand côté ≤ 480 px) — jamais le fichier plein. */
  thumb: string | null;
  failure: string | null;
};

function IconClose() {
  return (
    <svg width="16" height="16" viewBox="0 0 24 24" aria-hidden="true">
      <g fill="none" stroke="currentColor" strokeWidth="1.75">
        <path d="M6.2 6.2l11.6 11.6" />
        <path d="M17.8 6.2L6.2 17.8" />
      </g>
    </svg>
  );
}

function IconAnnotate() {
  return (
    <svg width="16" height="16" viewBox="0 0 24 24" aria-hidden="true">
      <g fill="none" stroke="currentColor" strokeWidth="1.75">
        <path d="M4.2 19.8L19.4 4.6" />
        <path d="M12.4 4.6h7v7" />
      </g>
    </svg>
  );
}

function IconMove() {
  return (
    <svg width="16" height="16" viewBox="0 0 24 24" aria-hidden="true">
      <g fill="none" stroke="currentColor" strokeWidth="1.75">
        <path d="M12 4.2v15.6" />
        <path d="M4.2 12h15.6" />
        <path d="M9.2 7.4L12 4.2l2.8 3.2" />
        <path d="M9.2 16.6L12 19.8l2.8-3.2" />
        <path d="M7.4 9.2L4.2 12l3.2 2.8" />
        <path d="M16.6 9.2L19.8 12l-3.2 2.8" />
      </g>
    </svg>
  );
}

export default function Widget() {
  const { t } = useLang();
  const [src, setSrc] = useState<string | null>(null);
  const [error, setError] = useState(false);
  // Code de l'échec, jamais son texte : la langue peut changer pendant que le widget est ouvert.
  const [failure, setFailure] = useState<string | null>(null);

  const openEditor = useCallback(() => {
    void invoke("open_editor");
  }, []);

  // La fenêtre est réutilisée d'une capture à l'autre : `widget-refresh` (émis par
  // `widget::open`, et par `widget::refresh` quand « Terminé » remplace la capture affichée)
  // recharge la capture courante.
  const reload = useCallback(() => {
    invoke<Snapshot>("widget_snapshot")
      .then((snap) => {
        setError(snap.error);
        setFailure(snap.failure ? failureCode(snap.failure) : null);
        setSrc(snap.thumb);
      })
      .catch((reason: unknown) => {
        setError(true);
        setFailure(failureCode(reason));
      });
  }, []);

  useEffect(() => {
    reload();
    const unlisten = listen("widget-refresh", () => reload());
    return () => {
      void unlisten.then((fn) => fn());
    };
  }, [reload]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        void invoke("close_widget");
      }
      if (event.key === "Enter") {
        event.preventDefault();
        openEditor();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [openEditor]);

  const stop = (event: MouseEvent) => {
    event.stopPropagation();
  };

  const onBodyDown = (event: MouseEvent<HTMLDivElement>) => {
    if (event.button !== 0 || error) return;
    void invoke("drag_committed");
  };

  const onMoveDown = (event: MouseEvent<HTMLButtonElement>) => {
    event.stopPropagation();
    event.preventDefault();
    void getCurrentWindow().startDragging();
  };

  const frameClass = [styles.widget, failure ? styles.err : ""]
    .filter(Boolean)
    .join(" ");

  return (
    <div className={styles.shell}>
      <div className={frameClass} onMouseDown={onBodyDown}>
        {src ? <img className={styles.shot} src={src} alt="" draggable={false} /> : null}
        <div className={styles.status}>
          {failure ? (
            <span className={styles.fail} role="alert">
              {copyFailureText(failure, t)}
            </span>
          ) : (
            <>
              {t.common.copied} <span className={styles.check}>✓</span>
            </>
          )}
        </div>
        <div className={styles.pills}>
          <button
            type="button"
            className={`${styles.lift} ${styles.pill}`}
            onMouseDown={stop}
            onClick={() =>
              void invoke("recopy")
                .then(() => setFailure(null))
                .catch((reason: unknown) => setFailure(failureCode(reason)))
            }
          >
            {t.common.copy}
          </button>
          <button
            type="button"
            className={`${styles.lift} ${styles.pill}`}
            onMouseDown={stop}
            onClick={() => void invoke("save_committed")}
          >
            {t.common.save}
          </button>
        </div>
        <button
          type="button"
          className={`${styles.corner} ${styles.tl} ${styles.lift}`}
          title={t.common.close}
          onMouseDown={stop}
          onClick={() => void invoke("close_widget")}
        >
          <IconClose />
        </button>
        <button
          type="button"
          className={`${styles.corner} ${styles.tr} ${styles.lift}`}
          title={t.common.annotate}
          onMouseDown={stop}
          onClick={openEditor}
        >
          <IconAnnotate />
        </button>
        <button
          type="button"
          className={`${styles.corner} ${styles.br} ${styles.lift}`}
          title={t.common.move}
          onMouseDown={onMoveDown}
        >
          <IconMove />
        </button>
      </div>
    </div>
  );
}
