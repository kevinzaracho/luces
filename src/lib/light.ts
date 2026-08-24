import type { LightSnapshot } from '../types.ts';

export type Caps = {
  power?: string;
  mode?: string;
  bright?: string;
  temp?: string;
  colour?: string;
  brightRange: [number, number];
  tempRange: [number, number];
  colourVersion: 'v1' | 'v2';
};

function pick(codes: string[], wanted: string[]): string | undefined {
  return wanted.find((w) => codes.includes(w));
}

function range(snap: LightSnapshot, code: string | undefined, fallback: [number, number]): [number, number] {
  if (!code) return fallback;
  try {
    const v = JSON.parse(snap.functions[code]?.values ?? '{}') as { min?: number; max?: number };
    if (typeof v.min === 'number' && typeof v.max === 'number') return [v.min, v.max];
  } catch {
    /* sin spec */
  }
  return fallback;
}

export function caps(snap: LightSnapshot): Caps {
  const codes = [...new Set([...Object.values(snap.dps), ...Object.keys(snap.state)])];
  const bright = pick(codes, ['bright_value_v2', 'bright_value']);
  const temp = pick(codes, ['temp_value_v2', 'temp_value']);
  const colour = pick(codes, ['colour_data_v2', 'colour_data']);
  const v2 = colour === 'colour_data_v2' || bright === 'bright_value_v2';
  return {
    power: pick(codes, ['switch_led', 'switch', 'led_switch', 'switch_1']),
    mode: pick(codes, ['work_mode']),
    bright,
    temp,
    colour,
    brightRange: range(snap, bright, v2 ? [10, 1000] : [25, 255]),
    tempRange: range(snap, temp, v2 ? [0, 1000] : [0, 255]),
    colourVersion: v2 ? 'v2' : 'v1',
  };
}

export type Hsv = { h: number; s: number; v: number }; // h 0-360, s 0-1, v 0-1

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

export function hexToHsv(hex: string): Hsv {
  const n = parseInt(hex.replace('#', ''), 16);
  return rgbToHsv((n >> 16) & 255, (n >> 8) & 255, n & 255);
}

export function hsvToHex(hsv: Hsv): string {
  return '#' + hsvToRgb(hsv).map((x) => x.toString(16).padStart(2, '0')).join('');
}

const hex = (n: number, w: number) => Math.round(n).toString(16).padStart(w, '0');

/** v2: hhhhssssvvvv (h 0-360, s 0-1000, v 0-1000). v1: rrggbbhhhhssvv. */
export function encodeColour(version: 'v1' | 'v2', { h, s, v }: Hsv): string {
  if (version === 'v2') return hex(h, 4) + hex(s * 1000, 4) + hex(v * 1000, 4);
  const [r, g, b] = hsvToRgb({ h, s, v });
  return hex(r, 2) + hex(g, 2) + hex(b, 2) + hex(h, 4) + hex(s * 255, 2) + hex(v * 255, 2);
}

export function decodeColour(version: 'v1' | 'v2', raw: unknown): Hsv | null {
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
    /* formato raro */
  }
  return null;
}

export function pct(value: unknown, [min, max]: [number, number]): number {
  const n = typeof value === 'number' ? value : min;
  return Math.round(((n - min) / (max - min)) * 100);
}

export function fromPct(p: number, [min, max]: [number, number]): number {
  return Math.round(min + (max - min) * (Math.min(100, Math.max(0, p)) / 100));
}
