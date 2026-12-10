/**
 * Procedural textures drawn on a 2D canvas at runtime: no image files, no
 * downloads. Each is created once and cached for the app's lifetime.
 */
import {
  CanvasTexture,
  ClampToEdgeWrapping,
  LinearMipmapLinearFilter,
  RepeatWrapping,
  SRGBColorSpace,
  type Texture,
} from 'three';
import { seededRandom } from '@/lib/random';

const cache = new Map<string, Texture>();

function canvas(size: number): [HTMLCanvasElement, CanvasRenderingContext2D] {
  const el = document.createElement('canvas');
  el.width = size;
  el.height = size;
  const ctx = el.getContext('2d');
  if (!ctx) throw new Error('2D canvas is not available');
  return [el, ctx];
}

function cached(key: string, make: () => Texture): Texture {
  let texture = cache.get(key);
  if (!texture) {
    texture = make();
    cache.set(key, texture);
  }
  return texture;
}

/** Oak planks: 1 texture unit = 1 m, eight boards across with subtle grain. */
export function oakTexture(): Texture {
  return cached('oak', () => {
    const [el, ctx] = canvas(512);
    const rand = seededRandom(7);
    const boards = 8;
    const w = 512 / boards;
    for (let b = 0; b < boards; b++) {
      const shade = 0.9 + rand() * 0.16;
      ctx.fillStyle = `rgb(${176 * shade}, ${138 * shade}, ${98 * shade})`;
      ctx.fillRect(b * w, 0, w, 512);
      for (let g = 0; g < 26; g++) {
        ctx.strokeStyle = `rgba(90, 60, 35, ${0.04 + rand() * 0.06})`;
        ctx.lineWidth = 0.6 + rand();
        const x = b * w + rand() * w;
        ctx.beginPath();
        ctx.moveTo(x, 0);
        ctx.bezierCurveTo(
          x + rand() * 6 - 3,
          170,
          x + rand() * 6 - 3,
          340,
          x + rand() * 4 - 2,
          512,
        );
        ctx.stroke();
      }
      const joint = rand() * 512;
      ctx.fillStyle = 'rgba(60, 40, 25, 0.35)';
      ctx.fillRect(b * w, joint, w, 1.5);
      ctx.fillRect(b * w, 0, 1.2, 512);
    }
    return finish(new CanvasTexture(el), true);
  });
}

/** Square tiles with grout lines; 1 unit = 1 m, 30 cm tiles. */
export function tileTexture(): Texture {
  return cached('tile', () => {
    const [el, ctx] = canvas(300);
    const rand = seededRandom(11);
    const tiles = 3;
    const s = 300 / tiles;
    ctx.fillStyle = '#9c988f';
    ctx.fillRect(0, 0, 300, 300);
    for (let i = 0; i < tiles; i++) {
      for (let j = 0; j < tiles; j++) {
        const shade = 0.96 + rand() * 0.05;
        ctx.fillStyle = `rgb(${207 * shade}, ${204 * shade}, ${196 * shade})`;
        ctx.fillRect(i * s + 1.5, j * s + 1.5, s - 3, s - 3);
      }
    }
    return finish(new CanvasTexture(el), true);
  });
}

/** Soft radial falloff (white centre → transparent edge) for glows and light pools. */
export function radialGlowTexture(): Texture {
  return cached('glow', () => {
    const [el, ctx] = canvas(256);
    const g = ctx.createRadialGradient(128, 128, 0, 128, 128, 128);
    g.addColorStop(0, 'rgba(255,255,255,1)');
    g.addColorStop(0.25, 'rgba(255,255,255,0.55)');
    g.addColorStop(0.6, 'rgba(255,255,255,0.12)');
    g.addColorStop(1, 'rgba(255,255,255,0)');
    ctx.fillStyle = g;
    ctx.fillRect(0, 0, 256, 256);
    const t = new CanvasTexture(el);
    t.wrapS = ClampToEdgeWrapping;
    t.wrapT = ClampToEdgeWrapping;
    return t;
  });
}

/** Warm vignette backdrop with fine noise (dithers banding on 8-bit displays). */
export function backdropTexture(inner: string, outer: string): Texture {
  return cached(`backdrop:${inner}:${outer}`, () => {
    const [el, ctx] = canvas(1024);
    const g = ctx.createRadialGradient(560, 430, 40, 512, 512, 760);
    g.addColorStop(0, inner);
    g.addColorStop(1, outer);
    ctx.fillStyle = g;
    ctx.fillRect(0, 0, 1024, 1024);
    const img = ctx.getImageData(0, 0, 1024, 1024);
    const rand = seededRandom(3);
    for (let i = 0; i < img.data.length; i += 4) {
      const n = (rand() - 0.5) * 5;
      img.data[i] = (img.data[i] ?? 0) + n;
      img.data[i + 1] = (img.data[i + 1] ?? 0) + n;
      img.data[i + 2] = (img.data[i + 2] ?? 0) + n;
    }
    ctx.putImageData(img, 0, 0);
    const t = new CanvasTexture(el);
    t.colorSpace = SRGBColorSpace;
    return t;
  });
}

function finish(texture: CanvasTexture, repeat: boolean): CanvasTexture {
  texture.colorSpace = SRGBColorSpace;
  texture.anisotropy = 8;
  texture.minFilter = LinearMipmapLinearFilter;
  if (repeat) {
    texture.wrapS = RepeatWrapping;
    texture.wrapT = RepeatWrapping;
  }
  return texture;
}
