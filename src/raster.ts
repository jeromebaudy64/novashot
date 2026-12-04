import { mosaic, type BlurMark, type Mark, type Point } from "./tools";

/** A committed mark with a stable id and, for blur, a mosaic patch. */
export type Placed = Mark & { id: number; patch?: string };

/** Map a pointer from the viewport onto the capture's pixel grid. */
export function imagePoint(img: HTMLImageElement, clientX: number, clientY: number): Point {
  const box = img.getBoundingClientRect();
  if (box.width < 1 || box.height < 1) return { x: 0, y: 0 };
  return {
    x: ((clientX - box.left) / box.width) * img.naturalWidth,
    y: ((clientY - box.top) / box.height) * img.naturalHeight,
  };
}

/** Mosaic the pixels under a blur mark. The tile is the stroke. */
export function blurPatch(img: HTMLImageElement, mark: BlurMark): string | null {
  const x = Math.max(0, Math.round(mark.x));
  const y = Math.max(0, Math.round(mark.y));
  const w = Math.max(1, Math.min(img.naturalWidth - x, Math.round(mark.width)));
  const h = Math.max(1, Math.min(img.naturalHeight - y, Math.round(mark.height)));
  if (w < 1 || h < 1) return null;
  const canvas = document.createElement("canvas");
  canvas.width = w;
  canvas.height = h;
  const ctx = canvas.getContext("2d");
  if (!ctx) return null;
  ctx.drawImage(img, x, y, w, h, 0, 0, w, h);
  const data = ctx.getImageData(0, 0, w, h);
  const tiled = mosaic(data.data, w, h, 0, 0, w, h, mark.tile);
  data.data.set(tiled);
  ctx.putImageData(data, 0, 0);
  return canvas.toDataURL("image/png");
}

/** Paint committed marks onto a canvas already holding the capture. */
export function paintMarks(ctx: CanvasRenderingContext2D, marks: Placed[]) {
  for (const mark of marks) {
    if (mark.kind === "blur") {
      const x = Math.max(0, Math.round(mark.x));
      const y = Math.max(0, Math.round(mark.y));
      const w = Math.max(1, Math.min(ctx.canvas.width - x, Math.round(mark.width)));
      const h = Math.max(1, Math.min(ctx.canvas.height - y, Math.round(mark.height)));
      if (w < 1 || h < 1) continue;
      const data = ctx.getImageData(x, y, w, h);
      const tiled = mosaic(data.data, w, h, 0, 0, w, h, mark.tile);
      data.data.set(tiled);
      ctx.putImageData(data, x, y);
      continue;
    }
    if (mark.kind === "arrow") {
      ctx.strokeStyle = mark.color;
      ctx.fillStyle = mark.color;
      ctx.lineWidth = mark.stroke;
      ctx.lineCap = "round";
      ctx.beginPath();
      ctx.moveTo(mark.from.x, mark.from.y);
      ctx.lineTo(mark.to.x, mark.to.y);
      ctx.stroke();
      const [a, b, c] = mark.head;
      ctx.beginPath();
      ctx.moveTo(a.x, a.y);
      ctx.lineTo(b.x, b.y);
      ctx.lineTo(c.x, c.y);
      ctx.closePath();
      ctx.fill();
      continue;
    }
    if (mark.kind === "rect") {
      ctx.strokeStyle = mark.color;
      ctx.lineWidth = mark.stroke;
      ctx.strokeRect(mark.x, mark.y, mark.width, mark.height);
      continue;
    }
    if (mark.kind === "text" && mark.text) {
      ctx.fillStyle = mark.color;
      ctx.font = `${mark.fontWeight} 14px "${mark.fontFamily}"`;
      ctx.textBaseline = "top";
      ctx.fillText(mark.text, mark.x, mark.y);
    }
  }
}
