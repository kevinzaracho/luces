export type Hsv = { h: number; s: number; v: number }; // h 0-360, s 0-1, v 0-1
export type ColourVersion = 'v1' | 'v2';

export function hsvToRgb({ h, s, v }: Hsv): [number, number, number] {
  const c = v * s;
  const x = c * (1 - Math.abs(((h / 60) % 2) - 1));
  const m = v - c;
  const [r, g, b] =
    h < 60 ? [c, x, 0] : h < 120 ? [x, c, 0] : h < 180 ? [0, c, x] : h < 240 ? [0, x, c] : h < 300 ? [x, 0, c] : [c, 0, x];
  return [Math.round((r + m) * 255), Math.round((g + m) * 255), Math.round((b + m) * 255)];
}

export function rgbToHsv(r: number, g: number, b: number): Hsv {
  const rr = r / 255, gg = g / 255, bb = b / 255;
  const max = Math.max(rr, gg, bb), min = Math.min(rr, gg, bb);
  const d = max - min;
  let h = 0;
  if (d) {
    if (max === rr) h = 60 * (((gg - bb) / d) % 6);
    else if (max === gg) h = 60 * ((bb - rr) / d + 2);
    else h = 60 * ((rr - gg) / d + 4);
  }
  if (h < 0) h += 360;
  return { h, s: max ? d / max : 0, v: max };
}

export function hsvToHex(hsv: Hsv): string {
  return '#' + hsvToRgb(hsv).map((x) => x.toString(16).padStart(2, '0')).join('');
}

export function hexToHsv(hex: string): Hsv {
  const n = parseInt(hex.replace('#', ''), 16);
  return rgbToHsv((n >> 16) & 255, (n >> 8) & 255, n & 255);
}

const hex = (n: number, w: number) => Math.round(n).toString(16).padStart(w, '0');

/** v2: hhhhssssvvvv (h 0-360, s 0-1000, v 0-1000). v1: rrggbbhhhhssvv. */
export function encodeColour(version: ColourVersion, { h, s, v }: Hsv): string {
  const hh = ((Math.round(h) % 360) + 360) % 360;
  if (version === 'v2') return hex(hh, 4) + hex(s * 1000, 4) + hex(v * 1000, 4);
  const [r, g, b] = hsvToRgb({ h: hh, s, v });
  return hex(r, 2) + hex(g, 2) + hex(b, 2) + hex(hh, 4) + hex(s * 255, 2) + hex(v * 255, 2);
}

export function decodeColour(version: ColourVersion, raw: unknown): Hsv | null {
  if (typeof raw !== 'string') return null;
  try {
    if (raw.startsWith('{')) {
      const j = JSON.parse(raw) as { h: number; s: number; v: number };
      return { h: j.h, s: j.s / 1000, v: j.v / 1000 };
    }
    if (version === 'v2' && raw.length >= 12) {
      return { h: parseInt(raw.slice(0, 4), 16), s: parseInt(raw.slice(4, 8), 16) / 1000, v: parseInt(raw.slice(8, 12), 16) / 1000 };
    }
    if (raw.length >= 14) {
      return { h: parseInt(raw.slice(6, 10), 16), s: parseInt(raw.slice(10, 12), 16) / 255, v: parseInt(raw.slice(12, 14), 16) / 255 };
    }
  } catch {
    /* formato desconocido */
  }
  return null;
}

/** Interpola dos HSV por el camino corto del hue. */
export function lerpHsv(a: Hsv, b: Hsv, t: number): Hsv {
  let dh = b.h - a.h;
  if (dh > 180) dh -= 360;
  if (dh < -180) dh += 360;
  return { h: (a.h + dh * t + 360) % 360, s: a.s + (b.s - a.s) * t, v: a.v + (b.v - a.v) * t };
}
