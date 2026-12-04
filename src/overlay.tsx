import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type PointerEvent,
} from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  intersectLocal,
  isCommitSize,
  normalizeRect,
  toVirtual,
  zoneHud,
  type Bounds,
  type Rect,
} from "./select";
import {
  canTrace,
  freshSession,
  fullscreenHud,
  isUnveiled,
  keyAction,
  pointerInsideAfter,
  selectMode,
  takesModeEcho,
  toggleWindowMode,
  type Mode,
  type PointerKind,
} from "./modes";
import {
  topmostAt,
  windowHud,
  type VirtualPoint,
  type WindowRect,
} from "./windowmode";
import HintBar from "./hintbar";
import { useLang } from "./uselang";
import { frameSeq, parseFrame, webviewHost, type SharedBufferEvent } from "./rawframe";
import "./overlay.css";

/**
 * Ce que le backend dit à CET overlay de son écran gelé : bounds virtuels, échelle, rang.
 * Les pixels arrivent à part, bruts, par `overlay_frame` : aucun fichier, aucun PNG.
 */
type Frozen = {
  index: number;
  bounds: Bounds;
  scale: number;
  /** Rang de session de cet écran : 1 = primaire. Le backend n'envoie aucun libellé. */
  rank: number;
};

type Trace = {
  x0: number;
  y0: number;
  x1: number;
  y1: number;
  dragging: boolean;
};

/**
 * Le tracé tel que le backend le rediffuse : le rectangle sur le bureau virtuel, et les cotes
 * de l'image que la composition livrera.
 *
 * Les **autres** overlays, et les cotes HUD, peignent exclusivement ceci. L'écran qui tient
 * le pointeur a le droit de peindre sa part locale en avance (amendement 2026-08-28) ; le
 * commit, lui, ne lit que le tracé mémorisé.
 */
type Painted = {
  rect: Rect;
  width: number;
  height: number;
};

// Overlay = taille physique du moniteur, canvas étiré à 100 %
// → clientX/Y × devicePixelRatio = px du bitmap gelé, locaux à ce moniteur.
function toPhysical(client: number, dpr: number): number {
  return Math.round(client * dpr);
}

/** Tracé exprimé sur le bureau virtuel : c'est le référentiel commun aux N overlays. */
function virtualRect(trace: Trace, dpr: number, bounds: Bounds): Rect {
  const start = toVirtual(toPhysical(trace.x0, dpr), toPhysical(trace.y0, dpr), bounds);
  const end = toVirtual(toPhysical(trace.x1, dpr), toPhysical(trace.y1, dpr), bounds);
  return normalizeRect(start.x, start.y, end.x, end.y);
}

/**
 * Marquee of this overlay during a zone gesture.
 * The pointer screen paints `localVirtual` immediately; everyone else paints `paintedRect`.
 */
function gestureLocal(
  dragging: boolean,
  localVirtual: Rect | null,
  paintedRect: Rect | null,
  bounds: Bounds,
): Rect | null {
  const rect = dragging && localVirtual !== null ? localVirtual : paintedRect;
  if (!rect) return null;
  return intersectLocal(rect, bounds);
}


/** Position du pointeur sur le bureau virtuel, en px physiques. */
function pointerVirtual(
  clientX: number,
  clientY: number,
  dpr: number,
  bounds: Bounds,
): VirtualPoint {
  return toVirtual(toPhysical(clientX, dpr), toPhysical(clientY, dpr), bounds);
}

function hudPosition(x: number, y: number): { left: number; top: number } {
  const pad = 12;
  const approxW = 96;
  const approxH = 24;
  const left =
    x + pad + approxW > window.innerWidth ? Math.max(0, x - pad - approxW) : x + pad;
  const top =
    y + pad + approxH > window.innerHeight ? Math.max(0, y - pad - approxH) : y + pad;
  return { left, top };
}

