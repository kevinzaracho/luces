import type { LucideIcon } from 'lucide-react';
import { BookOpen, Clapperboard, Moon, PartyPopper, Sofa, Sun } from 'lucide-react';
import { encodeColour } from '../../shared/colour.ts';
import { fromPct, type Caps } from './light.ts';

export type Scene = {
  id: string;
  name: string;
  icon: LucideIcon;
  swatch: string;
  values: (c: Caps) => Record<string, unknown>;
};

function white(c: Caps, brightP: number, tempP: number): Record<string, unknown> {
  const v: Record<string, unknown> = {};
  if (c.power) v[c.power] = true;
  if (c.mode) v[c.mode] = 'white';
  if (c.bright) v[c.bright] = fromPct(brightP, c.brightRange);
  if (c.temp) v[c.temp] = fromPct(tempP, c.tempRange);
  return v;
}

function colour(c: Caps, h: number, s: number, vv: number): Record<string, unknown> {
  const v: Record<string, unknown> = {};
  if (c.power) v[c.power] = true;
  if (c.mode) v[c.mode] = 'colour';
  if (c.colour) v[c.colour] = encodeColour(c.colourVersion, { h, s, v: vv });
  return v;
}

export const SCENES: Scene[] = [
  { id: 'noche', name: 'Noche', icon: Moon, swatch: '#ff9a3c', values: (c) => white(c, 8, 0) },
  { id: 'relax', name: 'Relax', icon: Sofa, swatch: '#ffb455', values: (c) => white(c, 35, 12) },
  { id: 'lectura', name: 'Lectura', icon: BookOpen, swatch: '#ffe2b8', values: (c) => white(c, 85, 55) },
  { id: 'dia', name: 'Día', icon: Sun, swatch: '#d8e6ff', values: (c) => white(c, 100, 100) },
  { id: 'peli', name: 'Peli', icon: Clapperboard, swatch: '#c2410c', values: (c) => colour(c, 24, 0.95, 0.3) },
  { id: 'fiesta', name: 'Fiesta', icon: PartyPopper, swatch: '#d946ef', values: (c) => colour(c, 300, 1, 1) },
];
