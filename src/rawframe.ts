/** Octets placés avant le RGBA dans une réponse d'image gelée : largeur, hauteur (u32 LE). */
export const FRAME_HEADER = 8;

/** Image gelée d'un écran, lue dans les octets reçus. */
export type RawFrame = {
  width: number;
  height: number;
  pixels: Uint8ClampedArray<ArrayBuffer>;
};

/**
 * Lit les octets d'une image gelée : l'en-tête, puis exactement `largeur × hauteur × 4` octets
 * RGBA. Les pixels sont une VUE sur le tampon reçu — aucune copie d'un écran entier.
 * `null` si les octets sont mal formés : l'overlay ne peint alors rien.
 */
export function parseFrame(buffer: ArrayBuffer): RawFrame | null {
  if (buffer.byteLength < FRAME_HEADER) return null;
  const view = new DataView(buffer);
  const width = view.getUint32(0, true);
  const height = view.getUint32(4, true);
  const length = width * height * 4;
  if (width < 1 || height < 1 || buffer.byteLength !== FRAME_HEADER + length) return null;
  return { width, height, pixels: new Uint8ClampedArray(buffer, FRAME_HEADER, length) };
}

/** Ce que WebView2 remet à la page avec un tampon partagé. */
export type SharedBufferEvent = Event & {
  getBuffer(): ArrayBuffer;
  additionalData: unknown;
};

/** L'hôte WebView2 vu de la page : réception et restitution des tampons partagés. */
export type WebviewHost = {
  addEventListener(type: "sharedbufferreceived", listener: (event: SharedBufferEvent) => void): void;
  removeEventListener(
    type: "sharedbufferreceived",
    listener: (event: SharedBufferEvent) => void,
  ): void;
  releaseBuffer(buffer: ArrayBuffer): void;
};

/** L'hôte WebView2 de la page, `null` hors WebView2. */
export function webviewHost(): WebviewHost | null {
  if (typeof window === "undefined") return null;
  return (window as unknown as { chrome?: { webview?: WebviewHost } }).chrome?.webview ?? null;
}

/** Numéro de demande porté par un tampon partagé, `null` s'il n'en porte pas. */
export function frameSeq(data: unknown): number | null {
  if (typeof data !== "object" || data === null) return null;
  const seq = (data as { seq?: unknown }).seq;
  return typeof seq === "number" && Number.isInteger(seq) && seq >= 0 ? seq : null;
}
