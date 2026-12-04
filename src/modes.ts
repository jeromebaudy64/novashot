/**
 * Overlay capture modes and the model of the indication bar (lot 2.2).
 *
 * Tout ce que la barre affiche est calculé ici, par des fonctions pures : le rendu React
 * n'invente ni libellé, ni segment, ni raccourci. Le nombre de segments est donc une
 * propriété de ce module, assertée par valeur dans `scripts/check-modes.mjs`.
 *
 * Les libellés viennent du catalogue (`src/i18n.ts`), passé par la vue dans la langue courante.
 */
import type { Strings } from "./i18n";

/** One capture mode. The bar carries one segment per variant — no more, no less. */
export type Mode = "zone" | "window" | "fullscreen";

/** The closed enumeration behind the bar, in display order. Spec 2.2: three, never four. */
export const MODES: readonly Mode[] = ["zone", "window", "fullscreen"];

/** One segment of the indication bar. */
export type Segment = { mode: Mode, label: string, active: boolean };

/** One keyboard hint of the indication bar. */
export type Shortcut = { key: string, label: string };

/**
 * Keyboard hints shown on the bar. **Contextual in number and in wording** (amendement du
 * 2026-08-24) — the three *segments* are constant, the hints are not.
 *
 * Maquette Widget : §02 zone `Espace` « fenêtre », §03 fenêtre `Espace` « revenir à la zone »,
 * §04 aperçu plein écran **sans `Espace`** et `⏎` « prendre cet écran ».
 *
 * Chaque libellé est **dérivé de ce qui opère le geste**, jamais recopié dans une table
 * parallèle — c'est ce qui empêche « ce qui est affiché » de mentir sur « ce qui est fait » :
 *   — `Espace` dit où `toggleWindowMode` mène ;
 *   — `⏎` dit « prendre cet écran » exactement dans le mode où un écran est déjà démasqué sous
 *     le pointeur, ce que décide `isUnveiled` — ailleurs il annonce le plein écran.
 *
 * **Écart déclaré** : `Espace` n'est pas *annoncé* dans l'aperçu plein écran, mais la touche y
 * reste active (`keyAction(" ")` répond dans les trois modes). C'est un choix de la maquette —
 * dans l'aperçu, le geste utile est `⏎` —, pas une désactivation.
 */
export function shortcuts(mode: Mode, t: Strings): Shortcut[] {
  const hints: Shortcut[] = [];
  if (mode !== "fullscreen") {
    hints.push({
      key: t.hints.space,
      label: toggleWindowMode(mode) === "zone" ? t.hints.backToZone : t.hints.toWindow,
    });
  }
  hints.push({
    key: "⏎",
    label: isUnveiled(mode, true) ? t.hints.takeScreen : t.hints.fullscreen,
  });
  hints.push({ key: t.hints.escape, label: t.hints.cancel });
  return hints;
}

/** The whole bar model for `mode`: the three segments, exactly one of them active. */
export function hintSegments(mode: Mode, t: Strings): Segment[] {
  return MODES.map((entry) => ({
    mode: entry,
    label: t.modes[entry],
    active: entry === mode,
  }));
}

/**
 * Mode selected by a click on the `clicked` segment: the segment clicked, always.
 *
 * Lot 2.3 câble le segment « Fenêtre » — il ne rend plus `current`. Le paramètre reste, et
 * c'est délibéré : le balayage 3 × 3 de la garde énonce alors que la sélection **ne dépend
 * pas** du mode courant, ce qu'une fonction à un seul argument ne dirait plus.
 */
export function selectMode(_current: Mode, clicked: Mode): Mode {
  return clicked;
}

/** What a key press does on an overlay. `null` when the key is none of ours. */
export type KeyAction = "cancel" | "fullscreen" | "window" | null;

/**
 * Action of `key`. Takes no mode: Escape cancels, Enter takes the cursor's screen and Espace
 * toggles the window mode in all three modes, so there is no mode to hide them from. What
 * `Espace` toggles **to** is decided by `toggleWindowMode`, which does take the current mode.
 */
export function keyAction(key: string): KeyAction {
  if (key === "Escape") return "cancel";
  if (key === "Enter") return "fullscreen";
  if (key === " ") return "window";
  return null;
}

