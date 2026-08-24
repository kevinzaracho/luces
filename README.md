# luces

Control local (sin nube) de las 3 luces Tuya del depto desde una web app propia.
Vite + React + Tailwind en el front; Node 24 (TypeScript sin build) + `tuyapi` en el back.

```
pnpm install
pnpm dev        # server en :3080 + vite en :5180  → http://localhost:5180
pnpm build && pnpm start   # todo servido desde :3080 (para dejarlo corriendo)
pnpm scan       # lista los dispositivos Tuya que broadcastean en la LAN
```

## Cómo funciona

- Las luces son Tuya WiFi, protocolo **3.5**: hablan por TCP 6668 en la LAN con AES-GCM,
  usando una **local key** por dispositivo que asigna la nube Tuya al vincularlas.
- Sin la key no se puede ni leer el estado (el bulb corta el socket en el handshake).
- Con la key, todo es 100 % local: el server abre un socket persistente a cada luz,
  recibe los cambios en tiempo real y los empuja al front por SSE.
- Las IPs se descubren solas escuchando los broadcasts UDP (6666/6667/7000), así que
  no importa si el router les cambia la IP.

## Primer uso (una sola vez)

Hay que conseguir las local keys. La forma sin cuenta de developer es la misma que usa
Home Assistant: login por QR con la app Smart Life.

1. `pnpm dev` y abrir la web → aparece la pantalla de **Setup** con las luces encontradas.
2. En Smart Life: **Yo → ⚙️ → Cuenta y seguridad → Código de usuario**. Pegarlo en la web.
3. "Generar QR" → escanearlo con Smart Life (**Yo → ícono de escáner**) → aceptar.
4. La web polea hasta que la app confirma, baja de la nube ids + local keys + mapeo de DPs
   y los guarda en `config/devices.json` (gitignored). Listo, de ahí en más no toca la nube.

Alternativa: si ya tenés las keys (ej. de iot.tuya.com / `tinytuya wizard`), pegarlas en
"Ya tengo las local keys (manual)".

## API del server

| Método | Ruta | Qué hace |
|---|---|---|
| GET | `/api/status` | config, sesión cloud, descubiertos, estado de cada luz |
| GET | `/api/events` | SSE: `snapshot`, `state`, `discovery` |
| POST | `/api/devices/:id/set` | `{ values: { switch_led: true, bright_value_v2: 500 } }` |
| POST | `/api/all/set` | mismo body, a todas |
| POST | `/api/devices/:id/refresh` | re-lee los DPs |
| PATCH | `/api/devices/:id` | `{ name }` |
| POST | `/api/setup/qr` | `{ userCode }` → token + QR |
| GET | `/api/setup/poll?token&userCode` | polea el login; al confirmar baja las keys |
| POST | `/api/setup/sync` | re-baja dispositivos con la sesión guardada |
| POST | `/api/setup/manual` | `{ devices: [{ id, key, name }] }` |

Los `values` se expresan por *code* (`switch_led`, `work_mode`, `bright_value_v2`,
`temp_value_v2`, `colour_data_v2`) y el server los traduce a DP ids con el mapeo que bajó
de la nube (o los defaults de lámpara si la config fue manual).

## Estructura

```
server/
  index.ts       API HTTP + SSE + static de dist/
  lights.ts      Light (tuyapi, reconexión, mapeo DP↔code) + LightManager
  discovery.ts   descubrimiento UDP (formatos 55AA y 6699)
  tuya-cloud.ts  port de la API "sharing" de Smart Life (login QR + firma de requests)
  config.ts      config/devices.json y config/session.json
  scan.ts        CLI: pnpm scan
src/
  App.tsx, components/{LightCard,MasterBar,Setup}.tsx, lib/light.ts (rangos, color HSV↔hex)
docs/INVESTIGACION.md   qué se probó, qué se descubrió, alternativas (BLE, APK, flasheo)
```
