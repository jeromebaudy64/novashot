/**
 * Closed enumerations of the editor bar, and the pure pose of the four tools.
 *
 * The bar renders this module: four tools, six swatches, three strokes, no more.
 * Counts are properties of these arrays, asserted by value in `scripts/check-editor.mjs`.
 */

/** One of the four tools, in bar order. */
export type ToolId = "arrow" | "rect" | "text" | "blur";

/** One tool entry as the bar maps it. Its label is the catalogue's `tools[id]`. */
export type Tool = { id: ToolId; key: string };

/** Image-space point, origin at the capture's top-left. */
export type Point = { x: number; y: number };

/** Straight arrow: two points, a filled head solidary with the end, 0 courbure. */
export type ArrowMark = {
  kind: "arrow";
  from: Point;
  to: Point;
  color: string;
  stroke: number;
  curve: false;
  head: [Point, Point, Point];
};

/** Stroke-only rectangle, sharp corners, four corner handles. */
export type RectMark = {
  kind: "rect";
  x: number;
  y: number;
  width: number;
  height: number;
  color: string;
  stroke: number;
  fill: false;
  rx: 0;
  handles: Point[];
};

/** IBM Plex Sans 600. The dashed frame is a view concern (`textFrame`). */
export type TextMark = {
  kind: "text";
  x: number;
  y: number;
  text: string;
  color: string;
  fontFamily: "IBM Plex Sans";
  fontWeight: 600;
};

/** Mosaic region. `tile` is the current stroke (2, 4 or 6). */
export type BlurMark = {
  kind: "blur";
  x: number;
  y: number;
  width: number;
  height: number;
  tile: number;
};

export type Mark = ArrowMark | RectMark | TextMark | BlurMark;

/** The closed tool list, in bar order. Spec 3.2: four, never five. */
export const TOOLS: Tool[] = [
  { id: "arrow", key: "1" },
  { id: "rect", key: "2" },
  { id: "text", key: "3" },
  { id: "blur", key: "4" },
];

/** The closed palette, in bar order. Spec 3.2: six hexes, never a wheel. */
export const SWATCHES: string[] = [
  "#f23d3d",
  "#ff8a3d",
  "#ffb888",
  "#e9ebf0",
  "#8b93a1",
  "#08090b",
];

/** The three thicknesses in px. Spec 3.2: 2 · 4 · 6, never a slider. */
export const STROKES: number[] = [2, 4, 6];

/** Opening defaults: Flèche, `#f23d3d`, 4 px — first tool, first swatch, middle stroke. */
export function defaults() {
  return { tool: TOOLS[0].id, swatch: SWATCHES[0], stroke: STROKES[1] };
}

/** Tool selected by a naked digit key. `null` when the key is none of 1–4. */
export function toolByKey(key: string): ToolId | null {
  for (const tool of TOOLS) {
    if (tool.key === key) return tool.id;
  }
  return null;
}

/** The tool the bar selects: the one clicked, always. */
export function selectTool(_current: ToolId, clicked: ToolId): ToolId {
  return clicked;
}

function box(from: Point, to: Point) {
  const x = Math.min(from.x, to.x);
  const y = Math.min(from.y, to.y);
  return { x, y, width: Math.abs(to.x - from.x), height: Math.abs(to.y - from.y) };
}

/**
 * Straight arrow from `from` to `to`. The head is a triangle whose tip is `to`;
 * there is no curvature and no independently adjustable head.
 */
export function placeArrow(from: Point, to: Point, color: string, stroke: number): ArrowMark {
  const dx = to.x - from.x;
  const dy = to.y - from.y;
  const len = Math.hypot(dx, dy) || 1;
  const ux = dx / len;
  const uy = dy / len;
  const headLen = stroke * 4;
  const half = stroke * 2.5;
  const bx = to.x - ux * headLen;
  const by = to.y - uy * headLen;
  const px = -uy * half;
  const py = ux * half;
  return {
    kind: "arrow",
    from: { x: from.x, y: from.y },
    to: { x: to.x, y: to.y },
    color,
    stroke,
    curve: false,
    head: [
      { x: to.x, y: to.y },
      { x: bx + px, y: by + py },
      { x: bx - px, y: by - py },
    ],
  };
}

