import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { copyFailureText, failureCode } from "./failures";
import { useLang } from "./uselang";
import "./stack.css";

type StackItem = {
  id: number;
  path: string;
  width: number;
  height: number;
  bytes: number;
  kind: "zone" | "window" | "fullscreen";
  captured_at: number;
  age: string;
  /** Moins d'une minute : l'entrée est marquée « à l'instant », quelle que soit la langue. */
  fresh: boolean;
  size: string;
  /** Vignette faite au commit (URL data:, grand côté ≤ 480 px) — jamais le fichier plein. */
  thumb: string | null;
};

type Snapshot = {
  items: StackItem[];
  cap: number;
};

function IconCopy() {
  return (
    <svg width="13" height="13" viewBox="0 0 24 24" aria-hidden="true">
      <g fill="none" stroke="currentColor" strokeWidth="1.75">
        <rect x="8.4" y="8.4" width="12.2" height="12.2" rx="1.6" />
        <path d="M5.4 15.6H4.6A1.2 1.2 0 0 1 3.4 14.4V4.6A1.2 1.2 0 0 1 4.6 3.4h9.8A1.2 1.2 0 0 1 15.6 4.6v0.8" />
      </g>
    </svg>
  );
}

function IconAnnotate() {
  return (
    <svg width="13" height="13" viewBox="0 0 24 24" aria-hidden="true">
      <g fill="none" stroke="currentColor" strokeWidth="1.75">
        <path d="M4.2 19.8L19.4 4.6" />
        <path d="M12.4 4.6h7v7" />
      </g>
    </svg>
  );
}

function IconSave() {
  return (
    <svg width="13" height="13" viewBox="0 0 24 24" aria-hidden="true">
      <g fill="none" stroke="currentColor" strokeWidth="1.75">
        <path d="M12 3.4v10.6" />
        <path d="M7.4 9.4L12 14l4.6-4.6" />
        <path d="M3.6 16.4v2.6a1.4 1.4 0 0 0 1.4 1.4h14a1.4 1.4 0 0 0 1.4-1.4v-2.6" />
      </g>
    </svg>
  );
}

function IconKind({ kind }: { kind: StackItem["kind"] }) {
  if (kind === "window") {
    return (
      <svg width="12" height="12" viewBox="0 0 24 24" aria-hidden="true">
        <g fill="none" stroke="currentColor" strokeWidth="1.75">
          <rect x="2.6" y="4.6" width="18.8" height="14.8" rx="1.6" />
          <path d="M2.6 9.2h18.8" />
        </g>
      </svg>
    );
  }
  if (kind === "fullscreen") {
    return (
      <svg width="12" height="12" viewBox="0 0 24 24" aria-hidden="true">
        <g fill="none" stroke="currentColor" strokeWidth="1.75">
          <rect x="2.6" y="3.9" width="18.8" height="13.4" rx="1.6" />
          <path d="M12 17.3v3.3" />
          <path d="M8.4 20.6h7.2" />
        </g>
      </svg>
    );
  }
  return (
    <svg width="12" height="12" viewBox="0 0 24 24" aria-hidden="true">
      <g fill="none" stroke="currentColor" strokeWidth="1.75">
        <path d="M9 3.5H3.5V9" />
        <path d="M15 3.5h5.5V9" />
        <path d="M9 20.5H3.5V15" />
        <path d="M15 20.5h5.5V15" />
      </g>
    </svg>
  );
}

function MarkInk() {
  return (
    <svg className="ns-stack-mark" viewBox="0 0 96 96" aria-hidden="true">
      <g fill="currentColor">
        <rect x="12" y="12" width="10" height="72" />
        <rect x="12" y="74" width="72" height="10" />
        <rect x="74" y="44" width="10" height="30" />
        <rect x="12" y="12" width="40" height="10" />
        <g opacity="0.45">
          <rect x="29" y="52" width="15" height="3" />
          <rect x="29" y="64" width="15" height="3" />
          <rect x="29" y="52" width="3" height="15" />
          <rect x="41" y="52" width="3" height="15" />
        </g>
        <rect x="44" y="37" width="15" height="15" />
        <rect x="59" y="22" width="15" height="15" />
        <rect x="74" y="7" width="15" height="15" />
      </g>
    </svg>
  );
}

export default function Stack() {
  const { lang, t } = useLang();
  const [items, setItems] = useState<StackItem[]>([]);
  const [cap, setCap] = useState(10);
  const [failure, setFailure] = useState<string | null>(null);

  const load = useCallback(() => {
    invoke<Snapshot>("stack_snapshot")
      .then((snap) => {
        setItems(snap.items);
        setCap(snap.cap);
      })
      .catch(() => {
        setItems([]);
      });
  }, []);

  // Âge et taille sont libellés par Rust dans la langue des préférences : on recharge à chaque
  // langue, la première comprise.
  useEffect(() => {
    load();
  }, [load, lang]);

  useEffect(() => {
    let gone = false;
    const ready = listen("stack-changed", () => {
      if (!gone) load();
    });
    return () => {
      gone = true;
      void ready.then((unlisten) => unlisten());
    };
  }, [load]);

  const onCopy = (id: number) => {
    void invoke("stack_copy", { id })
      .then(() => setFailure(null))
      .catch((reason: unknown) => setFailure(failureCode(reason)));
  };
  const onAnnotate = (id: number) => {
    void invoke("stack_annotate", { id });
  };
  const onSave = (id: number) => {
    void invoke("stack_save", { id });
  };
  const onClear = () => {
    void invoke("stack_clear").then(() => load());
  };

  return (
    <div className="ns-stack">
      <h1 className="ns-stack-title">{t.stack.title}</h1>
      {items.length === 0 ? (
        <div className="ns-stack-empty">
          <MarkInk />
          <h2>{t.stack.emptyTitle}</h2>
          <p>
            {t.stack.emptyBody} <kbd>Alt</kbd> <kbd>S</kbd>.
          </p>
        </div>
      ) : (
        <div className="ns-stack-grid">
          {items.map((item) => (
            <article key={item.id} className="stk">
              <div className="th">
                {item.thumb ? <img src={item.thumb} alt="" /> : null}
                <div className="acts">
                  <button
                    type="button"
                    className="tbtn"
                    aria-label={t.common.copy}
                    onClick={() => onCopy(item.id)}
                  >
                    <IconCopy />
                  </button>
                  <button
                    type="button"
                    className="tbtn"
                    aria-label={t.common.annotate}
                    onClick={() => onAnnotate(item.id)}
                  >
                    <IconAnnotate />
                  </button>
                  <button
                    type="button"
                    className="tbtn"
                    aria-label={t.common.save}
                    onClick={() => onSave(item.id)}
                  >
                    <IconSave />
                  </button>
                </div>
              </div>
              <div className={item.fresh ? "meta now" : "meta"}>
                <IconKind kind={item.kind} />
                <span>{item.age}</span>
              </div>
              <div className="meta">{item.size}</div>
            </article>
          ))}
        </div>
      )}
      <div className="ns-stack-foot">
        {failure ? (
          <span className="hint fail" role="alert">
            {copyFailureText(failure, t)}
          </span>
        ) : (
          <span className="hint">{t.stack.foot(items.length, cap)}</span>
        )}
        <span className="sp" />
        <button type="button" className="btn b-gho sm" onClick={onClear}>
          {t.stack.clear}
        </button>
      </div>
    </div>
  );
}
