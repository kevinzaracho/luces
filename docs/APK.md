# Smart Life APK — ingeniería inversa (estática)

App: `com.tuya.smartlife` **v7.10.6** (versionCode 852), bajada de apkcombo el 2026-08-24.
Bundle `.apks` de 219 MB → base 181 MB + split `armeabi_v7a` 38 MB (solo ARM 32-bit).
Decompilado con jadx 1.5.6: 77.309 archivos .java (594 MB).
Herramientas instaladas con brew: `jadx`, `apktool`, OpenJDK 26.

El SDK está rebrandeado a **`com.thingclips`** (33.870 archivos); `com.tuya` casi no existe.
Libs nativas relevantes: `libnetwork-android.so` (protocolo LAN), `libthing_security*.so`,
`libthingmmkv.so`, `libthingnetsec.so` (firma de requests), `libBleLib.so`, `libThingSmartLink.so`,
`libcrypto.1.1.so`.

## De dónde sale la local key

- Campo en el wire: `localKey` (fastjson). Bean: `interior/device/bean/DeviceRespBean.java`.
- API dedicada: **`thing.m.device.key.get` v1.0** (`gwId` + `nodeIds`) → `List<LocalKeyBean>`
  (`sdk/device/dbbpbbb.java`).
- Camino normal: **`m.life.my.group.device.list` v2.2** (alias legacy `thing.m.my.group.device.list`)
  dentro de `thing.m.api.batch.invoke` (`sdk/home/oo000o.java`): cada dispositivo viene con
  `localKey` inline. Un solo dispositivo: `thing.m.device.get` v4.1. Se crea al vincular:
  `thing.m.device.list.token` v5.0.

Conclusión: la key **siempre viene de la nube**; el app no la deriva localmente.

## Dónde la guarda

- No hay tabla SQLite. Cache en memoria (`DevListCacheManager`) + persistencia en **MMKV**:
  key `s_home_data_devlist<homeId>` dentro del map `preferences_global_key<uid>`, archivo
  `/data/data/com.tuya.smartlife/files/thingmmkv/preferences_global_key<uid>`.
- El valor es un JSON de `DeviceRespBean[]` en texto plano (localKey adentro). Lo único cifrado
  es el contenedor MMKV: AES-128-CFB con una cryptKey aleatoria generada en el teléfono
  (`SecuredStore.securityUserKey = md5AsBase64(mapId + UUID.random())`), protegida con Android
  Keystore. Sin root no se puede leer; con root se necesitan el archivo y `GLOBAL_SECURITY_KEY`.

## Protocolo LAN (la cripto está en nativo)

- Puertos (`sdk/hardware/qqdqqpd.java`): 6666 UDP discovery 3.1 en claro; 6667 UDP discovery
  cifrado 3.3+; **6668 TCP control**; 6669 UDP 3.5/GCM; **7000** broadcast app→device.
- Versiones (`smart/android/device/ThingNetworkInterface.java`): 3.2/3.3 AES-ECB con la localKey;
  3.4 handshake de session key (`connectDeviceWithKey` + `LanHandShakeCallback`);
  **3.5/3.5.1 AES-GCM** (`encryptGcmData`/`gcmDecryptData`). En `libnetwork-android.so` hay
  strings de `UdpSession::buildPacket`, "AES-GCM ciphertext" y hasta `encryptChaCha20`.
- La UDP key `yGAdlopoPVldABfn` no aparece en Java: está en el .so (JNI
  `ThingNetworkApi.parseAesData(bytes, localKey)`).
- Coincide 1:1 con lo que implementan `tuyapi` / `tinytuya` (y `server/src/tuya/discovery.rs`).

## BLE

- `loginKey = localKey[0:6]`, `loginKeyComplete = localKey` (`sdk/ble/core/protocol/entity/ConnectParam.java`).
- `secretKey4 = MD5(loginKey)`, `secretKey5 = MD5(AES(loginKey, srand))`; session key final en
  nativo `BLEJniLib.madeSessionKey(srand‖loginKey)` (`libBleLib.so`). Cifrado AES/ECB/NoPadding,
  MD5 como KDF. El advertising se descifra con AES-CCM y `MD5(localKey)`.
  Dispositivos "P4" nuevos usan ECDH + HmacMD5.
- O sea: BLE también depende de la local key. No evita la nube.

## Conclusión práctica

Para un hobbista con sus propios dispositivos, la key se consigue de la nube: por el login QR
de la API sharing (lo que hace este proyecto, cero cuentas extra) o con el IoT Platform +
`tinytuya wizard`. Root + MMKV o mitmproxy + Frida (hay TLS pinning y firma de requests en
`libthingnetsec.so`) son mucho más trabajo para el mismo resultado. Un RE completo del framing
LAN/BLE requeriría Ghidra/IDA sobre `libnetwork-android.so` y `libBleLib.so`.
