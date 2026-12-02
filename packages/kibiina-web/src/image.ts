import { KibiinaError } from "./types.js";

export interface PreparedImage {
  /** The page, made small enough to send: a JPEG. */
  bytes: Uint8Array;
  mediaType: "image/jpeg";
  width: number;
  height: number;
  /** A tiny version as a data URL, a few kilobytes, kept inside the record itself. */
  thumbnail: string;
}

export interface PrepareOptions {
  /** Longest side of the saved picture, in pixels. 1600 keeps handwriting legible. */
  maxDim?: number;
  /** JPEG quality, 0 to 1. */
  quality?: number;
  thumbDim?: number;
  thumbQuality?: number;
}

type Canvas = OffscreenCanvas | HTMLCanvasElement;

function canvas(w: number, h: number): Canvas {
  if (typeof OffscreenCanvas !== "undefined") return new OffscreenCanvas(w, h);
  const c = document.createElement("canvas");
  c.width = w;
  c.height = h;
  return c;
}

async function toJpeg(c: Canvas, quality: number): Promise<Blob> {
  if (c instanceof OffscreenCanvas) return c.convertToBlob({ type: "image/jpeg", quality });
  return new Promise((resolve, reject) =>
    (c as HTMLCanvasElement).toBlob((b) => (b ? resolve(b) : reject(new Error("no picture"))), "image/jpeg", quality),
  );
}

async function draw(bitmap: ImageBitmap, longest: number, quality: number): Promise<{ blob: Blob; width: number; height: number }> {
  const scale = Math.min(1, longest / Math.max(bitmap.width, bitmap.height));
  const width = Math.max(1, Math.round(bitmap.width * scale));
  const height = Math.max(1, Math.round(bitmap.height * scale));
  const c = canvas(width, height);
  const ctx = c.getContext("2d") as CanvasRenderingContext2D | OffscreenCanvasRenderingContext2D | null;
  if (!ctx) throw new KibiinaError("This device cannot make the picture smaller.", "other");
  // A white ground, so a photo with transparency does not turn black as a JPEG.
  ctx.fillStyle = "#fff";
  ctx.fillRect(0, 0, width, height);
  ctx.drawImage(bitmap, 0, 0, width, height);
  return { blob: await toJpeg(c, quality), width, height };
}

const dataUrl = (blob: Blob): Promise<string> =>
  new Promise((resolve, reject) => {
    const r = new FileReader();
    r.onload = () => resolve(r.result as string);
    r.onerror = () => reject(r.error);
    r.readAsDataURL(blob);
  });

/**
 * Make a photograph of a page small enough for a slow link and still legible,
 * plus a tiny version to show in a list at once. This is the app's job, not
 * the protocol's (spec 07), so the library offers it as a helper.
 */
export async function prepareImage(file: Blob, opts: PrepareOptions = {}): Promise<PreparedImage> {
  let bitmap: ImageBitmap;
  try {
    // "from-image" turns a phone photo the right way up.
    bitmap = await createImageBitmap(file, { imageOrientation: "from-image" });
  } catch {
    throw new KibiinaError("That file is not a picture this device can read.", "other");
  }
  try {
    const main = await draw(bitmap, opts.maxDim ?? 1600, opts.quality ?? 0.6);
    const thumb = await draw(bitmap, opts.thumbDim ?? 160, opts.thumbQuality ?? 0.5);
    return {
      bytes: new Uint8Array(await main.blob.arrayBuffer()),
      mediaType: "image/jpeg",
      width: main.width,
      height: main.height,
      thumbnail: await dataUrl(thumb.blob),
    };
  } finally {
    bitmap.close();
  }
}
