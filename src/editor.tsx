import { useEffect, useRef, useState, type MouseEvent, type PointerEvent } from "react";
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { scaleLabel } from "./modes";
import {
  blurPatch,
  imagePoint,
  paintMarks,
  type Placed,
} from "./raster";
import {
  TOOLS,
  SWATCHES,
  STROKES,
  defaults,
  emptyHistory,
  placeArrow,
  placeBlur,
  placeRect,
  placeText,
  pushMark,
  redo,
  selectTool,
  textFrame,
  toolByKey,
  undo,
  type History,
  type Mark,
  type Point,
  type ToolId,
} from "./tools";
import {
  ZOOM_DEFAULT,
  fitZoom,
  openingZoom,
  viewSize,
  zoomIn,
  zoomLabel,
  zoomOut,
} from "./zoom";
import { GENERIC_FAILURE, copyFailureText, exportPng, failureCode } from "./failures";
import { useLang } from "./uselang";
import "./editor.css";

type Snapshot = {
  path: string;
  width: number;
  height: number;
  scale: number;
};

function ToolIcon({ id }: { id: ToolId }) {
  if (id === "arrow") {
    return (
      <svg width="18" height="18" viewBox="0 0 24 24" aria-hidden="true">
        <g fill="none" stroke="currentColor" strokeWidth="1.75">
          <path d="M4.2 19.8L19.4 4.6" />
          <path d="M12.4 4.6h7v7" />
        </g>
      </svg>
    );
  }
  if (id === "rect") {
    return (
      <svg width="18" height="18" viewBox="0 0 24 24" aria-hidden="true">
        <rect x="3.4" y="5.6" width="17.2" height="12.8" rx="1" fill="none" stroke="currentColor" strokeWidth="1.75" />
      </svg>
    );
  }
  if (id === "text") {
    return (
      <svg width="18" height="18" viewBox="0 0 24 24" aria-hidden="true">
        <g fill="none" stroke="currentColor" strokeWidth="1.75">
          <path d="M4.6 7.2V4.6h14.8v2.6" />
          <path d="M12 4.6v14.8" />
          <path d="M8.4 19.4h7.2" />
        </g>
      </svg>
    );
  }
  return (
    <svg width="18" height="18" viewBox="0 0 24 24" aria-hidden="true">
      <g fill="currentColor">
        <rect x="3.4" y="4.2" width="5" height="5" opacity="0.9" />
        <rect x="9.6" y="4.2" width="5" height="5" opacity="0.5" />
        <rect x="15.8" y="4.2" width="5" height="5" opacity="0.26" />
        <rect x="3.4" y="9.8" width="5" height="5" opacity="0.5" />
        <rect x="9.6" y="9.8" width="5" height="5" opacity="0.26" />
        <rect x="15.8" y="9.8" width="5" height="5" opacity="0.72" />
        <rect x="3.4" y="15.4" width="5" height="5" opacity="0.26" />
        <rect x="9.6" y="15.4" width="5" height="5" opacity="0.82" />
        <rect x="15.8" y="15.4" width="5" height="5" opacity="0.44" />
      </g>
    </svg>
  );
}

function stop(event: PointerEvent<HTMLElement>) {
  event.stopPropagation();
}

function asPlaced(mark: Mark, id: number, patch?: string): Placed {
  return { ...mark, id, patch };
}

/** Rasterize committed marks onto the capture once for Copier / Terminé / Enregistrer / Glisser. */
async function rasterizeAnnotated(img: HTMLImageElement, marks: Placed[]): Promise<Uint8Array> {
  const canvas = document.createElement("canvas");
  canvas.width = img.naturalWidth;
  canvas.height = img.naturalHeight;
  const ctx = canvas.getContext("2d");
  if (!ctx) return new Uint8Array();
  ctx.drawImage(img, 0, 0);
  paintMarks(ctx, marks);
  const blob = await new Promise<Blob | null>((resolve) => {
    canvas.toBlob(resolve, "image/png");
  });
  if (!blob) return new Uint8Array();
  return new Uint8Array(await blob.arrayBuffer());
}

