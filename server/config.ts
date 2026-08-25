import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { DEFAULT_DAYLIGHT, type DaylightConfig } from '../shared/daylight.ts';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

export const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..');
export const CONFIG_DIR = join(ROOT, 'config');
export const DIST_DIR = join(ROOT, 'dist');

export type FunctionSpec = { type: string; values: string };

export type DeviceConfig = {
  id: string;
  name: string;
  key: string;
  version: string;
  ip?: string;
  productId?: string;
  productName?: string;
  uuid?: string;
  category?: string;
  /** dpId -> code (ej: "20" -> "switch_led") */
  dps: Record<string, string>;
  /** code -> spec (type + values JSON) */
  functions: Record<string, FunctionSpec>;
};

export type TokenInfo = {
  t: number;
  uid: string;
  access_token: string;
  refresh_token: string;
  expire_time: number;
};

export type CloudSession = {
  userCode: string;
  terminalId: string;
  endpoint: string;
  token: TokenInfo;
};

const DEVICES_FILE = join(CONFIG_DIR, 'devices.json');
const SESSION_FILE = join(CONFIG_DIR, 'session.json');

function readJson<T>(file: string, fallback: T): T {
  if (!existsSync(file)) return fallback;
  try {
    return JSON.parse(readFileSync(file, 'utf8')) as T;
  } catch {
    return fallback;
  }
}

function writeJson(file: string, data: unknown) {
  if (!existsSync(CONFIG_DIR)) mkdirSync(CONFIG_DIR, { recursive: true });
  writeFileSync(file, JSON.stringify(data, null, 2) + '\n');
}

export const devicesStore = {
  load(): DeviceConfig[] {
    return readJson<{ devices: DeviceConfig[] }>(DEVICES_FILE, { devices: [] }).devices;
  },
  save(devices: DeviceConfig[]) {
    writeJson(DEVICES_FILE, { devices });
  },
};

export const sessionStore = {
  load(): CloudSession | null {
    return readJson<CloudSession | null>(SESSION_FILE, null);
  },
  save(session: CloudSession) {
    writeJson(SESSION_FILE, session);
  },
};

export type PartyConfig = {
  intervalMs: number;
  hueMode: 'random' | 'palette';
  minHueDistance: number;
  palette: number[];
  paletteOrder: 'cycle' | 'shuffle';
  perLight: boolean;
  fade: boolean;
  brightness: number;
  saturation: number;
  restoreOnStop: boolean;
};

export const DEFAULT_PARTY: PartyConfig = {
  intervalMs: 500,
  hueMode: 'random',
  minHueDistance: 70,
  palette: [0, 55, 120, 200, 275, 320],
  paletteOrder: 'cycle',
  perLight: true,
  fade: false,
  brightness: 100,
  saturation: 100,
  restoreOnStop: true,
};

const PARTY_FILE = join(CONFIG_DIR, 'party.json');

export const partyStore = {
  load(): PartyConfig {
    return { ...DEFAULT_PARTY, ...readJson<Partial<PartyConfig>>(PARTY_FILE, {}) };
  },
  save(cfg: PartyConfig) {
    writeJson(PARTY_FILE, cfg);
  },
};

const DAYLIGHT_FILE = join(CONFIG_DIR, 'daylight.json');

export const daylightStore = {
  load(): DaylightConfig {
    return { ...DEFAULT_DAYLIGHT, ...readJson<Partial<DaylightConfig>>(DAYLIGHT_FILE, {}) };
  },
  save(cfg: DaylightConfig) {
    writeJson(DAYLIGHT_FILE, cfg);
  },
};
