export type FunctionSpec = { type: string; values: string };

export type LightSnapshot = {
  id: string;
  name: string;
  ip?: string;
  version: string;
  online: boolean;
  hasKey: boolean;
  productId?: string;
  category?: string;
  dps: Record<string, string>;
  functions: Record<string, FunctionSpec>;
  state: Record<string, unknown>;
  rawDps: Record<string, unknown>;
};

export type Found = { id: string; ip: string; version: string; productKey?: string; lastSeen: number };

export type Status = {
  configured: boolean;
  session: boolean;
  hostIps: string[];
  port: number;
  discovered: Found[];
  devices: LightSnapshot[];
  party: PartyStatus;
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

export type PartyStatus = { running: boolean; config: PartyConfig };

export type SetupDevice = { id: string; name: string; hasKey: boolean };
