/**
 * Reading a QR code from the camera. The browser's own BarcodeDetector
 * (W3C Shape Detection API) where it can read QR codes (Chrome on Android,
 * macOS and ChromeOS); everywhere else the QR reader of ZXing
 * (`@zxing/library`, Apache-2.0), loaded only then: its QR path alone, about
 * 100 kB, from deep imports so the rest of the library is never bundled.
 */

/** The part of the Shape Detection API used here (not yet in TypeScript's DOM types). */
interface DetectedBarcode {
  rawValue: string;
}
interface BarcodeDetectorLike {
  detect(source: CanvasImageSource): Promise<DetectedBarcode[]>;
}
interface BarcodeDetectorStatic {
  new (options: { formats: string[] }): BarcodeDetectorLike;
  getSupportedFormats(): Promise<string[]>;
}

/** Reads one frame; resolves to the code's text, or null when none is in view. */
export type FrameReader = (video: HTMLVideoElement) => Promise<string | null>;

export type DecoderKind = 'native' | 'zxing';

/** Longest side, in pixels, a frame is scaled to before ZXing reads it [D]: enough for a label at arm's length. */
const ZXING_MAX_SIDE = 720;

async function nativeReader(): Promise<FrameReader | null> {
  const Ctor = (globalThis as { BarcodeDetector?: BarcodeDetectorStatic }).BarcodeDetector;
  if (!Ctor) return null;
  try {
    const formats = await Ctor.getSupportedFormats();
    if (!formats.includes('qr_code')) return null;
  } catch {
    return null;
  }
  const detector = new Ctor({ formats: ['qr_code'] });
  return async (video) => {
    const found = await detector.detect(video);
    return found[0]?.rawValue ?? null;
  };
}

async function zxingReader(): Promise<FrameReader> {
  const [{ default: QRCodeReader }, { default: BinaryBitmap }, { default: HybridBinarizer }, lum] =
    await Promise.all([
      import('@zxing/library/esm/core/qrcode/QRCodeReader.js'),
      import('@zxing/library/esm/core/BinaryBitmap.js'),
      import('@zxing/library/esm/core/common/HybridBinarizer.js'),
      import('@zxing/library/esm/core/RGBLuminanceSource.js'),
    ]);
  const RGBLuminanceSource = lum.default;
  const reader = new QRCodeReader();
  const canvas = document.createElement('canvas');
  const context = canvas.getContext('2d', { willReadFrequently: true });
  if (!context) throw new Error('This browser cannot read camera frames.');
  const ctx: CanvasRenderingContext2D = context;
  const readFrame = (video: HTMLVideoElement): string | null => {
    const vw = video.videoWidth;
    const vh = video.videoHeight;
    if (!vw || !vh) return null;
    const k = Math.min(1, ZXING_MAX_SIDE / Math.max(vw, vh));
    const w = Math.round(vw * k);
    const h = Math.round(vh * k);
    canvas.width = w;
    canvas.height = h;
    ctx.drawImage(video, 0, 0, w, h);
    const rgba = ctx.getImageData(0, 0, w, h).data;
    const luma = new Uint8ClampedArray(w * h);
    for (let i = 0; i < w * h; i++) {
      // ZXing's own green-favouring average, (r + 2g + b) / 4 (RGBLuminanceSource).
      luma[i] = ((rgba[4 * i] ?? 0) + 2 * (rgba[4 * i + 1] ?? 0) + (rgba[4 * i + 2] ?? 0)) >> 2;
    }
    try {
      const bitmap = new BinaryBitmap(new HybridBinarizer(new RGBLuminanceSource(luma, w, h)));
      return reader.decode(bitmap).getText();
    } catch {
      // NotFound, checksum or format errors: no readable code in this frame.
      return null;
    } finally {
      reader.reset();
    }
  };
  return (video) => Promise.resolve(readFrame(video));
}

/** The best reader this browser has. */
export async function frameReader(): Promise<{ kind: DecoderKind; read: FrameReader }> {
  const native = await nativeReader();
  if (native) return { kind: 'native', read: native };
  return { kind: 'zxing', read: await zxingReader() };
}

/** Plain words for a camera error (getUserMedia's DOMException names). */
export function cameraErrorWords(e: unknown): string {
  const name = e instanceof DOMException || e instanceof Error ? e.name : '';
  switch (name) {
    case 'NotAllowedError':
    case 'SecurityError':
      return 'The camera was not allowed. You can allow it in the browser’s settings, or type the code instead.';
    case 'NotFoundError':
    case 'OverconstrainedError':
      return 'No camera was found on this device. Type the code from the sticker instead.';
    case 'NotReadableError':
    case 'AbortError':
      return 'The camera is busy in another app. Close that app and try again, or type the code instead.';
    default:
      return 'The camera could not be opened here. Type the code from the sticker instead.';
  }
}
