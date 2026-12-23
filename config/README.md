Acá van `devices.json` (ids + local keys + mapeo de DPs) y `session.json` (tokens de la API cloud).
Los dos se generan solos desde la pantalla de setup y quedan sólo en tu máquina: las local keys son secretos.
Todo lo que hay en esta carpeta está en `.gitignore`, salvo este README y `devices.example.json`.

`devices.example.json` muestra el formato con datos inventados. Para cargar las luces a mano, copialo como
`devices.json` y poné el id y la local key de cada una (`ip` es opcional: el server la
descubre; sin `version` se asume 3.5).

`party.json` y `daylight.json` guardan los ajustes de cada modo, y `modes.json` si luz natural quedó
activa (para retomarla cuando el server arranca). `schedules.json` tiene los horarios, con la última
vez que corrió cada uno (para no repetirlo si el server se reinicia).
