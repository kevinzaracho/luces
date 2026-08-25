import express, { type Request, type Response } from 'express';
import { existsSync } from 'node:fs';
import { networkInterfaces } from 'node:os';
import { join } from 'node:path';
import QRCode from 'qrcode';
import { DIST_DIR, devicesStore, sessionStore, type DeviceConfig } from './config.ts';
import { CloudApi, CloudError, pollLogin, requestQrToken, sessionFromLogin } from './tuya-cloud.ts';
import { LightManager } from './lights.ts';
import { Party } from './party.ts';
import { AutoModes } from './auto-mode.ts';
import { Daylight } from './daylight-mode.ts';
import { WEATHER_ATTRIBUTION, searchPlaces } from './weather.ts';

const PORT = Number(process.env.PORT ?? 3080);

const POWER_CODES = new Set(['switch_led', 'switch', 'led_switch', 'switch_1']);

/** ¿El comando es sólo prender/apagar? */
function onlyPower(values: Record<string, unknown>): boolean {
  const keys = Object.keys(values);
  return keys.length > 0 && keys.every((k) => POWER_CODES.has(k));
}

function lanIps(): string[] {
  return Object.values(networkInterfaces())
    .flatMap((l) => l ?? [])
    .filter((ni) => ni.family === 'IPv4' && !ni.internal)
    .map((ni) => ni.address);
}
const app = express();
app.use(express.json());

const manager = new LightManager(devicesStore.load());
manager.on('log', (m: string) => console.log(`[luces] ${m}`));
// Última IP conocida como respaldo si en alguna red no llegan los broadcasts UDP.
manager.on('ip-change', (id: string, ip: string) => {
  const list = devicesStore.load();
  const d = list.find((x) => x.id === id);
  if (d && d.ip !== ip) {
    d.ip = ip;
    devicesStore.save(list);
  }
});
manager.start();
const autoModes = new AutoModes();
const party = autoModes.register(new Party(manager));
party.on('log', (m: string) => console.log(`[luces] ${m}`));
party.on('change', () => broadcast('party', party.status()));

const daylight = autoModes.register(new Daylight(manager));
daylight.on('log', (m: string) => console.log(`[luces] ${m}`));
daylight.on('change', () => broadcast('daylight', daylight.status()));
void daylight.refreshWeather();

// ---- SSE ----
const clients = new Set<Response>();
function broadcast(event: string, data: unknown) {
  const msg = `event: ${event}\ndata: ${JSON.stringify(data)}\n\n`;
  for (const c of clients) c.write(msg);
}
manager.on('state', (snap) => broadcast('state', snap));
manager.on('discovery', () => broadcast('discovery', [...manager.discovery.found.values()]));

app.get('/api/events', (req: Request, res: Response) => {
  res.set({ 'Content-Type': 'text/event-stream', 'Cache-Control': 'no-cache', Connection: 'keep-alive' });
  res.flushHeaders();
  res.write(`event: snapshot\ndata: ${JSON.stringify(manager.snapshots())}\n\n`);
  res.write(`event: party\ndata: ${JSON.stringify(party.status())}\n\n`);
  res.write(`event: daylight\ndata: ${JSON.stringify(daylight.status())}\n\n`);
  clients.add(res);
  const ping = setInterval(() => res.write(': ping\n\n'), 25_000);
  req.on('close', () => {
    clearInterval(ping);
    clients.delete(res);
  });
});

// ---- estado / control ----
app.get('/api/status', (_req, res) => {
  res.json({
    configured: manager.snapshots().some((s) => s.hasKey),
    session: Boolean(sessionStore.load()),
    hostIps: lanIps(),
    port: PORT,
    party: party.status(),
    daylight: daylight.status(),
    weatherAttribution: WEATHER_ATTRIBUTION,
    discovered: [...manager.discovery.found.values()],
    devices: manager.snapshots(),
  });
});

app.get('/api/devices', (_req, res) => res.json(manager.snapshots()));

app.post('/api/devices/:id/set', async (req, res) => {
  const light = manager.lights.get(req.params.id);
  if (!light) return res.status(404).json({ error: 'no existe' });
  try {
    const values = (req.body?.values ?? {}) as Record<string, unknown>;
    // Prender o apagar no cancela un modo automático: seguís queriendo que se ajuste sola.
    // Tocar color, brillo o temperatura sí es tomar el control.
    if (!onlyPower(values)) await autoModes.stopOthers(undefined, false);
    await light.set(values, Number(req.body?.transitionMs ?? 0));
    res.json(light.snapshot());
  } catch (e) {
    res.status(500).json({ error: (e as Error).message });
  }
});

app.post('/api/devices/:id/refresh', async (req, res) => {
  const light = manager.lights.get(req.params.id);
  if (!light) return res.status(404).json({ error: 'no existe' });
  try {
    await light.refresh();
    res.json(light.snapshot());
  } catch (e) {
    res.status(500).json({ error: (e as Error).message });
  }
});

app.post('/api/all/set', async (req, res) => {
  const values = req.body?.values ?? {};
  const transitionMs = Number(req.body?.transitionMs ?? 0);
  if (!onlyPower(values)) await autoModes.stopOthers(undefined, false);
  const results = await Promise.allSettled([...manager.lights.values()].map((l) => l.set(values, transitionMs)));
  res.json({ ok: results.filter((r) => r.status === 'fulfilled').length, total: results.length });
});

