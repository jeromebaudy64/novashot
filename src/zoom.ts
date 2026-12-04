/**
 * Editor view zoom. 100 % is 1:1 px of the capture. Export never reads this.
 *
 * Copier / Enregistrer / Glisser rasterize at naturalWidth × naturalHeight
 * regardless of the percent the user is looking at.
 */
import type { Strings } from "./i18n";

/** Smallest view zoom, in percent. − is identity here. */
export const ZOOM_MIN = 25;

/** Largest view zoom, in percent. Spec § 3.4: maximum 200 %. */
export const ZOOM_MAX = 200;

/** − / + step, in percent. */
export const ZOOM_STEP = 25;

/** Identity: 100 % = 1:1 px. */
export const ZOOM_DEFAULT = 100;

/** Clamp a view percent into [ZOOM_MIN, ZOOM_MAX]. */
export function clampZoom(percent: number): number {
  if (percent < ZOOM_MIN) return ZOOM_MIN;
  if (percent > ZOOM_MAX) return ZOOM_MAX;
  return Math.round(percent);
}

/** One step in. Identity at the 200 % cap. */
export function zoomIn(percent: number): number {
  return clampZoom(percent + ZOOM_STEP);
}

/** One step out. Identity at the 25 % floor. */
export function zoomOut(percent: number): number {
  return clampZoom(percent - ZOOM_STEP);
}

/** Foot label in the catalogue's typography: `100 %` (App §03) / `100%`. */
export function zoomLabel(percent: number, t: Strings): string {
  return t.editor.zoom(clampZoom(percent));
}

/**
 * CSS size of the capture at a view zoom. 100 % is 1:1 px (natural size).
 * The export never reads `percent`.
 */
export function viewSize(naturalWidth: number, naturalHeight: number, percent: number) {
  const z = clampZoom(percent) / 100;
  return { width: naturalWidth * z, height: naturalHeight * z };
}

/**
 * Export size in physical px. Ignores the view zoom.
 *
 * Swept percents (declared): 25, 100, 200 — the floor, the identity, and the
 * cap. A fourth percent that also returned the natural size would still pass;
 * the guards say what they exercise.
 */
export function exportSize(naturalWidth: number, naturalHeight: number, percent: number) {
  void percent;
  return { width: naturalWidth, height: naturalHeight };
}

/**
 * View percent so the capture fits in the editor area, capped at ZOOM_MAX.
 *
 * Swept bounds (declared — two window sizes):
 * - area 800×500, image 1600×900 → 50 % (width-bound)
 * - area 1000×800, image 400×300 → 200 % (capped; raw min(2.5, 2.66…) = 2.5)
 *
 * A third size that also fitted would still pass; the guards name these two.
 */
export function fitZoom(
  imageWidth: number,
  imageHeight: number,
  areaWidth: number,
  areaHeight: number,
): number {
  if (imageWidth < 1 || imageHeight < 1 || areaWidth < 1 || areaHeight < 1) {
    return ZOOM_DEFAULT;
  }
  const factor = Math.min(areaWidth / imageWidth, areaHeight / imageHeight);
  return clampZoom(Math.floor(factor * 100));
}

/**
 * View percent the editor opens at: 100 % when the capture fits the area, else the largest
 * zoom that fits (fitZoom, never above 100 % at the opening; floored at ZOOM_MIN).
 *
 * Swept bounds (declared — area 1100×700):
 * - image 400×300 → 100 % (fitZoom alone would give 200 %)
 * - image 1100×700 → 100 % (exact fit)
 * - image 1920×1080 → 57 % (width-bound)
 * - image 3840×2160 → 28 % (width-bound)
 */
export function openingZoom(
  imageWidth: number,
  imageHeight: number,
  areaWidth: number,
  areaHeight: number,
): number {
  return Math.min(ZOOM_DEFAULT, fitZoom(imageWidth, imageHeight, areaWidth, areaHeight));
}
