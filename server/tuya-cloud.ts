/**
 * Port mínimo de tuya-device-sharing-sdk (la API "Smart Life sharing" que usa
 * Home Assistant). Login por QR con la app Smart Life, sin cuenta de developer.
 * Devuelve local_key + mapeo dpId->code de cada dispositivo.
 */
import { createCipheriv, createDecipheriv, createHash, createHmac, randomUUID } from 'node:crypto';
import type { CloudSession, DeviceConfig, TokenInfo } from './config.ts';

export const CLIENT_ID = 'HA_3y9q4ak7g4ephrvke';
export const SCHEMA = 'haauthorize';
const LOGIN_HOST = 'https://apigw.iotbing.com';

export class CloudError extends Error {
  code: string | number;
  constructor(code: string | number, msg: string) {
    super(`${msg} (code ${code})`);
    this.code = code;
  }
}

type ApiResponse = { success: boolean; code?: string | number; msg?: string; t?: number; result?: unknown };

export async function requestQrToken(userCode: string): Promise<string> {
  const url = `${LOGIN_HOST}/v1.0/m/life/home-assistant/qrcode/tokens?clientid=${CLIENT_ID}&usercode=${encodeURIComponent(userCode)}&schema=${SCHEMA}`;
  const res = await fetch(url, { method: 'POST' });
  const json = (await res.json()) as ApiResponse;
  if (!json.success) throw new CloudError(json.code ?? '?', json.msg ?? 'error pidiendo QR');
  return (json.result as { qrcode: string }).qrcode;
}

export type LoginResult = {
  t: number;
  uid: string;
  access_token: string;
  refresh_token: string;
  expire_time: number;
  endpoint: string;
  terminal_id: string;
  [k: string]: unknown;
};

export async function pollLogin(token: string, userCode: string): Promise<{ ok: true; result: LoginResult } | { ok: false; code?: string | number; msg?: string }> {
  const url = `${LOGIN_HOST}/v1.0/m/life/home-assistant/qrcode/tokens/${token}?clientid=${CLIENT_ID}&usercode=${encodeURIComponent(userCode)}`;
  const res = await fetch(url);
  const json = (await res.json()) as ApiResponse;
  if (json.success) return { ok: true, result: { ...(json.result as LoginResult), t: json.t ?? Date.now() } };
  return { ok: false, code: json.code, msg: json.msg };
}

export function sessionFromLogin(userCode: string, r: LoginResult): CloudSession {
  return {
    userCode,
    terminalId: r.terminal_id,
    endpoint: r.endpoint,
    token: { t: r.t, uid: r.uid, access_token: r.access_token, refresh_token: r.refresh_token, expire_time: r.expire_time },
  };
}

const NONCE_CHARS = 'ABCDEFGHJKMNPQRSTWXYZabcdefhijkmnprstwxyz2345678';
function randomNonce(n = 12): string {
  let out = '';
  for (let i = 0; i < n; i++) out += NONCE_CHARS[Math.floor(Math.random() * NONCE_CHARS.length)];
  return out;
}

function gcmEncrypt(plain: string, secret: string): string {
  const nonce = Buffer.from(randomNonce(12), 'utf8');
  const cipher = createCipheriv('aes-128-gcm', Buffer.from(secret, 'utf8'), nonce);
  const ct = Buffer.concat([cipher.update(plain, 'utf8'), cipher.final(), cipher.getAuthTag()]);
  return nonce.toString('base64') + ct.toString('base64');
}

function gcmDecrypt(b64: string, secret: string): string {
  const data = Buffer.from(b64, 'base64');
  const nonce = data.subarray(0, 12);
  const tag = data.subarray(data.length - 16);
  const ct = data.subarray(12, data.length - 16);
  const decipher = createDecipheriv('aes-128-gcm', Buffer.from(secret, 'utf8'), nonce);
  decipher.setAuthTag(tag);
  return Buffer.concat([decipher.update(ct), decipher.final()]).toString('utf8');
}

export class CloudApi {
  private session: CloudSession;
  private refreshing = false;
  private onToken?: (s: CloudSession) => void;

  constructor(session: CloudSession, onToken?: (s: CloudSession) => void) {
    this.session = session;
    this.onToken = onToken;
  }

  private get token(): TokenInfo {
    return this.session.token;
  }

  private async refreshIfNeeded() {
    if (this.refreshing) return;
    const expiresAt = this.token.t + this.token.expire_time * 1000;
    if (expiresAt - 60_000 > Date.now()) return;
    this.refreshing = true;
    try {
      const r = await this.request('GET', `/v1.0/m/token/${this.token.refresh_token}`);
      const res = r.result as { expireTime: number; uid: string; accessToken: string; refreshToken: string };
      this.session = {
        ...this.session,
        token: { t: r.t ?? Date.now(), expire_time: res.expireTime, uid: res.uid, access_token: res.accessToken, refresh_token: res.refreshToken },
      };
      this.onToken?.(this.session);
    } finally {
      this.refreshing = false;
    }
  }