/**
 * Mode `Espace` switches to. Zone ↔ fenêtre est la bascule que la spec § 2.3 décrit ; depuis
 * l'aperçu plein écran, `Espace` mène au mode fenêtre — le domaine des modes est fermé à trois,
 * et les trois entrées sont balayées par valeur.
 */
export function toggleWindowMode(current: Mode): Mode {
  return current === "window" ? "zone" : "window";
}

/**
 * True when this overlay must drop its veil: only the fullscreen preview unveils, and only
 * on the screen carrying the pointer. Every other overlay keeps `--ns-veil`.
 */
export function isUnveiled(mode: Mode, pointerInside: boolean): boolean {
  return mode === "fullscreen" && pointerInside;
}

/**
 * Whether the mode Rust broadcasts back must reset this overlay: only a mode it is not in.
 *
 * Rust rediffuse le mode à tous les overlays, celui du geste compris. L'overlay du geste s'est
 * déjà remis à zéro localement ; l'écho de son propre mode effacerait la fenêtre allumée ou le
 * tracé commencé depuis. Domaine fermé 3 × 3, balayé par `scripts/check-modes.mjs`.
 */
export function takesModeEcho(current: Mode, received: Mode): boolean {
  return received !== current;
}

/** The pointer events that tell an overlay where the pointer is. */
export type PointerKind = "enter" | "move" | "down" | "leave";

/** Closed list of the pointer events an overlay tracks. */
export const POINTER_KINDS: readonly PointerKind[] = ["enter", "move", "down", "leave"];

/**
 * Whether the pointer is on this overlay after an event of kind `kind`: every event but `leave`
 * says it is.
 *
 * `enter` seul ne suffit pas : un overlay caché pointeur dedans ne reçoit pas de `leave`, et
 * le navigateur, qui le croit encore survolé, n'émet pas d'`enter` à la session suivante.
 */
export function pointerInsideAfter(kind: PointerKind): boolean {
  return kind !== "leave";
}

/** What an overlay resets to when a new freeze arrives. */
export type SessionStart = { mode: Mode, pointerInside: boolean, hover: number | null };

/**
 * State an overlay must reset to at each Alt+S: zone mode, **no claim on the pointer**, and
 * **no window still lit** from the previous session.
 *
 * Les overlays sont cachés, jamais détruits (PR #12) : leur état React survit à la session.
 * Sans cette remise à zéro, un écran survolé puis abandonné par Échap restait « sous le
 * pointeur », et l'aperçu plein écran suivant démasquait deux écrans à la fois. Défaut
 * trouvé au banc CDP du 2026-08-24, qu'aucun test unitaire ne voyait.
 *
 * Lot 2.3 : le survol de fenêtre est de la même classe — un index qui survivrait à la session
 * désignerait une fenêtre de l'ancien gel. Il entre donc dans **cette** valeur, plutôt que
 * dans un troisième appel que rien n'assertirait.
 */
export function freshSession(): SessionStart {
  return { mode: "zone", pointerInside: false, hover: null };
}

/** True when a drag may open a zone trace. Fullscreen and window modes draw no marquee. */
export function canTrace(mode: Mode): boolean {
  return mode === "zone";
}

/** Scale suffix of the HUD: `@1x`, `@1.25x`, `@2x`. Trailing zeros are dropped. */
export function scaleLabel(scale: number): string {
  return `@${Math.round(scale * 100) / 100}x`;
}

/**
 * Name of a screen by its session **rank**: rank 1 is the primary, the others are numbered.
 *
 * Amendement du 2026-08-24 : c'est le rang que la maquette affiche, et lui seul. Le modèle du
 * matériel et tout libellé venant de l'OS ou de l'utilisateur restent interdits — cette
 * fonction ne prend qu'un nombre et le catalogue de la langue courante — aucun texte venu de
 * l'OS ou de l'utilisateur ne peut y entrer.
 */
export function screenRankLabel(rank: number, t: Strings): string {
  return rank === 1 ? t.hud.mainScreen : t.hud.screen(rank);
}

/**
 * HUD of the fullscreen preview: physical size, screen scale and screen rank.
 *
 * Four numbers and the catalogue in, one label out. There is no parameter through which a
 * monitor name could enter, and the payload the backend sends this overlay carries no name
 * either.
 */
export function fullscreenHud(
  width: number,
  height: number,
  scale: number,
  rank: number,
  t: Strings,
): string {
  return `${width} × ${height} ${scaleLabel(scale)} · ${screenRankLabel(rank, t)}`;
}
