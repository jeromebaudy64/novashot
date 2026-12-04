import type { Strings } from "./i18n";
import { hintSegments, shortcuts, type Mode } from "./modes";
import "./hintbar.css";

type HintBarProps = {
  mode: Mode;
  onSelect: (mode: Mode) => void;
  /** Catalogue of the overlay's current language. */
  t: Strings;
};

/**
 * Indication bar of the overlay: chrome floating at the bottom of every screen, never part
 * of what gets captured. Its content comes entirely from `src/modes.ts` and the catalogue —
 * the number of segments, their labels and the shortcut hints are asserted there, by value.
 *
 * Les raccourcis dépendent du mode : `Espace` dit « fenêtre » en mode zone et « revenir à la
 * zone » en mode fenêtre (maquette Widget §02 / §03).
 */
export default function HintBar({ mode, onSelect, t }: HintBarProps) {
  const segments = hintSegments(mode, t);
  return (
    <div className="ns-hint">
      <div className="ns-hint-modes">
        {segments.map((segment) => (
          <button
            key={segment.mode}
            type="button"
            className={segment.active ? "ns-hint-seg ns-hint-seg-on" : "ns-hint-seg"}
            onPointerDown={(event) => event.stopPropagation()}
            onClick={() => onSelect(segment.mode)}
          >
            {segment.label}
          </button>
        ))}
      </div>
      <span className="ns-hint-sep" />
      {shortcuts(mode, t).map((shortcut) => (
        <span className="ns-hint-key" key={shortcut.key}>
          <span className="ns-hint-kbd">{shortcut.key}</span>
          {shortcut.label}
        </span>
      ))}
    </div>
  );
}