  private async request(method: string, path: string, params?: Record<string, string>, body?: Record<string, unknown>): Promise<ApiResponse> {
    await this.refreshIfNeeded();

    const rid = randomUUID();
    const sid = '';
    const hashKey = createHash('md5').update(rid + this.token.refresh_token).digest('hex');
    const secret = createHmac('sha256', rid).update(hashKey).digest('hex').slice(0, 16);

    let queryEnc = '';
    let url = this.session.endpoint + path;
    if (params && Object.keys(params).length) {
      queryEnc = gcmEncrypt(JSON.stringify(params), secret);
      url += '?' + new URLSearchParams({ encdata: queryEnc }).toString();
    }
    let bodyEnc = '';
    let bodyJson: string | undefined;
    if (body && Object.keys(body).length) {
      bodyEnc = gcmEncrypt(JSON.stringify(body), secret);
      bodyJson = JSON.stringify({ encdata: bodyEnc });
    }

    const headers: Record<string, string> = {
      'X-appKey': CLIENT_ID,
      'X-requestId': rid,
      'X-sid': sid,
      'X-time': String(Date.now()),
    };
    if (this.token.access_token) headers['X-token'] = this.token.access_token;

    const signStr =
      ['X-appKey', 'X-requestId', 'X-sid', 'X-time', 'X-token']
        .filter((k) => headers[k])
        .map((k) => `${k}=${headers[k]}`)
        .join('||') + queryEnc + bodyEnc;
    headers['X-sign'] = createHmac('sha256', hashKey).update(signStr).digest('hex');
    if (bodyJson) headers['Content-Type'] = 'application/json';

    const res = await fetch(url, { method, headers, body: bodyJson });
    if (!res.ok) throw new CloudError(res.status, `HTTP ${res.status} en ${path}`);
    const json = (await res.json()) as ApiResponse;
    if (!json.success) throw new CloudError(json.code ?? '?', json.msg ?? `error en ${path}`);
    if (typeof json.result === 'string' && json.result) {
      const plain = gcmDecrypt(json.result, secret);
      try {
        json.result = JSON.parse(plain);
      } catch {
        json.result = plain;
      }
    }
    return json;
  }

  get(path: string, params?: Record<string, string>) {
    return this.request('GET', path, params);
  }

  post(path: string, body?: Record<string, unknown>) {
    return this.request('POST', path, undefined, body);
  }

  async listHomes(): Promise<{ id: string; name: string }[]> {
    const r = await this.get('/v1.0/m/life/users/homes');
    // La API de dispositivos espera el ownerId (grupo) como homeId, no el id de la casa.
    return ((r.result as { id: string | number; ownerId?: string | number; name: string }[]) ?? []).map((h) => ({
      id: String(h.ownerId ?? h.id),
      name: h.name,
    }));
  }

  async listHomeDevices(homeId: string): Promise<RawDevice[]> {
    const r = await this.get('/v1.0/m/life/ha/home/devices', { homeId });
    return (r.result as RawDevice[]) ?? [];
  }

  async deviceDpMap(devId: string): Promise<Record<string, string>> {
    const r = await this.get(`/v1.0/m/life/devices/${devId}/status`);
    const res = r.result as { dpStatusRelationDTOS?: { dpId: number; statusCode: string }[] };
    const map: Record<string, string> = {};
    for (const rel of res.dpStatusRelationDTOS ?? []) map[String(rel.dpId)] = rel.statusCode;
    return map;
  }

  async deviceFunctions(devId: string): Promise<DeviceConfig['functions']> {
    const r = await this.get(`/v1.1/m/life/${devId}/specifications`);
    const res = r.result as { functions?: { code: string; type: string; values: string }[]; status?: { code: string; type: string; values: string }[] };
    const out: DeviceConfig['functions'] = {};
    for (const f of [...(res.status ?? []), ...(res.functions ?? [])]) out[f.code] = { type: f.type, values: f.values };
    return out;
  }

  /** Trae todos los dispositivos de todas las casas con local_key y mapeo de DPs. */
  async fetchAllDevices(): Promise<DeviceConfig[]> {
    const out: DeviceConfig[] = [];
    for (const home of await this.listHomes()) {
      for (const d of await this.listHomeDevices(home.id)) {
        const [dps, functions] = await Promise.all([
          this.deviceDpMap(d.id).catch(() => ({})),
          this.deviceFunctions(d.id).catch(() => ({})),
        ]);
        out.push({
          id: d.id,
          name: d.name,
          key: d.local_key,
          version: '3.5',
          productId: d.product_id,
          productName: d.product_name,
          uuid: d.uuid,
          category: d.category,
          dps,
          functions,
        });
      }
    }
    return out;
  }
}

export type RawDevice = {
  id: string;
  name: string;
  local_key: string;
  category: string;
  product_id: string;
  product_name: string;
  uuid: string;
  online: boolean;
  ip: string;
  status?: { code: string; value: unknown }[];
};
