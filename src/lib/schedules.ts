import type { LightSnapshot, Schedule, ScheduleDraft } from '../types.ts';
import { kelvin } from './light.ts';
import { WHITE_SCENES } from './scenes.ts';

/** La semana como se lee acá: de lunes a domingo (`d` es el número de `Date.getDay()`). */
export const WEEK = [
  { d: 1, letter: 'L', abbr: 'Lun', name: 'lunes' },
  { d: 2, letter: 'M', abbr: 'Mar', name: 'martes' },
  { d: 3, letter: 'M', abbr: 'Mié', name: 'miércoles' },
  { d: 4, letter: 'J', abbr: 'Jue', name: 'jueves' },
  { d: 5, letter: 'V', abbr: 'Vie', name: 'viernes' },
  { d: 6, letter: 'S', abbr: 'Sáb', name: 'sábado' },
  { d: 0, letter: 'D', abbr: 'Dom', name: 'domingo' },
];

export const DAY_PRESETS = [
  { label: 'Todos los días', days: [0, 1, 2, 3, 4, 5, 6] },
  { label: 'Lun a vie', days: [1, 2, 3, 4, 5] },
  { label: 'Fin de semana', days: [0, 6] },
  { label: 'Una sola vez', days: [] as number[] },
];

export const FADES = [
  { min: 0, label: 'No' },
  { min: 1, label: '1 min' },
  { min: 5, label: '5 min' },
  { min: 15, label: '15 min' },
  { min: 30, label: '30 min' },
];

export const sameDays = (a: number[], b: number[]) => a.length === b.length && [...a].sort().every((d, i) => d === [...b].sort()[i]);

export function daysLabel(days: number[]): string {
  const preset = DAY_PRESETS.find((p) => sameDays(p.days, days));
  if (preset) return preset.label;
  return WEEK.filter((w) => days.includes(w.d))
    .map((w) => w.abbr)
    .join(', ');
}

/** -15 → "15 min antes", 90 → "1 h 30 min después", 0 → "justo". */
export function offsetLabel(min: number): string {
  if (!min) return 'justo';
  const abs = Math.abs(min);
  const h = Math.floor(abs / 60);
  const m = abs % 60;
  const text = h ? (m ? `${h} h ${m} min` : `${h} h`) : `${m} min`;
  return `${text} ${min < 0 ? 'antes' : 'después'}`;
}

export function lookLabel(s: Pick<ScheduleDraft, 'look' | 'brightness' | 'temperature'>): string {
  if (s.look === 'keep') return 'como estaba';
  if (s.look === 'natural') return 'con luz natural';
  const scene = WHITE_SCENES.find((w) => w.brightness === s.brightness && w.temperature === s.temperature);
  return scene ? `en ${scene.name.toLowerCase()}` : `al ${s.brightness}% · ${kelvin(s.temperature)} K`;
}

export function lightsLabel(ids: string[], lights: LightSnapshot[]): string {
  if (!ids.length) return 'Todas las luces';
  const names = ids.map((id) => lights.find((l) => l.id === id)?.name).filter(Boolean) as string[];
  if (!names.length) return 'Luces que ya no están';
  return names.join(', ');
}

/** Una zona IANA que el navegador entienda (si no, la del navegador). */
export function safeZone(tz: string | undefined): string | undefined {
  if (!tz) return undefined;
  try {
    new Intl.DateTimeFormat('es-AR', { timeZone: tz });
    return tz;
  } catch {
    return undefined;
  }
}

export function clock(ms: number, timeZone?: string): string {
  return new Intl.DateTimeFormat('es-AR', { timeZone, hour: '2-digit', minute: '2-digit', hourCycle: 'h23' }).format(new Date(ms));
}

/** Número de día civil en la zona (para saber si algo es hoy, mañana…). */
function dayNumber(ms: number, timeZone?: string): number {
  const [y, m, d] = new Intl.DateTimeFormat('en-CA', { timeZone, year: 'numeric', month: '2-digit', day: '2-digit' })
    .format(new Date(ms))
    .split('-')
    .map(Number);
  return Date.UTC(y, m - 1, d) / 86_400_000;
}

/** "hoy 19:05", "mañana 07:30", "el lunes 07:30", "el 24/10 07:30". */
export function whenLabel(ms: number, now: number, timeZone?: string): string {
  const diff = dayNumber(ms, timeZone) - dayNumber(now, timeZone);
  const time = clock(ms, timeZone);
  if (diff === 0) return `hoy ${time}`;
  if (diff === 1) return `mañana ${time}`;
  if (diff > 1 && diff < 7) return `el ${new Intl.DateTimeFormat('es-AR', { timeZone, weekday: 'long' }).format(new Date(ms))} ${time}`;
  return `el ${new Intl.DateTimeFormat('es-AR', { timeZone, day: 'numeric', month: 'numeric' }).format(new Date(ms))} ${time}`;
}

/** El horario por defecto: prender todas a la próxima hora en punto, todos los días. */
export function newDraft(now: number, timeZone?: string): ScheduleDraft {
  const hour = (Number(clock(now, timeZone).slice(0, 2)) + 1) % 24;
  return {
    enabled: true,
    action: 'on',
    trigger: 'time',
    time: `${String(hour).padStart(2, '0')}:00`,
    offsetMin: 0,
    days: [0, 1, 2, 3, 4, 5, 6],
    lights: [],
    look: 'keep',
    brightness: 60,
    temperature: 20,
    fadeMin: 0,
  };
}

export function toDraft(s: Schedule): ScheduleDraft {
  const { id: _id, armedAt: _armed, last: _last, next: _next, ...draft } = s;
  return draft;
}

/** El que corre antes de todos los activos. */
export function upcoming(list: Schedule[]): Schedule | undefined {
  return list.filter((s) => s.enabled && s.next != null).sort((a, b) => a.next! - b.next!)[0];
}
