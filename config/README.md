Acá van `devices.json` (ids + local keys + mapeo de DPs) y `session.json` (tokens de la API cloud).
Los dos se generan solos desde la pantalla de setup y están en `.gitignore`: las local keys son secretos.
`party.json` y `daylight.json` guardan los ajustes de cada modo, y `modes.json` si luz natural quedó
activa (para retomarla cuando el server arranca). `schedules.json` tiene los horarios, con la última
vez que corrió cada uno (para no repetirlo si el server se reinicia).
