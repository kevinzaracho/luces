import { EventEmitter } from 'node:events';
import TuyAPI from 'tuyapi';
import type { DeviceConfig } from './config.ts';
import { Discovery } from './discovery.ts';
import { decodeColour, encodeColour, lerpHsv } from '../shared/colour.ts';

type Dps = Record<string, unknown>;

const CONNECT_TIMEOUT_MS = 8000;
const RECONNECT_MS = 10_000;
const REFRESH_TIMEOUT_MS = 6000;
const FADE_STEP_MS = 90;
const FADE_MAX_STEPS = 30;
const FADE_CODES = new Set(['bright_value_v2', 'bright_value', 'temp_value_v2', 'temp_value']);
const COLOUR_CODES = new Set(['colour_data_v2', 'colour_data']);
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

// Mapeos por defecto para lámparas Tuya cuando no hay config de la nube.
const DEFAULT_DPS_V2: Record<string, string> = {
  '20': 'switch_led', '21': 'work_mode', '22': 'bright_value_v2', '23': 'temp_value_v2',
  '24': 'colour_data_v2', '25': 'scene_data_v2', '26': 'countdown_1',
};
const DEFAULT_DPS_V1: Record<string, string> = {
  '1': 'switch_led', '2': 'work_mode', '3': 'bright_value', '4': 'temp_value', '5': 'colour_data',
};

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
  functions: DeviceConfig['functions'];
  state: Record<string, unknown>;
  rawDps: Dps;
};

export class Light extends EventEmitter {
  cfg: DeviceConfig;
  ip?: string;
  online = false;
  rawDps: Dps = {};
  private dev?: InstanceType<typeof TuyAPI>;
  private reconnectTimer?: NodeJS.Timeout;
  private stopped = false;

  constructor(cfg: DeviceConfig) {
    super();
    this.cfg = cfg;
    this.ip = cfg.ip;
  }

  get dpMap(): Record<string, string> {
    if (Object.keys(this.cfg.dps ?? {}).length) return this.cfg.dps;
    if ('20' in this.rawDps) return DEFAULT_DPS_V2;
    if ('1' in this.rawDps) return DEFAULT_DPS_V1;
    return {};
  }

  get state(): Record<string, unknown> {
    const map = this.dpMap;
    const out: Record<string, unknown> = {};
    for (const [dp, v] of Object.entries(this.rawDps)) out[map[dp] ?? dp] = v;
    return out;
  }

  snapshot(): LightSnapshot {
    return {
      id: this.cfg.id,
      name: this.cfg.name,
      ip: this.ip,
      version: this.cfg.version,
      online: this.online,
      hasKey: Boolean(this.cfg.key),
      productId: this.cfg.productId,
      category: this.cfg.category,
      dps: this.dpMap,
      functions: this.cfg.functions ?? {},
      state: this.state,
      rawDps: this.rawDps,
    };
  }

  setIp(ip: string) {
    if (this.ip === ip) return;
    this.ip = ip;
    this.disconnect();
    void this.connect();
  }

  async connect() {
    if (this.stopped || this.dev || !this.ip || !this.cfg.key) return;
    const dev = new TuyAPI({
      id: this.cfg.id,
      key: this.cfg.key,
      ip: this.ip,
      version: this.cfg.version || '3.5',
      issueGetOnConnect: true,
    });
    this.dev = dev;
    dev.on('connected', () => {
      this.online = true;
      this.emit('log', `${this.cfg.name}: conectada (${this.ip})`);
      this.emit('change');
    });
    dev.on('disconnected', () => {
      this.online = false;
      this.emit('log', `${this.cfg.name}: desconectada`);
      this.emit('change');
      this.dev = undefined;
      this.scheduleReconnect();
    });
    dev.on('error', (e: Error) => this.emit('log', `${this.cfg.name}: error ${e.message ?? e}`));
    const onData = (payload: unknown) => {
      const p = payload as { dps?: Dps; data?: { dps?: Dps } } | null;
      const dps = p?.dps ?? p?.data?.dps;
      if (!dps) return;
      Object.assign(this.rawDps, dps);
      this.emit('change');
    };
    dev.on('data', onData);
    dev.on('dp-refresh', onData);
    // tuyapi no rechaza connect() si el dispositivo corta el socket durante el
    // handshake 3.4/3.5 (key incorrecta): timeout propio.
    const timeout = new Promise<never>((_, reject) =>
      setTimeout(() => reject(new Error('timeout en handshake (¿local key incorrecta?)')), CONNECT_TIMEOUT_MS),
    );
    try {
      await Promise.race([dev.connect(), timeout]);
    } catch (e) {
      if (this.dev !== dev) return;
      this.emit('log', `${this.cfg.name}: no conecta: ${(e as Error).message}`);
      dev.removeAllListeners();
      dev.disconnect();
      this.dev = undefined;
      this.online = false;
      this.emit('change');
      this.scheduleReconnect();
    }
  }

  private scheduleReconnect() {
    if (this.stopped || this.reconnectTimer) return;
    this.reconnectTimer = setTimeout(() => {
      this.reconnectTimer = undefined;
      void this.connect();
    }, RECONNECT_MS);
  }

