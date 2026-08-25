const KEY = 'luces.prefs';

export type Prefs = { transitionMs: number; userCode: string };

const defaults: Prefs = { transitionMs: 400, userCode: '' };

export function loadPrefs(): Prefs {
  try {
    return { ...defaults, ...(JSON.parse(localStorage.getItem(KEY) ?? '{}') as Partial<Prefs>) };
  } catch {
    return defaults;
  }
}

export function savePrefs(p: Partial<Prefs>) {
  try {
    localStorage.setItem(KEY, JSON.stringify({ ...loadPrefs(), ...p }));
  } catch {
    /* sin storage */
  }
}

export const TRANSITIONS: { ms: number; label: string; hint: string }[] = [
  { ms: 0, label: 'Instantáneo', hint: 'como la app de Tuya' },
  { ms: 400, label: 'Suave', hint: '0,4 s' },
  { ms: 1000, label: 'Lento', hint: '1 s' },
  { ms: 2500, label: 'Muy lento', hint: '2,5 s' },
];
