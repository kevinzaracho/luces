# luces

Control local (sin nube) de luces Tuya desde una web app propia.
Vite + React + Tailwind en el front; Rust (tokio + axum) en el back, con el protocolo local
de Tuya implementado a mano (sin `tuyapi`).

```
pnpm install
pnpm dev        # server en :3080 (cargo run) + vite en :5180  → http://localhost:5180
pnpm build && pnpm start   # front + binario release; todo servido desde :3080
pnpm scan       # lista los dispositivos Tuya que broadcastean en la LAN (pnpm scan 30: 30 s)
pnpm test       # tests del server (cargo test) y del front (vitest)
```

Hace falta Rust estable (`rustup`); el binario queda en `server/target/release/luces`.
El server en modo dev no se recarga solo al editar: cortar y volver a correr `pnpm dev`.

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
  (Con un ISP que usa CGNAT, abrir puertos ni siquiera es opción.)
- **Siempre corriendo:** `pnpm build && zsh deploy/install-launchagent.sh` instala un
  LaunchAgent que arranca el server con la sesión y lo relanza si muere
  (`--remove` para sacarlo). Log en `~/Library/Logs/luces.log`. Después de cambiar algo, el
  mismo comando lo recompila y lo reinicia.
  macOS sólo le da permiso de **red local** a un servicio con identidad propia, y lo recuerda
  por la firma de la app. Por eso el LaunchAgent corre `Luces.app` (`com.kevin.luces`, en
  `~/Library/Application Support/Luces/`): un lanzador mínimo (`deploy/launcher.c`) que se
  compila y firma una sola vez y arranca el server como proceso hijo. La primera vez macOS
  pregunta si "Luces" puede buscar dispositivos en la red local → Permitir; las recompilaciones
  del server no lo vuelven a pedir (sólo si cambia el lanzador). Sin ese permiso no llega a las luces.
  Ojo: si la Mac se duerme, el server se duerme con ella (los horarios pendientes se hacen al
  despertarse, hasta 15 min tarde).

## Funciones

- Prender/apagar, brillo, temperatura (2700 K–6500 K) y color (tono/saturación/brillo) por luz.
- "Todas las luces": encendido general, brillo general y escenas (Noche, Relax, Lectura, Día,
  Peli, Fiesta).
- **Transición** configurable (Ajustes): instantánea, suave, lenta, muy lenta. La hace esta app
  interpolando pasos hacia cada lámpara.
- **Modo fiesta** (chip "Fiesta" en "Todas"): loop en el server que cambia el tono de cada luz
  cada N ms (0,2 s–10 s) con saturación/brillo configurables. Colores al azar con salto mínimo
  entre uno y otro (10°–180°) o una paleta propia (en orden / mezclados); cada luz distinta o
  todas juntas; salto seco o fundido; al parar vuelve al estado anterior (también si se cierra
  el server en plena fiesta). Sigue corriendo aunque cierres la app; cualquier otro comando
  manual la corta. Config en `config/party.json`.
- **Luz natural**: las lámparas siguen al sol y al clima reales. Calcula la posición del sol
  (algoritmo NOAA), cuánta luz y de qué color deja pasar el cielo, y lo traduce a brillo y
  temperatura de color. Muestra el clima actual, el pronóstico por hora y por día, las horas
  del sol y una curva de cómo va a ser la luz en las próximas 24 h. Una luz que prendés (app,
  tecla o web) toma el color del cielo al instante, y el modo sigue activo aunque el server se
  reinicie. Ver `docs/LUZ-NATURAL.md`.
- **Horarios** (chip "Horarios" en "Todas"): prender o apagar luces solas a una hora fija o
  con el amanecer/atardecer (± hasta 2 h, se acomoda cada día), los días que quieras o una sola
  vez; todas o algunas. Al prender: como estaba, con luz natural o con una escena/brillo y
  temperatura a medida. Con **fundido**: el amanecer gradual arranca al mínimo y cálida y sube
  de a poco; el apagado gradual baja hasta apagarse y deja la luz con su brillo de siempre para
  la próxima. Si la tocás mientras funde, se queda como la dejaste. "Probar" hace ya lo que
  está en el editor. Los corre el server (hora de la Mac); si no andaba a esa hora, lo hace al
  volver si pasaron menos de 15 min, y si no lo avisa en la lista. Config en `config/schedules.json`.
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
"Ya tengo las local keys (manual)", o copiar `config/devices.example.json` como
`config/devices.json` y completarlo.

## API del server

| Método | Ruta | Qué hace |
|---|---|---|
| GET | `/api/status` | config, sesión cloud, descubiertos, estado de cada luz |
| GET | `/api/events` | SSE: `snapshot`, `state`, `discovery`, `party`, `daylight`, `schedules` |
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
| GET/POST | `/api/schedules` | horarios (con la próxima vez de cada uno) · crear uno |
| PATCH/DELETE | `/api/schedules/:id` | editar (re-arma: lo que ya tocaba no corre) · borrar |
| POST | `/api/schedules/try` | hace ya lo que diga el body (el editor, guardado o no) |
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
server/                 el back, en Rust (crate `luces`)
  src/main.rs           arranque del server y CLI (`luces scan`)
  src/api.rs            API HTTP + SSE + static de dist/ (axum)
  src/lights.rs         Light (conexión, reconexión con backoff, mapeo DP↔code, fundidos) + LightManager
  src/tuya/protocol.rs  paquetes 55AA/6699, cifrado, clave de sesión 3.4/3.5 (3.1–3.5)
  src/tuya/device.rs    la conexión TCP con un foco: handshake, heartbeat, set/query
  src/tuya/discovery.rs descubrimiento UDP (6666/6667/7000)
  src/tuya/cloud.rs     port de la API "sharing" de Smart Life (login QR + firma de requests)
  src/config.rs         config/*.json (mismo formato que escribía la versión en Node)
  src/weather.rs        Open-Meteo con caché y tolerancia a fallos
  src/daylight_mode.rs  el bucle de luz natural
  src/party.rs          el bucle de modo fiesta
  src/schedule.rs       horarios: cuándo toca (hora o sol), fundidos, convivencia con los modos
  src/clock.rs          hora local de la Mac (fecha de pared ↔ milisegundos)
  src/auto_mode.rs      un solo modo automático a la vez
  src/qr.rs             el QR del setup como PNG
  src/js.rs             semántica de JS donde importa (JSON, orden de DPs, saneo de entradas)
  src/model/            colour, solar (NOAA), cct (locus de Planck y de luz de día),
                        daylight (iluminancia, color del cielo, nubes, mapeo a la lámpara)
  tests/                el protocolo contra vectores de tuyapi (byte a byte)
src/
  App.tsx, components/{LampCard,MasterPanel,Header,SetupWizard,DaylightView,SchedulesSheet,…}.tsx,
  lib/{light,scenes,schedules,prefs,colour,cct}.ts
deploy/install-launchagent.sh   dejarlo corriendo siempre en la Mac
deploy/launcher.c       el lanzador fijo de Luces.app (para no perder el permiso de red local)
docs/INVESTIGACION.md   qué se probó, qué se descubrió, alternativas (BLE, APK, flasheo)
```

Los tests del server (`cargo test --manifest-path server/Cargo.toml`) cubren el modelo solar y
de luz natural contra tablas de referencia, el protocolo contra tuyapi, y la conexión, los
fundidos y la reconexión contra un foco simulado.

## Licencia

[MIT](LICENSE)