  disconnect() {
    if (this.reconnectTimer) clearTimeout(this.reconnectTimer);
    this.reconnectTimer = undefined;
    const dev = this.dev;
    this.dev = undefined;
    if (dev) {
      dev.removeAllListeners();
      dev.disconnect();
    }
    this.online = false;
  }

  stop() {
    this.stopped = true;
    this.disconnect();
  }

  async refresh() {
    if (!this.dev || !this.online) throw new Error('offline');
    // El estado llega igual por el evento 'data'; el timeout evita que get() quede colgado.
    const timeout = new Promise<null>((resolve) => setTimeout(() => resolve(null), REFRESH_TIMEOUT_MS));
    const r = (await Promise.race([this.dev.get({ schema: true }), timeout])) as { dps?: Dps } | Dps | null;
    const dps = r && ((r as { dps?: Dps }).dps ?? (r as Dps));
    if (dps && typeof dps === 'object') Object.assign(this.rawDps, dps);
    this.emit('change');
  }

  private fadeToken = 0;

  private async send(values: Record<string, unknown>) {
    if (!this.dev || !this.online) throw new Error('offline');
    const codeToDp: Record<string, string> = {};
    for (const [dp, code] of Object.entries(this.dpMap)) codeToDp[code] = dp;
    const data: Dps = {};
    for (const [k, v] of Object.entries(values)) data[codeToDp[k] ?? k] = v;
    await this.dev.set({ multiple: true, data, shouldWaitForResponse: false });
    Object.assign(this.rawDps, data);
    this.emit('change');
  }

  /**
   * values: { code -> value } (o dpId directo si no hay mapeo).
   * transitionMs > 0: brillo/temperatura/color se interpolan en pasos desde el estado actual.
   */
  async set(values: Record<string, unknown>, transitionMs = 0) {
    if (!this.dev || !this.online) throw new Error('offline');
    const token = ++this.fadeToken;
    const state = this.state;
    const wasOn = Boolean(state.switch_led ?? state.switch ?? true);
    const immediate: Record<string, unknown> = {};
    const fades: { code: string; from: number; to: number }[] = [];
    const colourFades: { code: string; from: ReturnType<typeof decodeColour>; to: ReturnType<typeof decodeColour> }[] = [];
    for (const [code, v] of Object.entries(values)) {
      const cur = state[code];
      if (transitionMs >= 2 * FADE_STEP_MS && wasOn && FADE_CODES.has(code) && typeof v === 'number' && typeof cur === 'number' && cur !== v) {
        fades.push({ code, from: cur, to: v });
      } else if (transitionMs >= 2 * FADE_STEP_MS && wasOn && COLOUR_CODES.has(code) && typeof v === 'string' && typeof cur === 'string') {
        const version = code.endsWith('_v2') ? 'v2' : 'v1';
        const from = decodeColour(version, cur);
        const to = decodeColour(version, v);
        if (from && to && state.work_mode === 'colour') colourFades.push({ code, from, to });
        else immediate[code] = v;
      } else {
        immediate[code] = v;
      }
    }
    if (Object.keys(immediate).length) await this.send(immediate);
    if (!fades.length && !colourFades.length) return;

    const steps = Math.max(2, Math.min(FADE_MAX_STEPS, Math.round(transitionMs / FADE_STEP_MS)));
    const stepMs = transitionMs / steps;
    for (let i = 1; i <= steps; i++) {
      if (token !== this.fadeToken || !this.online) return;
      const t = i / steps;
      const frame: Record<string, unknown> = {};
      for (const f of fades) frame[f.code] = Math.round(f.from + (f.to - f.from) * t);
      for (const c of colourFades) frame[c.code] = encodeColour(c.code.endsWith('_v2') ? 'v2' : 'v1', lerpHsv(c.from!, c.to!, t));
      await this.send(frame);
      if (i < steps) await sleep(stepMs);
    }
  }
}

export class LightManager extends EventEmitter {
  lights = new Map<string, Light>();
  discovery = new Discovery();

  constructor(configs: DeviceConfig[]) {
    super();
    this.discovery.on('device', (f) => {
      const l = this.lights.get(f.id);
      if (l) {
        l.setIp(f.ip);
        if (l.cfg.ip !== f.ip) {
          l.cfg.ip = f.ip;
          this.emit('ip-change', l.cfg.id, f.ip);
        }
      }
      this.emit('discovery');
    });
    this.discovery.on('log', (m: string) => this.emit('log', m));
    this.load(configs);
  }

  start() {
    this.discovery.start();
    for (const l of this.lights.values()) void l.connect();
  }

  load(configs: DeviceConfig[]) {
    for (const l of this.lights.values()) l.stop();
    this.lights.clear();
    for (const cfg of configs) {
      const light = new Light(cfg);
      const found = this.discovery.found.get(cfg.id);
      if (found) light.ip = found.ip;
      light.on('change', () => this.emit('state', light.snapshot()));
      light.on('log', (m: string) => this.emit('log', m));
      this.lights.set(cfg.id, light);
      void light.connect();
    }
  }

  snapshots(): LightSnapshot[] {
    return [...this.lights.values()].map((l) => l.snapshot());
  }
}
