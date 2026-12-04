/**
 * Window capture mode: hovering a window, and the HUD that names its size (lot 2.3).
 *
 * Ce module ne connaît que des **rectangles anonymes**. Le backend n'envoie ni titre, ni
 * identifiant, ni rang z — seulement quatre nombres par fenêtre, dans l'ordre de l'avant vers
 * l'arrière. La politique de z vit donc d'un seul côté, en Rust ; ici on prend la première qui
 * porte le point, et on ne rejoue aucune décision.
 */
import type { Strings } from "./i18n";

/** One window served by the backend, in virtual-desktop physical pixels. Four numbers. */
export type WindowRect = { x: number, y: number, width: number, height: number };

/** A point on the virtual desktop, physical px. Signed: a monitor may sit left of the primary. */
export type VirtualPoint = { x: number, y: number };

/**
 * True when `rect` carries `point`. Bornes semi-ouvertes, **déclarées** : le bord haut-gauche
 * appartient à la fenêtre, les bords droit et bas non — deux fenêtres qui se touchent ne
 * revendiquent jamais le même pixel. Un rectangle vide ne porte rien, pas même son origine.
 */
function carries(rect: WindowRect, point: VirtualPoint): boolean {
  if (rect.width <= 0 || rect.height <= 0) return false;
  return (
    point.x >= rect.x &&
    point.y >= rect.y &&
    point.x < rect.x + rect.width &&
    point.y < rect.y + rect.height
  );
}

/**
 * Index of the window under `point`, or `null` on bare desktop (the click is then a no-op).
 *
 * `rects` arrive **front to back**: the first one carrying the point is the one in front. That
 * ordering is the whole z policy, and it was decided in `novashot-core::hit_testable`.
 */
export function topmostAt(point: VirtualPoint, rects: readonly WindowRect[]): number | null {
  for (let index = 0; index < rects.length; index += 1) {
    if (carries(rects[index], point)) return index;
  }
  return null;
}

/**
 * HUD of the window mode: `968 × 604 FENÊTRE` / `968 × 604 WINDOW` (Widget maquette §03).
 *
 * Deux NOMBRES et le catalogue en entrée, un libellé en sortie. Il n'existe aucun paramètre par
 * lequel un titre de fenêtre pourrait entrer — c'est la part structurelle de « 0 titre dans le
 * HUD », et elle ne dépend d'aucune liste de noms interdits.
 */
export function windowHud(width: number, height: number, t: Strings): string {
  return `${width} × ${height} ${t.hud.window}`;
}
