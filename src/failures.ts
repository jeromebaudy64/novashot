// Textes d'échec des gestes : une table, une seule, pour le widget, l'éditeur, la pile et
// les Réglages. Les clés sont les codes que rendent les commandes Rust (CopyFailure::code) ;
// les textes viennent du catalogue, dans la langue courante.
import type { Strings } from "./i18n";

/** Catalogue key of each copy failure, keyed by the code a command rejects with. */
export const COPY_FAILURES: Readonly<Record<string, "writeFailed" | "clipboardRefused">> = {
  write_failed: "writeFailed",
  clipboard_refused: "clipboardRefused",
};

/** Marker `exportPng` returns when it produced no image: the generic failure. */
export const GENERIC_FAILURE = "generic_failure";

/**
 * The code a view keeps for a rejected gesture — never its text, so an open window that
 * switches language re-reads it in the new one.
 */
export function failureCode(reason: unknown): string {
  return typeof reason === "string" && reason !== "" ? reason : GENERIC_FAILURE;
}

/** Text of a rejected gesture: a copy failure by its code, the generic failure otherwise. */
export function copyFailureText(reason: unknown, t: Strings): string {
  if (typeof reason === "string" && Object.prototype.hasOwnProperty.call(COPY_FAILURES, reason)) {
    return t.failures[COPY_FAILURES[reason]];
  }
  return t.failures.generic;
}

/**
 * The PNG `rasterize` produced, or [`GENERIC_FAILURE`] when it produced none: a throw (a canvas
 * that cannot be read, say) or an empty image. Never throws — an export is never mute.
 */
export async function exportPng(rasterize: () => Promise<Uint8Array>): Promise<Uint8Array | string> {
  try {
    const png = await rasterize();
    if (png.byteLength > 0) return png;
  } catch {
    // Canvas illisible (image chargée sans CORS), mémoire : le geste dit son échec plus bas.
  }
  return GENERIC_FAILURE;
}

/** What Réglages says of the files a purge could not delete; `null` when it deleted them all. */
export function purgeFailureText(failed: number, t: Strings): string | null {
  if (failed <= 0) return null;
  return t.failures.purgeFailed(failed);
}
