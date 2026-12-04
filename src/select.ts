/** Axis-aligned rectangle. Units match the inputs (CSS or physical px). */
export type Rect = {
  x: number;
  y: number;
  width: number;
  height: number;
};

/** Origin at the top-left corner; width and height are non-negative. */
export function normalizeRect(
  x0: number,
  y0: number,
  x1: number,
  y1: number,
): Rect {
  const x = Math.min(x0, x1);
  const y = Math.min(y0, y1);
  return {
    x,
    y,
    width: Math.abs(x1 - x0),
    height: Math.abs(y1 - y0),
  };
}

/** True iff both sides are at least 2 px (crop-ready for lot 1.3). */
export function isCommitSize(width: number, height: number): boolean {
  return width >= 2 && height >= 2;
}

/** Physical bounds of one monitor, origin at the virtual-desktop top-left. */
export type Bounds = {
  x: number;
  y: number;
  width: number;
  height: number;
};

/** A point in physical pixels. */
export type Point = {
  x: number;
  y: number;
};

/**
 * Virtual coordinates of a point given in the local physical px of `bounds`.
 * Le référentiel de tracé est le bureau virtuel : chaque overlay ajoute sa propre origine.
 */
export function toVirtual(x: number, y: number, bounds: Bounds): Point {
  return { x: x + bounds.x, y: y + bounds.y };
}

/**
 * HUD of the zone trace: `1240 × 680` (Widget maquette §02).
 *
 * Deux NOMBRES en entrée, un libellé en sortie — il n'existe aucun paramètre par lequel un nom
 * d'écran pourrait entrer. Les deux nombres sont les **cotes de l'ensemble**, calculées par
 * Rust (`stitch_size`) et diffusées avec le tracé : à cheval, ce ne sont donc pas celles de
 * l'intersection locale, qui est la limite du lot 2.1 que le lot 2.4 lève.
 */
export function zoneHud(width: number, height: number): string {
  return `${width} × ${height}`;
}

/**
 * Part of the virtual `rect` that falls on `bounds`, in that monitor's local physical px.
 * `null` when the intersection is empty: un overlay ne dessine que sa part du tracé.
 */
export function intersectLocal(rect: Rect, bounds: Bounds): Rect | null {
  const left = Math.max(rect.x, bounds.x);
  const top = Math.max(rect.y, bounds.y);
  const right = Math.min(rect.x + rect.width, bounds.x + bounds.width);
  const bottom = Math.min(rect.y + rect.height, bounds.y + bounds.height);
  if (right <= left || bottom <= top) return null;
  return {
    x: left - bounds.x,
    y: top - bounds.y,
    width: right - left,
    height: bottom - top,
  };
}
