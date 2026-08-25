import type { LightSnapshot } from '../types.ts';
import { decodeColour, hsvToHex, type ColourVersion } from '../../shared/colour.ts';

export * from '../../shared/colour.ts';

export type Caps = {
  power?: string;
  mode?: string;
  bright?: string;
  temp?: string;
  colour?: string;
  countdown?: string;
  dnd?: string;
  brightRange: [number, number];
  tempRange: [number, number];
  colourVersion: ColourVersion;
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
    countdown: pick(codes, ['countdown_1', 'countdown']),
    dnd: pick(codes, ['do_not_disturb']),
    brightRange: range(snap, bright, v2 ? [10, 1000] : [25, 255]),
    tempRange: range(snap, temp, v2 ? [0, 1000] : [0, 255]),
    colourVersion: v2 ? 'v2' : 'v1',
  };
}

export function pct(value: unknown, [min, max]: [number, number]): number {
  const n = typeof value === 'number' ? value : min;
  return Math.round(((n - min) / (max - min)) * 100);
}

export function fromPct(p: number, [min, max]: [number, number]): number {
  return Math.round(min + (max - min) * (Math.min(100, Math.max(0, p)) / 100));
}

/** Tuya temp 0 (cálida) → 1000 (fría) ≈ 2700K → 6500K. */
export function kelvin(tempP: number): number {
  return Math.round((2700 + (6500 - 2700) * (tempP / 100)) / 50) * 50;
}

export function tempLabel(tempP: number): string {
  return tempP < 30 ? 'Cálida' : tempP < 65 ? 'Neutra' : 'Fría';
}

/** Color CSS de la luz blanca según temperatura (0 cálida → 100 fría). */
export function whiteColour(tempP: number): string {
  const warm = [255, 184, 100];
  const cool = [200, 222, 255];
  const t = tempP / 100;
  const c = warm.map((w, i) => Math.round(w + (cool[i] - w) * t));
  return `rgb(${c[0]} ${c[1]} ${c[2]})`;
}

export type Look = {
  on: boolean;
  mode: 'white' | 'colour' | string;
  brightP: number;
  tempP: number;
  hsv: { h: number; s: number; v: number } | null;
  colour: string;
  intensity: number;
};

export function look(snap: LightSnapshot, c: Caps): Look {
  const on = c.power ? Boolean(snap.state[c.power]) : false;
  const mode = c.mode ? String(snap.state[c.mode] ?? 'white') : 'white';
  const brightP = pct(snap.state[c.bright ?? ''], c.brightRange);
  const tempP = pct(snap.state[c.temp ?? ''], c.tempRange);
  const hsv = c.colour ? decodeColour(c.colourVersion, snap.state[c.colour]) : null;
  const isColour = mode === 'colour' && hsv;
  const colour = isColour ? hsvToHex({ h: hsv.h, s: hsv.s, v: 1 }) : whiteColour(tempP);
  const intensity = on ? Math.max(0.15, (isColour ? hsv.v : brightP / 100)) : 0;
  return { on, mode, brightP, tempP, hsv, colour, intensity };
}
