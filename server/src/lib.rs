//! luces: control local de los focos Tuya del depto.
//!
//! Server HTTP + SSE para la web app, conexión persistente con cada foco por la LAN
//! (protocolo Tuya 3.x), descubrimiento UDP, setup por QR con la API de Smart Life,
//! y los dos modos automáticos: fiesta y luz natural.

pub mod api;
pub mod auto_mode;
pub mod config;
pub mod daylight_mode;
pub mod hub;
pub mod js;
pub mod lights;
pub mod model;
pub mod party;
pub mod qr;
pub mod tuya;
pub mod weather;
