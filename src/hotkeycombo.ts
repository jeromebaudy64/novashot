// Modèle pur de l'enregistreur de raccourci (Réglages › Modifier…). Sans import de valeur (le
// seul import est un type, effacé à la transpilation) : le gate check-settings.mjs le transpile
// et l'exécute tel quel, avec le catalogue de chaque langue.
import type { Strings } from "./i18n";

/** What a keydown tells about the combination being captured. */
export type KeyEventLike = {
  readonly key: string;
  readonly code: string;
  readonly ctrlKey: boolean;
  readonly altKey: boolean;
  readonly shiftKey: boolean;
  readonly metaKey: boolean;
};

/** Refusal codes, shared with Rust (`hotkey::ComboRefusal::code`). */
export type RefusalCode = "empty" | "contains_space" | "ctrl_alt" | "no_modifier" | "taken";

/** Keys that only modify: the combination is not complete while they alone are held. */
const MODIFIER_KEYS = new Set(["Control", "Alt", "Shift", "Meta", "AltGraph", "OS"]);

/** Non-modifier key token of a keydown, in the accelerator grammar of `global-hotkey`. */
function keyToken(event: KeyEventLike): string {
  // Une lettre garde la lettre de la disposition : sous Windows, le code virtuel d'une
  // lettre suit la disposition (la touche A d'un AZERTY est VK_A).
  if (/^[a-z]$/i.test(event.key)) return event.key.toUpperCase();
  // Un chiffre se lit par sa position : la touche « & » d'un AZERTY est Digit1, donc « 1 ».
  const digit = /^Digit(\d)$/.exec(event.code);
  if (digit !== null) return digit[1];
  if (event.code === "Space") return "Space";
  if (/^F\d{1,2}$/.test(event.key)) return event.key;
  return event.code !== "" ? event.code : event.key;
}

/** Accelerator formed by a keydown (modifiers first), or `null` while only modifiers are held. */
export function comboFromEvent(event: KeyEventLike): string | null {
  if (MODIFIER_KEYS.has(event.key)) return null;
  const parts: string[] = [];
  if (event.ctrlKey) parts.push("Control");
  if (event.altKey) parts.push("Alt");
  if (event.shiftKey) parts.push("Shift");
  // `global-hotkey` 0.8 refuse « Meta » à l'analyse : la touche Windows se nomme Super.
  if (event.metaKey) parts.push("Super");
  parts.push(keyToken(event));
  return parts.join("+");
}

const ALIASES: Readonly<Record<string, string>> = {
  control: "ctrl",
  ctrl: "ctrl",
  cmdorctrl: "ctrl",
  commandorcontrol: "ctrl",
  alt: "alt",
  option: "alt",
  altgr: "alt",
  shift: "shift",
  maj: "shift",
  super: "super",
  meta: "super",
  win: "super",
  cmd: "super",
  command: "super",
};

const MODIFIERS = new Set(["ctrl", "alt", "shift", "super"]);

/** Tokens of `combo`, lower-cased, modifier aliases folded (`maj` → `shift`). */
function tokensOf(combo: string): string[] {
  return combo
    .trim()
    .split("+")
    .map((token) => {
      const lower = token.trim().toLowerCase();
      return ALIASES[lower] ?? lower;
    });
}

/**
 * Why the page refuses `combo` before Rust sees it, or `null`. Same rules, same order as
 * `hotkey::judge_combo`: empty, Space, Ctrl + Alt (AltGr on AZERTY), none of Ctrl / Alt / Win.
 */
export function comboRefusal(combo: string): RefusalCode | null {
  const tokens = tokensOf(combo);
  const keys = tokens.filter((token) => !MODIFIERS.has(token));
  if (tokens.some((token) => token === "") || keys.length === 0) return "empty";
  if (tokens.includes("space")) return "contains_space";
  if (tokens.includes("ctrl") && tokens.includes("alt")) return "ctrl_alt";
  if (!tokens.some((token) => token === "ctrl" || token === "alt" || token === "super")) {
    return "no_modifier";
  }
  return null;
}

