//! `luces` arranca el server; `luces scan [segundos]` lista los dispositivos Tuya de la LAN.

use luces::api::{self, App};
use luces::auto_mode::AutoModes;
use luces::config;
use luces::daylight_mode::Daylight;
use luces::hub::{Hub, log};
use luces::js;
use luces::lights::LightManager;
use luces::party::Party;
use luces::schedule::Scheduler;
use luces::tuya::discovery::Discovery;
use socket2::{Domain, Socket, Type};
use std::collections::HashMap;
use std::net::{Ipv6Addr, SocketAddr, SocketAddrV6};
use std::sync::Arc;
use std::time::Duration;

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("scan") => scan(args.get(1).map(String::as_str)).await,
        Some("-h" | "--help" | "help") => {
            println!("uso: luces             server en http://localhost:$PORT (3080 por defecto)");
            println!("     luces scan [s]    escucha los anuncios UDP de los dispositivos Tuya (12 s)");
        }
        _ => serve().await,
    }
}

async fn scan(secs: Option<&str>) {
    let secs = secs.map(js::string_to_number).filter(|s| s.is_finite() && *s >= 0.0).unwrap_or(12.0);
    // Los que ya están configurados se muestran con su nombre.
    let names: HashMap<String, String> = config::load_devices().into_iter().map(|d| (d.id, d.name)).collect();
    println!("Escuchando UDP 6666/6667/7000 durante {}s...", js::num_string(secs));
    let discovery = Discovery::new(
        move |f, novedad| {
            if novedad {
                let name = names.get(&f.id).map(|n| format!("  ({n})")).unwrap_or_default();
                println!("  + {}  ip={}  v{}  product={}{name}", f.id, f.ip, f.version, f.product_key.as_deref().unwrap_or("?"));
            }
        },
        |_| {},
    );
    discovery.start();
    tokio::time::sleep(Duration::from_secs_f64(secs)).await;
    discovery.stop();
    println!("\n{} dispositivo(s) encontrados.", discovery.found().len());
}

/// Escucha en todas las interfaces, IPv4 e IPv6 (como `app.listen` de Node).
fn listen(port: u16) -> std::io::Result<tokio::net::TcpListener> {
    let dual_stack = || -> std::io::Result<std::net::TcpListener> {
        let sock = Socket::new(Domain::IPV6, Type::STREAM, None)?;
        sock.set_only_v6(false)?;
        sock.set_reuse_address(true)?;
        sock.bind(&SocketAddr::V6(SocketAddrV6::new(Ipv6Addr::UNSPECIFIED, port, 0, 0)).into())?;
        sock.listen(1024)?;
        sock.set_nonblocking(true)?;
        Ok(sock.into())
    };
    let std_listener = match dual_stack() {
        Ok(l) => l,
        Err(_) => {
            let l = std::net::TcpListener::bind(("0.0.0.0", port))?;
            l.set_nonblocking(true)?;
            l
        }
    };
    tokio::net::TcpListener::from_std(std_listener)
}

/// Ctrl+C o SIGTERM (lo que manda launchd al parar el servicio).
async fn shutdown_signal() {
    #[cfg(unix)]
    {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).expect("SIGTERM");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = term.recv() => {}
        }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
}

async fn serve() {
    let port = std::env::var("PORT").ok().and_then(|p| p.trim().parse::<u16>().ok()).unwrap_or(3080);
    // Primero el puerto: la web responde mientras las luces van conectando.
    let listener = match listen(port) {
        Ok(listener) => listener,
        Err(e) => {
            log(format!("no puedo escuchar en el puerto {port}: {e}"));
            std::process::exit(1);
        }
    };
    log(format!("server en http://localhost:{port}"));

    let hub = Hub::new();
    let manager = LightManager::new(config::load_devices(), hub.clone());
    manager.start();
    let party = Party::new(manager.clone(), hub.clone());
    let daylight = Daylight::new(manager.clone(), hub.clone());
    {
        let daylight = daylight.clone();
        tokio::spawn(async move { daylight.refresh_weather(false).await });
    }
    if config::load_modes().daylight {
        log("luz natural: estaba activa antes de reiniciar, la retomo");
        daylight.start(None);
    }

    let schedules = Scheduler::new(manager.clone(), party.clone(), daylight.clone(), hub.clone());
    schedules.start();

    let app = Arc::new(App { manager, modes: AutoModes { party, daylight }, schedules, hub, port });
    {
        // Al cerrar en plena fiesta, las luces vuelven a como estaban (si así está configurado).
        // Luz natural no se toca: queda anotada para retomarla al volver a arrancar.
        let app = app.clone();
        tokio::spawn(async move {
            shutdown_signal().await;
            if app.modes.party.running() {
                log("cerrando: termino la fiesta");
                let _ = tokio::time::timeout(Duration::from_secs(3), app.modes.party.stop(None)).await;
            }
            app.manager.flush_all().await;
            log("cerrado");
            std::process::exit(0);
        });
    }
    if let Err(e) = axum::serve(listener, api::router(app)).await {
        log(format!("el server se cayó: {e}"));
        std::process::exit(1);
    }
}
