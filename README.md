# luces

Control local (sin nube) de las 3 luces Tuya del depto desde una web app propia.
Vite + React + Tailwind en el front; Node 24 (TypeScript sin build) + `tuyapi` en el back.

```
pnpm install
pnpm dev        # server en :3080 + vite en :5180  → http://localhost:5180
pnpm build && pnpm start   # todo servido desde :3080 (para dejarlo corriendo)
pnpm scan       # lista los dispositivos Tuya que broadcastean en la LAN
pnpm test       # tests del modelo solar y de luz natural
```

## Cómo funciona (todo local)

- Las luces son Tuya WiFi, protocolo **3.5**: hablan por TCP 6668 en la LAN con AES-GCM,
  usando una **local key** por dispositivo que asigna la nube Tuya al vincularlas.
- Con la key, todo pasa en tu red: el server abre un socket persistente a cada luz, recibe
  los cambios en tiempo real (también los que hace Smart Life o Google Home) y los empuja
  al front por SSE. Ningún toque tuyo sale a internet.
- Las IPs se descubren solas escuchando los broadcasts UDP (6666/6667/7000).
- Cada bulb acepta **una sola conexión local** a la vez: si la app Smart Life en el mismo
  WiFi se conecta en local, puede patear al server unos segundos (reconecta solo).
- Smart Life y Google Home siguen funcionando igual: el bulb mantiene su conexión propia a
  la nube (MQTT). Esta app no desvincula nada; conviven.

## Desde el celu, desde afuera, siempre prendido

- **Mismo WiFi:** abrí `http://<ip-de-la-mac>:3080` (la ves en Ajustes → "Desde el celu") y
  agregala a la pantalla de inicio: es PWA, queda como app.
- **Desde afuera:** una VPN a casa. Lo más simple es [Tailscale](https://tailscale.com):
  se instala en la Mac y en el celu, y abrís `http://<nombre-de-la-mac>:3080` desde cualquier
  lado como si estuvieras en casa. Cero puertos abiertos en el router, cero exposición pública.
  (El router del ISP está detrás de CGNAT, así que port-forwarding no es opción igual.)
- **Siempre corriendo:** `pnpm build && zsh deploy/install-launchagent.sh` instala un
  LaunchAgent que arranca el server con la sesión y lo relanza si muere
  (`--remove` para sacarlo). Log en `~/Library/Logs/luces.log`.

## Funciones

- Prender/apagar, brillo, temperatura (2700 K–6500 K) y color (tono/saturación/brillo) por luz.
- "Todas las luces": encendido general, brillo general y escenas (Noche, Relax, Lectura, Día,
  Peli, Fiesta).
- **Transición** configurable (Ajustes): instantánea, suave, lenta, muy lenta. La hace esta app
  interpolando pasos hacia cada lámpara.
- **Modo fiesta** (chip "Fiesta" en "Todas"): loop en el server que cambia el tono de cada luz
  cada N ms (0,2 s–10 s) con saturación/brillo configurables. Colores al azar con salto mínimo
  entre uno y otro (10°–180°) o una paleta propia (en orden / mezclados); cada luz distinta o
  todas juntas; salto seco o fundido; al parar vuelve al estado anterior. Sigue corriendo
  aunque cierres la app; cualquier otro comando manual la corta. Config en `config/party.json`.
- **Luz natural**: las lámparas siguen al sol y al clima reales. Calcula la posición del sol
  (algoritmo NOAA), cuánta luz y de qué color deja pasar el cielo, y lo traduce a brillo y
  temperatura de color. Muestra el clima actual, el pronóstico por hora y por día, las horas
  del sol y una curva de cómo va a ser la luz en las próximas 24 h. Ver `docs/LUZ-NATURAL.md`.
- Por luz (⋯): renombrar, **temporizador** (apagar/prender sola en 15 min…3 h; lo cuenta el
  bulb), **no molestar** (tras un corte de luz se queda apagada), datos del dispositivo.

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
| POST | `/api/devices/:id/set` | `{ values: { switch_led: true, bright_value_v2: 500 }, transitionMs?: 400 }` |
| POST | `/api/all/set` | mismo body, a todas |
| POST | `/api/devices/:id/refresh` | re-lee los DPs |
| PATCH | `/api/devices/:id` | `{ name }` |
| GET/PATCH | `/api/party` | estado y config del modo fiesta |
| GET/PATCH | `/api/daylight` | estado y config de luz natural |
| POST | `/api/daylight/start` · `/stop` | prender/apagar el modo |
| GET | `/api/daylight/preview?step=15` | curva de las próximas 24 h |
| POST | `/api/daylight/weather/refresh` | fuerza una consulta del clima |
| GET | `/api/places?q=` | buscar una ciudad |
| POST | `/api/party/start` · `/api/party/stop` | `{ config? }` · `{ restore? }` |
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
  weather.ts     Open-Meteo con caché y tolerancia a fallos
  daylight-mode.ts  el bucle de luz natural
  party.ts       el bucle de modo fiesta
  auto-mode.ts   un solo modo automático a la vez
shared/
  colour.ts      HSV ↔ hex ↔ formato Tuya, interpolación (lo usan server y front)
  solar.ts       posición del sol, orto/ocaso y crepúsculos (NOAA)
  cct.ts         temperatura de color → color (locus de Planck y de luz de día)
  daylight.ts    modelo de luz natural: iluminancia, color del cielo, nubes, mapeo a la lámpara
  __tests__/     87 tests, incluida la validación contra tablas de referencia
src/
  App.tsx, components/{LampCard,MasterPanel,Header,SetupWizard,ui}.tsx,
  lib/{light,scenes,prefs}.ts
deploy/install-launchagent.sh   dejarlo corriendo siempre en la Mac
docs/INVESTIGACION.md   qué se probó, qué se descubrió, alternativas (BLE, APK, flasheo)
```