export default function Overlay() {
  const { t } = useLang();
  const [frozen, setFrozen] = useState<Frozen | null>(null);
  const [trace, setTrace] = useState<Trace | null>(null);
  // Ce que le backend dit de peindre : le rectangle virtuel et les cotes de l'ensemble.
  const [painted, setPainted] = useState<Painted | null>(null);
  const [mode, setMode] = useState<Mode>("zone");
  const [pointerInside, setPointerInside] = useState(false);
  // Rectangles anonymes des fenêtres gelées, de l'avant vers l'arrière. Quatre nombres chacun :
  // le backend n'envoie ni titre, ni identifiant.
  const [rects, setRects] = useState<WindowRect[]>([]);
  const [hover, setHover] = useState<number | null>(null);
  const [pointer, setPointer] = useState<{ x: number; y: number } | null>(null);
  // Le mode courant, lisible depuis le handler clavier : celui-ci est posé une seule fois
  // (effet à dépendances vides) et capturerait sinon le mode du premier rendu.
  const modeRef = useRef<Mode>("zone");
  const pendingTraceRef = useRef<Trace | null>(null);
  const traceRafRef = useRef<number | null>(null);
  // L'image gelée se peint ici, octets bruts. Le numéro de demande écarte une réponse arrivée
  // après une demande plus récente, ou après la fin de la session.
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const frameSeqRef = useRef(0);

  // Bascule de mode appliquée localement PUIS diffusée : un clic ou un Espace sur UN overlay
  // change le mode de TOUS — le voile fort et l'aperçu plein écran sont des propriétés de
  // l'ensemble, pas de la webview qui a reçu le geste.
  const resetTo = useCallback((next: Mode) => {
    modeRef.current = next;
    setMode(next);
    // Le tracé libre s'efface à la bascule, et n'écrit rien dans le presse-papiers.
    setTrace(null);
    setHover(null);
  }, []);
  const applyMode = useCallback(
    (next: Mode) => {
      resetTo(next);
      void invoke("set_mode", { mode: next }).catch(() => {
        /* hors runtime Tauri */
      });
    },
    [resetTo],
  );

  useEffect(() => {
    const load = (payload: Frozen) => {
      setFrozen(payload);
      setTrace(null);
      // Le backend efface aussi le tracé au début de `begin` (`clear_trace`) et sa diffusion
      // est la source ; ce zéro-ci ne couvre que le cas d'un overlay caché qui aurait manqué
      // l'événement — la classe de défaut mesurée au banc du lot 2.2 (état React survivant).
      setPainted(null);
      // Chaque Alt+S rouvre sur un état neuf : mode zone, et aucun survol hérité de la
      // session précédente (l'overlay a été caché, pas détruit — son état a survécu).
      const start = freshSession();
      setMode(start.mode);
      modeRef.current = start.mode;
      setPointerInside(start.pointerInside);
      setHover(start.hover);
    };
    // Les octets reçus, peints tels quels : RGBA brut, px physiques, sans décodage ni copie.
    const paint = (buffer: ArrayBuffer, seq: number) => {
      if (seq !== frameSeqRef.current) return;
      const canvas = canvasRef.current;
      const frame = parseFrame(buffer);
      if (!canvas || !frame) return;
      canvas.width = frame.width;
      canvas.height = frame.height;
      canvas
        .getContext("2d")
        ?.putImageData(new ImageData(frame.pixels, frame.width, frame.height), 0, 0);
      // L'image est à l'écran une image d'animation plus tard : le journal de latence de
      // l'appui note cet instant, sous le numéro de la demande. Un nombre, rien d'autre.
      requestAnimationFrame(() => {
        void invoke("overlay_painted", { seq }).catch(() => {
          /* hors runtime Tauri */
        });
      });
    };
    // L'event ne PORTE pas l'aperçu : cet overlay tire le sien, résolu par son étiquette de
    // fenêtre. Un aperçu qui voyage peut se tromper de fenêtre (banc CDP du 2026-08-24).
    const pull = () => {
      const seq = ++frameSeqRef.current;
      invoke<Frozen>("overlay_snapshot")
        .then(load)
        .catch(() => {
          /* hors runtime Tauri, ou aucun gel en cours */
        });
      // Les pixels de SON écran, par la même résolution : aucun PNG n'est encodé pour les
      // montrer, le seul PNG d'une session est celui de sa validation. Ils arrivent par le
      // tampon partagé de WebView2 (`onShared`) ; la réponse ne les porte qu'en repli.
      invoke<ArrayBuffer>("overlay_frame", { seq })
        .then((buffer) => {
          if (buffer.byteLength > 0) paint(buffer, seq);
        })
        .catch(() => {
          /* hors runtime Tauri, ou aucun gel en cours */
        });
      // La liste des fenêtres du gel, tirée par le même chemin que l'aperçu : des rectangles
      // anonymes, dans l'ordre décidé par Rust.
      invoke<WindowRect[]>("window_rects")
        .then(setRects)
        .catch(() => {
          /* hors runtime Tauri, ou aucun gel en cours */
        });
    };
    // Fin de session (validation, Échap, gel en échec), l'overlay déjà caché : l'image est
    // oubliée et la surface du canvas rendue. Un overlay réutilisé ne remontre jamais la
    // capture précédente.
    const release = () => {
      frameSeqRef.current += 1;
      setFrozen(null);
      const canvas = canvasRef.current;
      if (canvas) {
        canvas.width = 0;
        canvas.height = 0;
      }
    };
    // L'image gelée en mémoire partagée : peinte sous le numéro de sa demande, puis rendue
    // aussitôt — le canvas en garde sa copie, la page ne retient aucun tampon.
    const host = webviewHost();
    const onShared = (event: SharedBufferEvent) => {
      const buffer = event.getBuffer();
      const seq = frameSeq(event.additionalData);
      if (seq !== null) paint(buffer, seq);
      host?.releaseBuffer(buffer);
    };
    host?.addEventListener("sharedbufferreceived", onShared);
    pull();
    const unlisten = listen("overlay-frozen", pull);
    const unlistenReleased = listen("overlay-released", release);
    // Un clic sur la barre d'UN overlay change le mode de TOUS : l'aperçu plein écran
    // démasque un écran et laisse le voile sur les autres, c'est une propriété de l'ensemble.
    // Rust rediffuse le mode à TOUS les overlays, celui du geste compris : l'écho du mode déjà
    // courant ne remet rien à zéro — ni la fenêtre allumée, ni le tracé commencé depuis.
    const unlistenMode = listen<{ mode: Mode }>("overlay-mode", (event) => {
      if (takesModeEcho(modeRef.current, event.payload.mode)) resetTo(event.payload.mode);
    });
    // Le tracé courant, diffusé à TOUS les overlays : chacun en peint sa part, et affiche les
    // cotes de l'ensemble. `null` quand il n'y a plus rien à peindre.
    const unlistenTrace = listen<Painted | null>("overlay-trace", (event) => {
      setPainted(event.payload ?? null);
    });
    const onKey = (event: KeyboardEvent) => {
      const action = keyAction(event.key);
      if (!action) return;
      event.preventDefault();
      if (action === "cancel") {
        void invoke("cancel_session");
        return;
      }
      if (action === "window") {
        // Espace bascule zone ↔ fenêtre, sur cet overlay et sur tous les autres.
        applyMode(toggleWindowMode(modeRef.current));
        return;
      }
      // ⏎ n'emporte aucune charge utile : Rust résout l'écran du curseur à cet instant.
      void invoke("commit_fullscreen");
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
      host?.removeEventListener("sharedbufferreceived", onShared);
      if (traceRafRef.current != null) {
        cancelAnimationFrame(traceRafRef.current);
        traceRafRef.current = null;
      }
      void unlisten.then((off) => off());
      void unlistenReleased.then((off) => off());
      void unlistenMode.then((off) => off());
      void unlistenTrace.then((off) => off());
    };
  }, [applyMode, resetTo]);

  // « Pointeur dedans » n'a qu'un écrivain hors de l'état neuf de session : chaque événement
  // de pointeur passe ici, et `pointerInsideAfter` décide. `down` est pris en phase de
  // CAPTURE sur la surface : la barre d'indication arrête `pointerdown` en bouillonnement, et
  // un clic sur « Plein écran » sans avoir bougé (aucun `enter` ni `move` depuis l'affichage)
  // doit démasquer l'écran qui porte le pointeur.
  const trackPointer = (kind: PointerKind) => {
    setPointerInside(pointerInsideAfter(kind));
  };

  // Le survol donne le clavier à cet overlay : Échap répond quel que soit l'écran.
  const onPointerEnter = () => {
    trackPointer("enter");
    void invoke("focus_overlay").catch(() => {
      /* hors runtime Tauri */
    });
  };

  const cancelScheduledTrace = () => {
    if (traceRafRef.current != null) {
      cancelAnimationFrame(traceRafRef.current);
      traceRafRef.current = null;
    }
    pendingTraceRef.current = null;
  };

  const onPointerLeave = () => {
    trackPointer("leave");
    cancelScheduledTrace();
    setTrace(null);
    setHover(null);
    setPointer(null);
  };

  const chooseMode = (clicked: Mode) => {
    const next = selectMode(mode, clicked);
    if (next === mode) return;
    applyMode(next);
  };

  /**
   * Envoie le rectangle virtuel courant au backend, qui le mémorise et le rediffuse à tous les
   * overlays. Rend la promesse : le commit doit partir **après** le dernier envoi.
   */
  const reportTrace = (current: Trace) => {
    if (!frozen) return Promise.resolve();
    const scale = window.devicePixelRatio || 1;
    const global = virtualRect(current, scale, frozen.bounds);
    return invoke("zone_trace", {
      x: global.x,
      y: global.y,
      width: global.width,
      height: global.height,
    }).catch(() => {
      /* hors runtime Tauri, ou aucun gel en cours */
    });
  };

  const flushTrace = () => {
    traceRafRef.current = null;
    const current = pendingTraceRef.current;
    pendingTraceRef.current = null;
    if (current) void reportTrace(current);
  };

  const scheduleTrace = (current: Trace) => {
    pendingTraceRef.current = current;
    if (traceRafRef.current != null) return;
    traceRafRef.current = requestAnimationFrame(flushTrace);
  };

  const onPointerDown = (event: PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0) return;
    if (mode === "window") {
      // Clic en mode fenêtre : on commite **l'index de la fenêtre peinte**, c'est-à-dire
      // `hover` lui-même — pas un hit-test refait au clic. Peint et croppé sont alors le même
      // objet, et non deux faits qu'il faudrait réconcilier (jurisprudence règle 3). Rust
      // n'accepte qu'un index de sa propre liste gelée : un rectangle n'est pas rejeté, il
      // est inexprimable.
      // Bureau nu, ou pointeur qui n'a pas encore bougé sur cet overlay : le clic est un
      // no-op, l'overlay reste levé.
      if (hover === null) return;
      void invoke("commit_window", { index: hover });
      return;
    }
    if (!canTrace(mode)) return;
    event.currentTarget.setPointerCapture(event.pointerId);
    setTrace({
      x0: event.clientX,
      y0: event.clientY,
      x1: event.clientX,
      y1: event.clientY,
      dragging: true,
    });
  };

  const onPointerMove = (event: PointerEvent<HTMLDivElement>) => {
    trackPointer("move");
    setPointer({ x: event.clientX, y: event.clientY });
    if (mode === "window") {
      // La cible change AU PIXEL : le hit-test tourne à chaque mouvement, sans transition et
      // sans aller-retour IPC — la liste des rectangles est déjà là, tirée au gel.
      const scale = window.devicePixelRatio || 1;
      const point = frozen
        ? pointerVirtual(event.clientX, event.clientY, scale, frozen.bounds)
        : null;
      setHover(point ? topmostAt(point, rects) : null);
      return;
    }
    if (!trace?.dragging || !frozen) return;
    const next: Trace = { ...trace, x1: event.clientX, y1: event.clientY };
    setTrace(next);
    // Cadence ≤ 16 ms : un seul envoi par frame. Le liséré local, lui, est déjà posé.
    scheduleTrace(next);
  };

  const onPointerUp = (event: PointerEvent<HTMLDivElement>) => {
    if (!trace?.dragging || !frozen) return;
    const dpr = window.devicePixelRatio || 1;
    const next: Trace = { ...trace, x1: event.clientX, y1: event.clientY, dragging: false };
    const global = virtualRect(next, dpr, frozen.bounds);
    // Filtre de geste : un clic sans glissement n'est pas un tracé. La borne de l'IMAGE, elle,
    // est tenue côté Rust (`MIN_COMMIT_PX`) sur la composition, qui peut être plus grande que
    // le rectangle virtuel quand une part est agrandie.
    if (!isCommitSize(global.width, global.height)) {
      cancelScheduledTrace();
      setTrace(null);
      return;
    }
    setTrace(next);
    // Le dernier point du geste part AVANT le commit : le commit prend le tracé mémorisé, et
    // il doit prendre celui du relâchement, pas celui du dernier mouvement.
    cancelScheduledTrace();
    void reportTrace(next).then(() => invoke("commit_zone"));
  };

  const dpr = window.devicePixelRatio || 1;
  const localVirtual =
    trace && frozen && mode === "zone"
      ? virtualRect(trace, dpr, frozen.bounds)
      : null;
  // Écran du geste : part locale tout de suite. Les autres écrans : intersection de
  // `painted.rect` (lot 2.4). Le commit ne lit toujours que le tracé mémorisé.
  const local =
    !frozen || mode !== "zone"
      ? null
      : trace?.dragging && localVirtual
        ? gestureLocal(true, localVirtual, null, frozen.bounds)
        : painted
          ? intersectLocal(painted.rect, frozen.bounds)
          : null;
  const cssRect = local
    ? {
        x: local.x / dpr,
        y: local.y / dpr,
        width: local.width / dpr,
        height: local.height / dpr,
      }
    : null;
  const hud = trace && cssRect ? hudPosition(trace.x1, trace.y1) : null;
  // Mode fenêtre : la fenêtre survolée, ramenée en px CSS locaux à cet écran.
  const target = mode === "window" && hover !== null ? (rects[hover] ?? null) : null;
  const winCss =
    target && frozen
      ? {
          left: (target.x - frozen.bounds.x) / dpr,
          top: (target.y - frozen.bounds.y) / dpr,
          width: target.width / dpr,
          height: target.height / dpr,
        }
      : null;
  const winHud = pointer ? hudPosition(pointer.x, pointer.y) : null;
  // Aperçu plein écran : cet écran se démasque s'il porte le curseur, les autres gardent
  // leur voile. Le HUD donne les cotes physiques et l'échelle — jamais le nom du moniteur.
  const unveiled = frozen !== null && isUnveiled(mode, pointerInside);

  return (
    <div
      className="ns-overlay"
      onPointerDownCapture={() => trackPointer("down")}
      onPointerEnter={onPointerEnter}
      onPointerLeave={onPointerLeave}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onPointerCancel={onPointerUp}
    >
      {/* Overlay = taille physique du moniteur, canvas étiré à 100 % : 1 px de l'image gelée
          par px physique. Toujours monté, vide (0 × 0) hors session. */}
      <canvas ref={canvasRef} className="ns-overlay-frame" aria-hidden="true" />
      {unveiled && frozen ? (
        <>
          <div className="ns-overlay-fullframe" />
          <div className="ns-overlay-hud ns-overlay-hud-center">
            {fullscreenHud(
              frozen.bounds.width,
              frozen.bounds.height,
              frozen.scale,
              frozen.rank,
              t,
            )}
          </div>
        </>
      ) : mode === "window" ? (
        target && winCss ? (
          <>
            <div className="ns-overlay-winhl" style={winCss} />
            <div className="ns-overlay-hud" style={winHud ?? undefined}>
              {windowHud(target.width, target.height, t)}
            </div>
          </>
        ) : (
          <div className="ns-overlay-veil-strong" />
        )
      ) : cssRect ? (
        <>
          <div
            className="ns-overlay-marquee"
            style={{
              left: cssRect.x,
              top: cssRect.y,
              width: cssRect.width,
              height: cssRect.height,
            }}
          />
          {/* Le HUD suit le pointeur, donc il ne s'affiche que sur l'écran qui tient le
              geste ; le marquee, lui, se peint sur chaque écran que la zone touche. Les
              cotes sont celles de L'ENSEMBLE, calculées par Rust — jamais celles de la part
              locale (limite du lot 2.1, levée ici). */}
          {hud && painted ? (
            <div className="ns-overlay-hud" style={hud}>
              {zoneHud(painted.width, painted.height)}
            </div>
          ) : null}
        </>
      ) : (
        <div className="ns-overlay-veil" />
      )}
      <HintBar mode={mode} onSelect={chooseMode} t={t} />
    </div>
  );
}