/** Axis-aligned rectangle: contour only, sharp corners, four corner handles. */
export function placeRect(from: Point, to: Point, color: string, stroke: number): RectMark {
  const r = box(from, to);
  return {
    kind: "rect",
    x: r.x,
    y: r.y,
    width: r.width,
    height: r.height,
    color,
    stroke,
    fill: false,
    rx: 0,
    handles: [
      { x: r.x, y: r.y },
      { x: r.x + r.width, y: r.y },
      { x: r.x + r.width, y: r.y + r.height },
      { x: r.x, y: r.y + r.height },
    ],
  };
}

/** Text mark. IBM Plex Sans 600, colour of the current swatch. */
export function placeText(x: number, y: number, text: string, color: string): TextMark {
  return {
    kind: "text",
    x,
    y,
    text,
    color,
    fontFamily: "IBM Plex Sans",
    fontWeight: 600,
  };
}

/** Dashed frame around a text mark: only while the field is being edited. */
export function textFrame(editing: boolean) {
  return editing ? "dashed" : "none";
}

/** Mosaic region. The tile size is the current stroke. */
export function placeBlur(from: Point, to: Point, stroke: number): BlurMark {
  const r = box(from, to);
  return {
    kind: "blur",
    x: r.x,
    y: r.y,
    width: r.width,
    height: r.height,
    tile: stroke,
  };
}

/**
 * Pixelate `region` of an RGBA8 buffer. Each `tile`×`tile` square is filled with
 * the integer mean of its own pixels. Tiles never blend across their edges —
 * this is not a gaussian. `tile` is the stroke (2, 4 or 6).
 *
 * Swept in `scripts/check-editor.mjs` at `tile ∈ {2, 4, 6}`.
 */
export function mosaic(
  rgba: ArrayLike<number>,
  width: number,
  height: number,
  x: number,
  y: number,
  w: number,
  h: number,
  tile: number,
): number[] {
  const out = Array.from(rgba);
  if (tile < 1 || w < 1 || h < 1) return out;
  const x1 = Math.max(0, Math.min(width, x));
  const y1 = Math.max(0, Math.min(height, y));
  const x2 = Math.max(x1, Math.min(width, x + w));
  const y2 = Math.max(y1, Math.min(height, y + h));
  for (let ty = y1; ty < y2; ty += tile) {
    for (let tx = x1; tx < x2; tx += tile) {
      const tw = Math.min(tile, x2 - tx);
      const th = Math.min(tile, y2 - ty);
      let sr = 0;
      let sg = 0;
      let sb = 0;
      let sa = 0;
      let n = 0;
      for (let row = ty; row < ty + th; row += 1) {
        for (let col = tx; col < tx + tw; col += 1) {
          const i = (row * width + col) * 4;
          sr += out[i];
          sg += out[i + 1];
          sb += out[i + 2];
          sa += out[i + 3];
          n += 1;
        }
      }
      if (n === 0) continue;
      const r = Math.floor(sr / n);
      const g = Math.floor(sg / n);
      const b = Math.floor(sb / n);
      const a = Math.floor(sa / n);
      for (let row = ty; row < ty + th; row += 1) {
        for (let col = tx; col < tx + tw; col += 1) {
          const i = (row * width + col) * 4;
          out[i] = r;
          out[i + 1] = g;
          out[i + 2] = b;
          out[i + 3] = a;
        }
      }
    }
  }
  return out;
}

/** Undo / redo stack of committed strokes. Held by value: undo never mutates `history`. */
export type History = {
  past: Mark[][];
  present: Mark[];
  future: Mark[][];
};

/** Empty stack: no stroke, nothing to undo or redo. */
export function emptyHistory(): History {
  return { past: [], present: [], future: [] };
}

/** Append a committed stroke and drop the redo stack. */
export function pushMark(history: History, mark: Mark): History {
  return {
    past: [...history.past, history.present],
    present: [...history.present, mark],
    future: [],
  };
}

/** Drop the last stroke. Identity when the stack is empty. */
export function undo(history: History): History {
  if (history.past.length === 0) return history;
  const previous = history.past[history.past.length - 1];
  return {
    past: history.past.slice(0, -1),
    present: previous,
    future: [history.present, ...history.future],
  };
}

/** Restore the last undone stroke. Identity when there is nothing to restore. */
export function redo(history: History): History {
  if (history.future.length === 0) return history;
  const next = history.future[0];
  return {
    past: [...history.past, history.present],
    present: next,
    future: history.future.slice(1),
  };
}