/** Modifier names as the interface writes them, from the catalogue (Réglages lists « Ctrl+Maj+Z » / « Ctrl+Shift+Z »). */
function modifierLabels(t: Strings): Readonly<Record<string, string>> {
  return {
    ctrl: t.hotkey.ctrl,
    alt: t.hotkey.alt,
    shift: t.hotkey.shift,
    super: t.hotkey.win,
  };
}

/** `combo` as shown to the user: `Alt+Shift+F9` → `Alt+Maj+F9` in French; the key itself unchanged. */
export function comboLabel(combo: string, t: Strings): string {
  const labels = modifierLabels(t);
  return combo
    .split("+")
    .map((token) => {
      const bare = token.trim();
      const lower = bare.toLowerCase();
      const label = labels[ALIASES[lower] ?? lower];
      if (label !== undefined) return label;
      return bare.length === 1 ? bare.toUpperCase() : bare;
    })
    .join("+");
}

/**
 * The editor keys as Réglages lists them, in the catalogue's language: bare digits, the Ctrl
 * chords named with [`comboLabel`], then the Escape key (`Échap` / `Esc`). Display only.
 */
export function editorShortcuts(t: Strings): string[] {
  return [
    "1",
    "2",
    "3",
    "4",
    comboLabel("Ctrl+Z", t),
    comboLabel("Ctrl+Shift+Z", t),
    comboLabel("Ctrl+S", t),
    comboLabel("Ctrl+C", t),
    t.hints.escape,
  ];
}

/**
 * The sentence of a refused combination, in the catalogue's language; `keptCombo` is the
 * shortcut that stays active. Both combinations are named with [`comboLabel`] — Maj, never
 * Shift, in French.
 */
export function refusalMessage(
  code: string,
  attemptedCombo: string,
  keptCombo: string,
  t: Strings,
): string {
  const attempted = comboLabel(attemptedCombo, t);
  const kept = comboLabel(keptCombo, t);
  const stays = kept ? t.hotkey.stays(kept) : "";
  switch (code) {
    case "empty":
      return `${t.hotkey.empty}${stays}`;
    case "contains_space":
      return `${t.hotkey.containsSpace}${stays}`;
    case "ctrl_alt":
      return `${t.hotkey.ctrlAlt}${stays}`;
    case "no_modifier":
      // Maj n'est nommée que si elle a été frappée : « S » seul n'a aucun modificateur.
      return tokensOf(attemptedCombo).includes("shift")
        ? `${t.hotkey.shiftAlone}${stays}`
        : `${t.hotkey.keyAlone}${stays}`;
    case "taken":
      return `${t.hotkey.taken(attempted)}${stays}`;
    default:
      return `${t.hotkey.refused(attempted)}${stays}`;
  }
}

const REFUSAL_CODES: ReadonlySet<string> = new Set([
  "empty",
  "contains_space",
  "ctrl_alt",
  "no_modifier",
  "taken",
]);

/**
 * What Terminé shows when `save_prefs` fails: the refusal sentence for a refusal code, the
 * error itself otherwise (a write error is not a refused combination).
 */
export function saveFailureMessage(
  error: string,
  attempted: string,
  kept: string,
  t: Strings,
): string {
  if (REFUSAL_CODES.has(error)) return refusalMessage(error, attempted, kept, t);
  return t.hotkey.saveFailed(error);
}

/** What `set_hotkey` answered, as a sentence for Réglages — `null` when the combo is in force. */
export function replyMessage(
  reply: { readonly combo: string; readonly refusal?: string | null },
  attempted: string,
  t: Strings,
): string | null {
  return reply.refusal ? refusalMessage(reply.refusal, attempted, reply.combo, t) : null;
}