export default function Editor() {
  const { t } = useLang();
  const start = defaults();
  const [src, setSrc] = useState<string | null>(null);
  const [nat, setNat] = useState({ w: 0, h: 0 });
  const [active, setActive] = useState<ToolId>(start.tool);
  const [swatch, setSwatch] = useState(start.swatch);
  const [stroke, setStroke] = useState(start.stroke);
  const [history, setHistory] = useState<History>(emptyHistory);
  const [draft, setDraft] = useState<Mark | null>(null);
  const [editing, setEditing] = useState<number | null>(null);
  const [draftText, setDraftText] = useState("");
  const [copied, setCopied] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const [zoom, setZoom] = useState(ZOOM_DEFAULT);
  const [scale, setScale] = useState(1);
  const [dragging, setDragging] = useState(false);
  const imgRef = useRef<HTMLImageElement | null>(null);
  const bodyRef = useRef<HTMLDivElement | null>(null);
  const opened = useRef(false);
  const nextId = useRef(0);
  const drag = useRef<{ from: Point; pointerId: number } | null>(null);
  const copyRef = useRef<() => void>(() => {});
  const saveRef = useRef<() => void>(() => {});
  const marks = history.present as Placed[];

  const pngPayload = async () => {
    const img = imgRef.current;
    if (!img) return null;
    const png = await exportPng(() => rasterizeAnnotated(img, marks));
    if (typeof png === "string") {
      setCopied(false);
      setFailure(png);
      return null;
    }
    return png;
  };

  const copyAnnotated = async () => {
    const png = await pngPayload();
    if (!png) return;
    try {
      await invoke("copy_annotated", png);
      setFailure(null);
      setCopied(true);
    } catch (reason) {
      setCopied(false);
      setFailure(failureCode(reason));
    }
  };
  const saveAnnotated = async () => {
    const png = await pngPayload();
    if (!png) return;
    try {
      await invoke("save_annotated", png);
      setFailure(null);
    } catch (reason) {
      setCopied(false);
      setFailure(failureCode(reason));
    }
  };
  const saveSilent = async () => {
    const png = await pngPayload();
    if (!png) return;
    try {
      await invoke("save_annotated_silent", png);
      setFailure(null);
    } catch (reason) {
      setCopied(false);
      setFailure(failureCode(reason));
    }
  };
  const finishEditor = async () => {
    const png = await pngPayload();
    if (!png) return;
    try {
      await invoke("finish_editor", png);
    } catch (reason) {
      setCopied(false);
      setFailure(failureCode(reason));
    }
  };
  const onFit = () => {
    const box = bodyRef.current;
    if (!box || nat.w < 1 || nat.h < 1) return;
    setZoom(fitZoom(nat.w, nat.h, box.clientWidth, box.clientHeight));
  };
  // La fenêtre a une taille fixe : la capture s'ouvre à 100 % si elle tient, sinon au plus
  // grand zoom qui tient. Une fois, au premier chargement ; ensuite le zoom est celui choisi.
  const applyOpeningZoom = (width: number, height: number) => {
    const box = bodyRef.current;
    if (opened.current || !box) return;
    opened.current = true;
    setZoom(openingZoom(width, height, box.clientWidth, box.clientHeight));
  };
  const onDragAnnotated = async (event: MouseEvent<HTMLButtonElement>) => {
    if (event.button !== 0) return;
    event.preventDefault();
    setDragging(true);
    try {
      const png = await pngPayload();
      if (png) await invoke("drag_annotated", png);
    } catch (reason) {
      setCopied(false);
      setFailure(failureCode(reason));
    } finally {
      setDragging(false);
    }
  };

  useEffect(() => {
    copyRef.current = () => {
      void copyAnnotated();
    };
    saveRef.current = () => {
      void saveAnnotated();
    };
  });

  useEffect(() => {
    invoke<Snapshot>("editor_snapshot")
      .then((snap) => {
        setSrc(convertFileSrc(snap.path));
        setNat({ w: snap.width, h: snap.height });
        setScale(snap.scale);
      })
      .catch(() => {
        /* hors runtime Tauri, ou aucun snapshot */
      });
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        void invoke("close_editor");
        return;
      }
      if (event.ctrlKey) {
        const key = event.key.toLowerCase();
        if (key === "c") {
          event.preventDefault();
          copyRef.current();
          return;
        }
        if (key === "s") {
          event.preventDefault();
          saveRef.current();
          return;
        }
        if (key === "z") {
          event.preventDefault();
          setHistory(event.shiftKey ? redo : undo);
          return;
        }
      }
      const target = event.target;
      if (
        target instanceof HTMLElement &&
        (target.tagName === "INPUT" || target.tagName === "TEXTAREA" || target.isContentEditable)
      ) {
        return;
      }
      const next = toolByKey(event.key);
      if (!next) return;
      event.preventDefault();
      setActive((current) => selectTool(current, next));
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  useEffect(() => {
    if (!copied) return;
    const timer = window.setTimeout(() => setCopied(false), 1600);
    return () => window.clearTimeout(timer);
  }, [copied]);

  const commitText = () => {
    if (editing === null) return;
    const id = editing;
    const value = draftText;
    setEditing(null);
    setDraftText("");
    setHistory((current) => {
      const present = current.present as Placed[];
      const next =
        value.trim() === ""
          ? present.filter((mark) => mark.id !== id)
          : present.map((mark) => (mark.id === id && mark.kind === "text" ? { ...mark, text: value } : mark));
      return { ...current, present: next };
    });
  };

  const onPointerDown = (event: PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0) return;
    const img = imgRef.current;
    if (!img) return;
    if (editing !== null) commitText();
    const from = imagePoint(img, event.clientX, event.clientY);
    if (active === "text") {
      const id = nextId.current;
      nextId.current += 1;
      setHistory((current) => pushMark(current, asPlaced(placeText(from.x, from.y, "", swatch), id)));
      setDraftText("");
      setEditing(id);
      return;
    }
    event.currentTarget.setPointerCapture(event.pointerId);
    drag.current = { from, pointerId: event.pointerId };
    if (active === "arrow") setDraft(placeArrow(from, from, swatch, stroke));
    else if (active === "rect") setDraft(placeRect(from, from, swatch, stroke));
    else setDraft(placeBlur(from, from, stroke));
  };

  const onPointerMove = (event: PointerEvent<HTMLDivElement>) => {
    const live = drag.current;
    const img = imgRef.current;
    if (!live || !img) return;
    const to = imagePoint(img, event.clientX, event.clientY);
    if (active === "arrow") setDraft(placeArrow(live.from, to, swatch, stroke));
    else if (active === "rect") setDraft(placeRect(live.from, to, swatch, stroke));
    else setDraft(placeBlur(live.from, to, stroke));
  };

  const onPointerUp = () => {
    const live = drag.current;
    const img = imgRef.current;
    const mark = draft;
    drag.current = null;
    setDraft(null);
    if (!live || !mark || !img) return;
    if (mark.kind === "arrow") {
      if (mark.from.x === mark.to.x && mark.from.y === mark.to.y) return;
      const id = nextId.current;
      nextId.current += 1;
      setHistory((current) => pushMark(current, asPlaced(mark, id)));
      return;
    }
    if (mark.kind === "rect") {
      if (mark.width < 1 || mark.height < 1) return;
      const id = nextId.current;
      nextId.current += 1;
      setHistory((current) => pushMark(current, asPlaced(mark, id)));
      return;
    }
    if (mark.kind !== "blur") return;
    if (mark.width < 1 || mark.height < 1) return;
    let patch: string | undefined;
    try {
      patch = blurPatch(img, mark) ?? undefined;
    } catch {
      // Pixels illisibles (canvas contaminé) : pas de flou posé, et l'éditeur le dit.
      setCopied(false);
      setFailure(GENERIC_FAILURE);
      return;
    }
    const id = nextId.current;
    nextId.current += 1;
    setHistory((current) => pushMark(current, asPlaced(mark, id, patch)));
  };

  const shown: Mark[] = draft ? [...marks, draft] : marks;
  const view = nat.w > 0 && nat.h > 0 ? viewSize(nat.w, nat.h, zoom) : null;

  return (
    <div className="ns-editor">
      <div className="ns-editor-chrome">
        {failure ? (
          <span className="copied fail" role="alert">
            {copyFailureText(failure, t)}
          </span>
        ) : copied ? (
          <span className="copied">
            {t.common.copied} <span className="copied-check">✓</span>
          </span>
        ) : (
          <span className="copied" />
        )}
        <button type="button" className="btn b-sec" onClick={() => void saveAnnotated()}>
          {t.editor.saveAs}
        </button>
        <button type="button" className="btn b-pri" onClick={() => void finishEditor()}>
          {t.common.done}
        </button>
      </div>
      <div className="ns-editor-body" ref={bodyRef}>
      <div className="tbar float-tbar" onPointerDown={stop}>
        {TOOLS.map((tool) => (
          <button
            key={tool.id}
            type="button"
            className={active === tool.id ? "tbtn on" : "tbtn"}
            title={t.tools[tool.id]}
            aria-pressed={active === tool.id}
            onClick={() => setActive(selectTool(active, tool.id))}
          >
            <ToolIcon id={tool.id} />
          </button>
        ))}
        <span className="tsep" />
        <span className="tbar-dots">
          {SWATCHES.map((hex) => (
            <button
              key={hex}
              type="button"
              className={swatch === hex ? "dot on" : "dot"}
              style={{
                background: hex,
                borderColor: hex === "#08090b" ? "var(--ns-border-strong)" : undefined,
              }}
              aria-label={hex}
              aria-pressed={swatch === hex}
              onClick={() => setSwatch(hex)}
            />
          ))}
        </span>
        <span className="tsep" />
        <span className="tbar-strokes">
          {STROKES.map((width) => (
            <button
              key={width}
              type="button"
              className={stroke === width ? "tbar-stroke on" : "tbar-stroke"}
              style={{ height: `${width}px` }}
              aria-label={`${width} px`}
              aria-pressed={stroke === width}
              onClick={() => setStroke(width)}
            />
          ))}
        </span>
      </div>
      <div
        className="ns-editor-stage"
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerCancel={onPointerUp}
      >
        {src ? (
          <img
            ref={imgRef}
            className="ns-editor-shot"
            // L'image vient du protocole asset, une autre origine que la page : chargée en CORS,
            // elle reste lisible par le canvas de Copier / Enregistrer / Terminé / Glisser et du
            // flou. Sans cet attribut le canvas est contaminé et toBlob / getImageData lèvent.
            crossOrigin="anonymous"
            src={src}
            alt=""
            draggable={false}
            style={view ? { width: view.width, height: view.height } : undefined}
            onLoad={(event) => {
              const { naturalWidth, naturalHeight } = event.currentTarget;
              setNat({ w: naturalWidth, h: naturalHeight });
              applyOpeningZoom(naturalWidth, naturalHeight);
            }}
          />
        ) : null}
        {nat.w > 0 && nat.h > 0
          ? marks.map((mark) =>
              mark.kind === "blur" && mark.patch ? (
                <img
                  key={mark.id}
                  className="ns-editor-blur"
                  src={mark.patch}
                  alt=""
                  draggable={false}
                  style={{
                    left: `${(mark.x / nat.w) * 100}%`,
                    top: `${(mark.y / nat.h) * 100}%`,
                    width: `${(mark.width / nat.w) * 100}%`,
                    height: `${(mark.height / nat.h) * 100}%`,
                  }}
                />
              ) : null,
            )
          : null}
        {nat.w > 0 && nat.h > 0 ? (
          <svg className="ns-editor-marks" viewBox={`0 0 ${nat.w} ${nat.h}`}>
            {shown.map((mark, index) => {
              const key = "id" in mark && typeof mark.id === "number" ? mark.id : `d${index}`;
              if (mark.kind === "arrow") {
                const [a, b, c] = mark.head;
                return (
                  <g key={key}>
                    <line
                      x1={mark.from.x}
                      y1={mark.from.y}
                      x2={mark.to.x}
                      y2={mark.to.y}
                      stroke={mark.color}
                      strokeWidth={mark.stroke}
                      strokeLinecap="round"
                      fill="none"
                    />
                    <polygon
                      points={`${a.x},${a.y} ${b.x},${b.y} ${c.x},${c.y}`}
                      fill={mark.color}
                    />
                  </g>
                );
              }
              if (mark.kind === "rect") {
                return (
                  <g key={key}>
                    <rect
                      x={mark.x}
                      y={mark.y}
                      width={mark.width}
                      height={mark.height}
                      fill="none"
                      rx={mark.rx}
                      stroke={mark.color}
                      strokeWidth={mark.stroke}
                    />
                    {mark.handles.map((handle, h) => (
                      <rect
                        key={h}
                        className="ns-editor-hnd"
                        x={handle.x - 4}
                        y={handle.y - 4}
                        width={8}
                        height={8}
                      />
                    ))}
                  </g>
                );
              }
              if (mark.kind === "blur" && !("patch" in mark && mark.patch)) {
                return (
                  <rect
                    key={key}
                    x={mark.x}
                    y={mark.y}
                    width={mark.width}
                    height={mark.height}
                    fill="none"
                    stroke="var(--ns-marquee)"
                    strokeWidth={1}
                    strokeDasharray="4 3"
                  />
                );
              }
              return null;
            })}
          </svg>
        ) : null}
        {nat.w > 0 && nat.h > 0
          ? marks.map((mark) => {
              if (mark.kind !== "text") return null;
              const isEditing = editing === mark.id;
              const frame = textFrame(isEditing);
              const boxStyle = {
                left: `${(mark.x / nat.w) * 100}%`,
                top: `${(mark.y / nat.h) * 100}%`,
                color: mark.color,
                borderStyle: frame,
                borderWidth: frame === "dashed" ? 1 : 0,
                borderColor: mark.color,
              };
              if (isEditing) {
                return (
                  <input
                    key={mark.id}
                    className="ns-editor-text"
                    style={boxStyle}
                    value={draftText}
                    autoFocus
                    onChange={(event) => setDraftText(event.target.value)}
                    onBlur={commitText}
                    onKeyDown={(event) => {
                      if (event.key === "Escape") return;
                      event.stopPropagation();
                      if (event.key === "Enter") {
                        event.preventDefault();
                        commitText();
                      }
                    }}
                    onPointerDown={(event) => event.stopPropagation()}
                  />
                );
              }
              if (!mark.text) return null;
              return (
                <div key={mark.id} className="ns-editor-text" style={boxStyle}>
                  {mark.text}
                </div>
              );
            })
          : null}
      </div>
      </div>
      <div className="ns-editor-foot">
        <span className="seg">
          <button type="button" onClick={() => setZoom((z) => zoomOut(z))}>
            −
          </button>
          <span className="ns-editor-zoom">{zoomLabel(zoom, t)}</span>
          <button type="button" onClick={() => setZoom((z) => zoomIn(z))}>
            +
          </button>
        </span>
        <button type="button" className="btn b-gho" onClick={onFit}>
          {t.editor.fit}
        </button>
        <span className="ns-editor-scale">{scaleLabel(scale)}</span>
        <button
          type="button"
          className={dragging ? "dragme on centered" : "dragme centered"}
          title={t.editor.dragHint}
          onMouseDown={(event) => void onDragAnnotated(event)}
        >
          {t.editor.drag}
        </button>
        <span className="ns-editor-foot-actions">
          <button type="button" className="btn b-gho" onClick={() => void copyAnnotated()}>
            {t.common.copy}
          </button>
          <button type="button" className="btn b-sec" onClick={() => void saveSilent()}>
            {t.common.save}
          </button>
        </span>
      </div>
    </div>
  );
}
