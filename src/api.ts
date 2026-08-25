import type { Found, LightSnapshot, Status } from './types.ts';

async function req<T>(url: string, init?: RequestInit): Promise<T> {
  const res = await fetch(url, { headers: { 'Content-Type': 'application/json' }, ...init });
  const json = await res.json().catch(() => ({}));
  if (!res.ok) throw new Error((json as { error?: string }).error ?? `HTTP ${res.status}`);
  return json as T;
}

export const api = {
  status: () => req<Status>('/api/status'),
  set: (id: string, values: Record<string, unknown>) =>
    req<LightSnapshot>(`/api/devices/${id}/set`, { method: 'POST', body: JSON.stringify({ values }) }),
  setAll: (values: Record<string, unknown>) =>
    req<{ ok: number; total: number }>('/api/all/set', { method: 'POST', body: JSON.stringify({ values }) }),
  rename: (id: string, name: string) => req(`/api/devices/${id}`, { method: 'PATCH', body: JSON.stringify({ name }) }),
  setupQr: (userCode: string) =>
    req<{ token: string; text: string; qrDataUrl: string }>('/api/setup/qr', { method: 'POST', body: JSON.stringify({ userCode }) }),
  setupPoll: (token: string, userCode: string) =>
    req<{ status: 'pending' | 'ok'; msg?: string; syncError?: string; devices?: { id: string; name: string; hasKey: boolean }[] }>(
      `/api/setup/poll?token=${encodeURIComponent(token)}&userCode=${encodeURIComponent(userCode)}`,
    ),
  setupSync: () => req<{ devices: { id: string; name: string; hasKey: boolean }[] }>('/api/setup/sync', { method: 'POST' }),
  setupManual: (devices: { id: string; key: string; name?: string }[]) =>
    req<{ devices: { id: string; name: string; hasKey: boolean }[] }>('/api/setup/manual', { method: 'POST', body: JSON.stringify({ devices }) }),
};

export function subscribe(handlers: {
  snapshot: (list: LightSnapshot[]) => void;
  state: (snap: LightSnapshot) => void;
  discovery?: (found: Found[]) => void;
}): () => void {
  const es = new EventSource('/api/events');
  es.addEventListener('snapshot', (e) => handlers.snapshot(JSON.parse((e as MessageEvent).data)));
  es.addEventListener('state', (e) => handlers.state(JSON.parse((e as MessageEvent).data)));
  es.addEventListener('discovery', (e) => handlers.discovery?.(JSON.parse((e as MessageEvent).data)));
  return () => es.close();
}
