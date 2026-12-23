# Investigación: controlar las luces Tuya sin la app

Fecha: 2026-08-24. Red: WiFi de 2.4 GHz, 192.168.1.0/24.

## Lo que hay en la red

Escaneo UDP (`tinytuya scan` y luego `pnpm scan`, implementación propia; hoy en Rust):

(Los ids y las MAC de esta tabla son inventados.)

| IP | Device ID | MAC | Versión | Producto |
|---|---|---|---|---|
| 192.168.1.5 | `bf0123456789abcdefghil` | bc:35:1e:00:00:01 | 3.5 | `keytfesxxsqewnqy` |
| 192.168.1.9 | `bf0123456789abcdefghij` | bc:35:1e:00:00:02 | 3.5 | `keytfesxxsqewnqy` |
| 192.168.1.10 | `bf0123456789abcdefghik` | bc:35:1e:00:00:03 | 3.5 | `keytfesxxsqewnqy` |

- OUI `bc:35:1e` = Tuya Smart Inc. Las tres son el mismo producto (mismo `productKey`).
- Broadcastean cada ~5–15 s en el puerto UDP **7000** con el formato `6699`
  (AES-128-GCM, key = md5("yGAdlopoPVldABfn"), AAD = header). Responden más rápido si
  alguien manda el broadcast "from app" a 7000 (eso hace `server/src/tuya/discovery.rs` cada 6 s).
- Protocolo **3.5**: el más nuevo. Control por TCP 6668 con negociación de session key
  (msg 0x03/0x04/0x05) + AES-GCM. Todo derivado de la **local key** (16 chars).

## Por qué hace falta la local key

- La key la genera la nube Tuya cuando el dispositivo se vincula y se la manda al bulb y a la app.
- No viaja por la LAN en claro: el handshake 3.5 sólo intercambia nonces cifrados con ella.
- Probado con key falsa contra 192.168.1.5: el bulb acepta el TCP, recibe el msg 0x03 y
  **cierra el socket a los 0,5 s**. `tuyapi.connect()` no rechazaba ni emitía nada en ese caso
  (por eso había un timeout propio de 8 s). La implementación en Rust detecta el corte y falla
  en el acto (`server/src/tuya/device.rs`).

## Formas de conseguir la key (de menos a más fricción)

1. **API "sharing" de Smart Life por QR** (lo que implementa este proyecto). Es lo que usa
   la integración oficial de Home Assistant desde 2024: `apigw.iotbing.com`
   `/v1.0/m/life/home-assistant/qrcode/tokens` con `clientid=HA_3y9q4ak7g4ephrvke` y el
   *user code* de la app → QR `tuyaSmart--qrLogin?token=…` → la app lo escanea y devuelve
   `access_token/refresh_token/endpoint/terminal_id`. Con eso, `/v1.0/m/life/ha/home/devices`
   devuelve cada dispositivo **con `local_key`**, y `/v1.0/m/life/devices/{id}/status` el
   mapeo `dpId → code` (`dpStatusRelationDTOS`). Requests firmadas con
   HMAC-SHA256(md5(rid+refresh_token)) y query/body cifrados AES-128-GCM
   (port en `server/src/tuya/cloud.rs`, sacado de `tuya-device-sharing-sdk`).
   No requiere cuenta de developer ni "cloud project".
2. **Tuya IoT Platform** (iot.tuya.com): cuenta developer, cloud project, linkear la app
   por QR, y `python -m tinytuya wizard` con API key/secret. Trial gratis pero expira y
   hay que renovar. Más pasos que (1).
3. **Sacarla del teléfono**: en Android rooteado está en la DB/prefs del app (cifrado);
   con Frida o mitmproxy se ve en la respuesta del API de lista de dispositivos.
   iOS: backup sin cifrar de la app, a veces aparece en su sqlite. Mucho más trabajo.
4. **Evitar la nube del todo**: `tuya-cloudcutter` (fake cloud que asigna una key conocida)
   o flashear OpenBeken/Tasmota. Necesita Linux con WiFi en modo AP y depende del
   chip/firmware; para bulbs 3.5 nuevos probablemente no funcione. Riesgo de brickear.

## Bluetooth

Los bulbs Tuya "WiFi+BLE" anuncian por BLE (se usa para el emparejamiento sin WiFi).
El protocolo Tuya BLE (`tuya-ble`, integración `ha-tuya-ble`) también necesita credenciales
de la nube: `uuid`, `device_id` y `local_key` (la "login key" es md5 de los primeros 6 bytes
de la local key). O sea BLE no evita el paso de conseguir la key; sólo sirve como transporte
alternativo si no hay WiFi. No lo implementé: con WiFi local es más simple y confiable.
Nota: la Mac puede hacer BLE con `noble`/`bleak`, pero hay que darle permiso de Bluetooth
a la terminal.

## Ingeniería inversa del APK

Ver `docs/APK.md` (Smart Life v7.10.6, `com.tuya.smartlife`).
Conclusión corta: el app baja la local key del API de Tuya al listar dispositivos y la
guarda cifrada en su storage; en la LAN usa exactamente el protocolo 3.x documentado por
la comunidad (`tuyapi`, `tinytuya`). No hay un atajo local: la key sale de la nube sí o sí.

## Lo que quedó hecho

- `pnpm scan`: descubrimiento de los 3 bulbs (formato 6699 verificado).
- Server con conexión persistente a cada luz, reconexión, mapeo DP↔code, SSE.
- Web con setup por QR, dashboard con toggle/brillo/temperatura/color y control "todas".
- Keys obtenidas por QR el 2026-08-24; las 3 conectan por 3.5 y responden a set en local. Producto real: `wvpy9j8l5tl6wori`
  (categoría `dj` = lámpara), DPs 20–34 + 210.
- Gotcha del API sharing: `/v1.0/m/life/ha/home/devices` espera el `ownerId` de la casa como
  `homeId`, no el `id` (si no: "permission deny 1106"). El poll del QR devuelve
  "Login failed, please scan and try again!" mientras el QR no fue escaneado: es el estado pendiente.