// ---- modo fiesta ----
app.get('/api/party', (_req, res) => res.json(party.status()));
app.post('/api/party/start', async (req, res) => {
  await autoModes.stopOthers(party, false);
  party.start(req.body?.config);
  res.json(party.status());
});
app.post('/api/party/stop', async (req, res) => {
  await party.stop(req.body?.restore);
  res.json(party.status());
});
app.patch('/api/party', (req, res) => {
  party.update(req.body ?? {});
  res.json(party.status());
});

// ---- luz natural ----
app.get('/api/daylight', (_req, res) => res.json(daylight.status()));
app.get('/api/daylight/preview', (req, res) => {
  const step = Math.min(60, Math.max(5, Number(req.query.step ?? 15)));
  res.json({ points: daylight.preview(step), attribution: WEATHER_ATTRIBUTION });
});
app.post('/api/daylight/start', async (req, res) => {
  await autoModes.stopOthers(daylight, false);
  daylight.start(req.body?.config);
  res.json(daylight.status());
});
app.post('/api/daylight/stop', (_req, res) => {
  daylight.stop();
  res.json(daylight.status());
});
app.patch('/api/daylight', (req, res) => {
  daylight.update(req.body ?? {});
  res.json(daylight.status());
});
app.post('/api/daylight/weather/refresh', async (_req, res) => {
  await daylight.refreshWeather(true);
  res.json(daylight.status());
});
app.get('/api/places', async (req, res) => {
  try {
    res.json({ results: await searchPlaces(String(req.query.q ?? '')) });
  } catch (e) {
    res.status(502).json({ error: (e as Error).message });
  }
});

// ---- setup por QR (Smart Life) ----
app.post('/api/setup/qr', async (req, res) => {
  const userCode = String(req.body?.userCode ?? '').trim();
  if (!userCode) return res.status(400).json({ error: 'falta userCode' });
  try {
    const token = await requestQrToken(userCode);
    const text = `tuyaSmart--qrLogin?token=${token}`;
    const qrDataUrl = await QRCode.toDataURL(text, { width: 320, margin: 1 });
    res.json({ token, text, qrDataUrl });
  } catch (e) {
    res.status(400).json({ error: (e as Error).message, code: (e as CloudError).code });
  }
});

async function syncFromCloud(): Promise<DeviceConfig[]> {
  const session = sessionStore.load();
  if (!session) throw new Error('sin sesión cloud');
  const api = new CloudApi(session, (s) => sessionStore.save(s));
  const fresh = await api.fetchAllDevices();
  const current = new Map(devicesStore.load().map((d) => [d.id, d]));
  const merged = fresh.map((d) => ({ ...d, ip: current.get(d.id)?.ip, name: current.get(d.id)?.name ?? d.name }));
  devicesStore.save(merged);
  manager.load(merged);
  return merged;
}

app.get('/api/setup/poll', async (req, res) => {
  const token = String(req.query.token ?? '');
  const userCode = String(req.query.userCode ?? '');
  if (!token || !userCode) return res.status(400).json({ error: 'faltan token/userCode' });
  try {
    const r = await pollLogin(token, userCode);
    if (!r.ok) return res.json({ status: 'pending', code: r.code, msg: r.msg });
    sessionStore.save(sessionFromLogin(userCode, r.result));
    try {
      const devices = await syncFromCloud();
      res.json({ status: 'ok', devices: devices.map((d) => ({ id: d.id, name: d.name, hasKey: Boolean(d.key) })) });
    } catch (e) {
      res.json({ status: 'ok', devices: [], syncError: (e as Error).message });
    }
  } catch (e) {
    res.status(500).json({ error: (e as Error).message });
  }
});

app.post('/api/setup/sync', async (_req, res) => {
  try {
    const devices = await syncFromCloud();
    res.json({ devices: devices.map((d) => ({ id: d.id, name: d.name, hasKey: Boolean(d.key) })) });
  } catch (e) {
    res.status(500).json({ error: (e as Error).message });
  }
});

app.post('/api/setup/manual', (req, res) => {
  const list = (req.body?.devices ?? []) as { id: string; key: string; name?: string; version?: string }[];
  if (!Array.isArray(list) || !list.length) return res.status(400).json({ error: 'devices vacío' });
  const current = new Map(devicesStore.load().map((d) => [d.id, d]));
  for (const d of list) {
    const prev = current.get(d.id);
    current.set(d.id, {
      id: d.id,
      key: d.key,
      name: d.name ?? prev?.name ?? d.id,
      version: d.version ?? prev?.version ?? manager.discovery.found.get(d.id)?.version ?? '3.5',
      ip: prev?.ip,
      dps: prev?.dps ?? {},
      functions: prev?.functions ?? {},
    });
  }
  const merged = [...current.values()];
  devicesStore.save(merged);
  manager.load(merged);
  res.json({ devices: merged.map((d) => ({ id: d.id, name: d.name, hasKey: Boolean(d.key) })) });
});

app.patch('/api/devices/:id', (req, res) => {
  const list = devicesStore.load();
  const d = list.find((x) => x.id === req.params.id);
  if (!d) return res.status(404).json({ error: 'no existe' });
  if (typeof req.body?.name === 'string') d.name = req.body.name;
  devicesStore.save(list);
  const light = manager.lights.get(d.id);
  if (light) {
    light.cfg.name = d.name;
    light.emit('change');
  }
  res.json({ ok: true });
});

// ---- frontend buildeado ----
if (existsSync(DIST_DIR)) {
  app.use(express.static(DIST_DIR));
  app.get('/{*splat}', (_req, res) => res.sendFile(join(DIST_DIR, 'index.html')));
}

app.listen(PORT, () => console.log(`[luces] server en http://localhost:${PORT}`));
