import type {
  DaylightConfig, DaylightStatus, Found, LightSnapshot, PartyConfig, PartyStatus, Place, PreviewPoint, ScheduleDraft, SchedulesStatus, SetupDevice, Status,
} from './types.ts';

async function req<T>(url: string, init?: RequestInit): Promise<T> {
  const res = await fetch(url, { headers: { 'Content-Type': 'application/json' }, ...init });
  const json = await res.json().catch(() => ({}));
  if (!res.ok) throw new Error((json as { error?: string }).error ?? `HTTP ${res.status}`);
  return json as T;
}

export const api = {
  status: () => req<Status>('/api/status'),
  set: (id: string, values: Record<string, unknown>, transitionMs = 0) =>
    req<LightSnapshot>(`/api/devices/${id}/set`, { method: 'POST', body: JSON.stringify({ values, transitionMs }) }),
  setAll: (values: Record<string, unknown>, transitionMs = 0) =>
    req<{ ok: number; total: number }>('/api/all/set', { method: 'POST', body: JSON.stringify({ values, transitionMs }) }),
  party: () => req<PartyStatus>('/api/party'),
  partyStart: (config?: Partial<PartyConfig>) => req<PartyStatus>('/api/party/start', { method: 'POST', body: JSON.stringify({ config }) }),
  partyStop: (restore?: boolean) => req<PartyStatus>('/api/party/stop', { method: 'POST', body: JSON.stringify({ restore }) }),
  partyUpdate: (patch: Partial<PartyConfig>) => req<PartyStatus>('/api/party', { method: 'PATCH', body: JSON.stringify(patch) }),
  daylight: () => req<DaylightStatus>('/api/daylight'),
  daylightStart: (config?: Partial<DaylightConfig>) => req<DaylightStatus>('/api/daylight/start', { method: 'POST', body: JSON.stringify({ config }) }),
  daylightStop: () => req<DaylightStatus>('/api/daylight/stop', { method: 'POST' }),
  daylightUpdate: (patch: Partial<DaylightConfig>) => req<DaylightStatus>('/api/daylight', { method: 'PATCH', body: JSON.stringify(patch) }),
  daylightPreview: (step = 15) => req<{ points: PreviewPoint[]; attribution: { text: string; url: string } }>(`/api/daylight/preview?step=${step}`),
  refreshWeather: () => req<DaylightStatus>('/api/daylight/weather/refresh', { method: 'POST' }),
  places: (q: string) => req<{ results: Place[] }>(`/api/places?q=${encodeURIComponent(q)}`),
  schedules: () => req<SchedulesStatus>('/api/schedules'),
  scheduleCreate: (draft: ScheduleDraft) => req<SchedulesStatus>('/api/schedules', { method: 'POST', body: JSON.stringify(draft) }),
  scheduleUpdate: (id: string, patch: Partial<ScheduleDraft>) =>
    req<SchedulesStatus>(`/api/schedules/${id}`, { method: 'PATCH', body: JSON.stringify(patch) }),
  scheduleDelete: (id: string) => req<SchedulesStatus>(`/api/schedules/${id}`, { method: 'DELETE' }),
  scheduleTry: (draft: ScheduleDraft) => req<{ ok: boolean; note: string }>('/api/schedules/try', { method: 'POST', body: JSON.stringify(draft) }),
  rename: (id: string, name: string) => req(`/api/devices/${id}`, { method: 'PATCH', body: JSON.stringify({ name }) }),
  setupQr: (userCode: string) =>
    req<{ token: string; text: string; qrDataUrl: string }>('/api/setup/qr', { method: 'POST', body: JSON.stringify({ userCode }) }),
  setupPoll: (token: string, userCode: string) =>
    req<{ status: 'pending' | 'ok'; msg?: string; syncError?: string; devices?: SetupDevice[] }>(
      `/api/setup/poll?token=${encodeURIComponent(token)}&userCode=${encodeURIComponent(userCode)}`,
    ),
  setupSync: () => req<{ devices: SetupDevice[] }>('/api/setup/sync', { method: 'POST' }),
  setupManual: (devices: { id: string; key: string; name?: string }[]) =>
    req<{ devices: SetupDevice[] }>('/api/setup/manual', { method: 'POST', body: JSON.stringify({ devices }) }),
};

export function subscribe(handlers: {
  snapshot: (list: LightSnapshot[]) => void;
  state: (snap: LightSnapshot) => void;
  discovery?: (found: Found[]) => void;
  party?: (p: PartyStatus) => void;
  daylight?: (d: DaylightStatus) => void;
  schedules?: (s: SchedulesStatus) => void;
}): () => void {
  const es = new EventSource('/api/events');
  es.addEventListener('snapshot', (e) => handlers.snapshot(JSON.parse((e as MessageEvent).data)));
  es.addEventListener('state', (e) => handlers.state(JSON.parse((e as MessageEvent).data)));
  es.addEventListener('discovery', (e) => handlers.discovery?.(JSON.parse((e as MessageEvent).data)));
  es.addEventListener('party', (e) => handlers.party?.(JSON.parse((e as MessageEvent).data)));
  es.addEventListener('daylight', (e) => handlers.daylight?.(JSON.parse((e as MessageEvent).data)));
  es.addEventListener('schedules', (e) => handlers.schedules?.(JSON.parse((e as MessageEvent).data)));
  return () => es.close();
}
