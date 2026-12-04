import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useLang } from "./uselang";

type Snapshot = {
  combo: string;
  hits: number;
  registered: boolean;
};

type HotkeyPayload = {
  hits: number;
  combo: string;
};

type FailedPayload = {
  combo: string;
  reason: string;
};

export default function App() {
  const { t } = useLang();
  const [hits, setHits] = useState(0);
  const [registered, setRegistered] = useState(false);
  const [combo, setCombo] = useState("Alt+S");
  const [fallback, setFallback] = useState("");
  const [incomingDrop, setIncomingDrop] = useState(false);

  useEffect(() => {
    let cancelled = false;
    const apply = (s: Snapshot) => {
      if (cancelled) return;
      setHits(s.hits);
      setRegistered(s.registered);
      setCombo(s.combo);
    };
    invoke<Snapshot>("hotkey_snapshot").then(apply).catch(() => {
      /* hors runtime Tauri */
    });
    const unlistenHit = listen<HotkeyPayload>("hotkey", (e) => {
      if (cancelled) return;
      setHits(e.payload.hits);
      setRegistered(true);
      setCombo(e.payload.combo);
    });
    const unlistenFail = listen<FailedPayload>("hotkey-failed", (e) => {
      if (cancelled) return;
      setRegistered(false);
      if (e.payload.combo) setCombo(e.payload.combo);
    });
    const unlistenDrop = listen("tauri://drag-drop", () => {
      if (cancelled) return;
      setIncomingDrop(true);
    });
    return () => {
      cancelled = true;
      unlistenHit.then((fn) => fn());
      unlistenFail.then((fn) => fn());
      unlistenDrop.then((fn) => fn());
    };
  }, []);

  const applyFallback = () => {
    const next = fallback.trim();
    if (!next) return;
    invoke<Snapshot>("set_hotkey", { combo: next })
      .then((s) => {
        setHits(s.hits);
        setRegistered(s.registered);
        setCombo(s.combo);
      })
      .catch(() => setRegistered(false));
  };

  const bancLabel = hits > 0 ? `${t.bench.title} · ${hits}` : t.bench.title;

  return (
    <div className="ns-shell" style={{ background: "var(--ns-bg)" }}>
      <button
        type="button"
        onMouseDown={(e) => {
          e.preventDefault();
          void invoke("start_drag_out");
        }}
      >
        {bancLabel}
      </button>
      <p className={registered ? "ns-hotkey-ok" : "ns-hotkey-fail"}>
        {registered ? t.bench.active : t.bench.failed}
        {" · "}
        {combo}
      </p>
      <p className="ns-hotkey-ok">{incomingDrop ? t.bench.dropYes : t.bench.dropNo}</p>
      <label className="ns-fallback">
        {t.bench.fallback}
        <input
          value={fallback}
          onChange={(e) => setFallback(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") applyFallback();
          }}
          placeholder="Alt+Shift+S"
          spellCheck={false}
        />
      </label>
    </div>
  );
}
