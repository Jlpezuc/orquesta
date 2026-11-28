mod acp;
mod api;
mod app;
mod config;
mod extra;
mod git;
mod history;
mod icon;
mod mcp;
mod ops;
mod platform;
mod term;
mod ui;
mod web;
mod window;

use std::path::PathBuf;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(|s| s.as_str()) {
        Some("mcp") => return mcp::run_mcp(),
        Some("askpass") => std::process::exit(mcp::run_askpass()),
        Some("icon") => {
            let size = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(256);
            return icon::write_any(std::path::Path::new(args.get(2).map(|s| s.as_str()).unwrap_or("orquesta.png")), size);
        }
        Some("ensure-core") => return ensure_core(),
        Some("-h") | Some("--help") => {
            println!("orquesta            abre la ventana (o se conecta al núcleo que ya corre en segundo plano)\norquesta --server   solo el núcleo (imprime la URL de la interfaz)");
            return Ok(());
        }
        _ => {}
    }
    // --service: igual que --server, pero lanzado por systemd o al iniciar sesión (no imprime la URL, que lleva el token).
    let service = args.iter().any(|a| a == "--service");
    // --background: el núcleo que lanza la ventana (Windows) como proceso aparte; se cierra con ella si no hay sesiones.
    let background = args.iter().any(|a| a == "--background");
    let server_only = service || background || args.iter().any(|a| a == "--server");

    // ¿Ya hay un núcleo corriendo (en segundo plano o con su ventana)? Entonces solo abrimos una ventana.
    if !server_only {
        if let Some(core) = running_core() {
            return attach(&core);
        }
        // Con el servicio instalado, el núcleo corre ahí: así Puente lo encuentra aunque se cierre la ventana.
        if let Some(core) = start_service() {
            return attach(&core);
        }
    } else if service && running_core().is_some() {
        eprintln!("Orquesta ya está en marcha");
        return Ok(());
    }

    if service {
        platform::user_path();
    }
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    let code = rt.block_on(async {
        let mut cfg = config::Config::load()?;
        let listener = bind_ui(cfg.port).await?;
        cfg.port = listener.local_addr()?.port();
        let _ = config::write_private(&config::state_dir().join("port"), &cfg.port.to_string());
        let app = app::App::new(cfg, std::env::current_exe()?, service)?;
        let router = web::router(app.clone());
        tokio::spawn(async move {
            if let Err(e) = axum::serve(listener, router).await {
                eprintln!("servidor interno: {e}");
            }
        });
        let ids: Vec<String> = app.cfg.read().unwrap().accounts.iter().map(|a| a.id.clone()).collect();
        for id in ids {
            let app = app.clone();
            tokio::spawn(async move {
                // al encender el equipo el servicio puede arrancar antes que la red
                for left in (0..if service { 6 } else { 1 }).rev() {
                    let Err(e) = app.verify_account(&id).await else { return };
                    if left == 0 {
                        eprintln!("cuenta {id}: {e}");
                    } else {
                        tokio::time::sleep(std::time::Duration::from_secs(20)).await;
                    }
                }
            });
        }
        {
            let app = app.clone();
            tokio::task::spawn_blocking(move || {
                for _ in 0..if service { 4 } else { 1 } {
                    app.refresh_acp();
                    app.emit(serde_json::json!({"t": "accounts"}));
                    app.emit(serde_json::json!({"t": "history"}));
                    let wants = app.cfg.read().unwrap().accounts.iter().any(|a| a.is_opencode());
                    if !wants || !app.oc_models.lock().unwrap().is_empty() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_secs(30));
                }
            });
        }
        let port = app.cfg.read().unwrap().port;
        write_core_file(port, &app.ui_token, service)?;
        if let Err(e) = api::serve(app.clone()) {
            eprintln!("API local: {e}");
        }
        tokio::spawn(api::notices(app.clone()));
        tokio::spawn(api::reaper(app.clone()));
        tokio::spawn(app::notify_when_windowless(app.clone()));
        extra::started();
        tokio::spawn(extra::scheduler(app.clone()));
        tokio::spawn(extra::watch_history(app.clone()));
        let url = format!("http://127.0.0.1:{port}/?k={}", app.ui_token);
        let quit = app.quit.clone();
        if server_only {
            if !service && !background {
                println!("{url}");
            }
        } else {
            let mut child = window::command(&url)?.spawn()?;
            let code = tokio::select! {
                s = child.wait() => s?.code().unwrap_or(0),
                _ = quit.notified() => 0,
                _ = tokio::signal::ctrl_c() => 0,
                _ = platform::terminate() => 0,
            };
            // 10: la ventana se cerró dejando las sesiones en segundo plano.
            if code != 10 {
                let _ = child.kill().await;
                return anyhow::Ok(code);
            }
        }
        tokio::select! {
            _ = quit.notified() => {},
            _ = tokio::signal::ctrl_c() => {},
            _ = platform::terminate() => {},
        }
        anyhow::Ok(0)
    });
    let _ = std::fs::remove_file(core_file());
    api::cleanup();
    term::kill_all();
    let code = code?;
    // Al salir se detienen los procesos del CLI (kill_on_drop).
    rt.shutdown_timeout(std::time::Duration::from_secs(2));
    std::process::exit(code);
}

fn core_file() -> PathBuf {
    config::state_dir().join("core.json")
}

fn write_core_file(port: u16, token: &str, service: bool) -> anyhow::Result<()> {
    let v = serde_json::json!({"pid": std::process::id(), "port": port, "token": token, "service": service});
    config::write_private(&core_file(), &v.to_string())
}

struct Core {
    port: u16,
    token: String,
    service: bool,
}

/// Núcleo de una ejecución anterior que sigue vivo (responde a /api/ping con su token).
fn running_core() -> Option<Core> {
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(core_file()).ok()?).ok()?;
    let pid = v["pid"].as_u64()?;
    if !platform::pid_alive(pid) {
        return None;
    }
    let core = Core { port: v["port"].as_u64()? as u16, token: v["token"].as_str()?.to_string(), service: v["service"] == true };
    let ok = ureq::get(&format!("http://127.0.0.1:{}/api/ping", core.port))
        .header("x-orquesta-ui", &core.token)
        .call()
        .map(|r| r.status() == 200)
        .unwrap_or(false);
    ok.then_some(core)
}

/// Mismo puerto que la última vez si está libre: las preferencias de la ventana (tema, modo de cierre…) van
/// ligadas a la dirección y se perderían al cambiar.
async fn bind_ui(saved: u16) -> std::io::Result<tokio::net::TcpListener> {
    let last = std::fs::read_to_string(config::state_dir().join("port")).ok().and_then(|p| p.trim().parse::<u16>().ok());
    let own = std::env::var_os("ORQUESTA_STATE_DIR").is_none().then_some(saved);
    if let Some(p) = last.or(own).filter(|p| *p >= 1024 && *p != 8787) {
        if let Ok(l) = tokio::net::TcpListener::bind(("127.0.0.1", p)).await {
            return Ok(l);
        }
    }
    tokio::net::TcpListener::bind(("127.0.0.1", 0)).await
}

/// Arranca el núcleo en segundo plano (servicio de usuario en Linux; proceso independiente en Windows) y espera
/// a que responda.
fn start_service() -> Option<Core> {
    if !platform::spawn_core(&std::env::current_exe().ok()?) {
        return None;
    }
    for _ in 0..100 {
        if let Some(c) = running_core() {
            return Some(c);
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    None
}

/// Abre una ventana conectada a un núcleo existente.
fn attach(core: &Core) -> anyhow::Result<()> {
    let url = format!("http://127.0.0.1:{}/?k={}", core.port, core.token);
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    let code = rt.block_on(async { window::command(&url)?.status().await.map_err(anyhow::Error::from) })?.code();
    // 0: el usuario eligió salir del todo. 10: segundo plano. 11: ya había una ventana abierta.
    // Como servicio no depende de la ventana: «Salir de Orquesta» ya lo detiene desde la interfaz.
    if code == Some(0) && !core.service {
        let _ = ureq::post(&format!("http://127.0.0.1:{}/api/quit", core.port))
            .header("x-orquesta-ui", &core.token)
            .send_empty();
    }
    Ok(())
}

/// `orquesta ensure-core`: se asegura de que haya un núcleo en marcha (lo lanza si hace falta) e imprime en JSON
/// cómo conectarse. Lo usa la ventana empaquetada de Windows, que arranca sin pasar por este binario.
fn ensure_core() -> anyhow::Result<()> {
    let core = match running_core().or_else(start_service) {
        Some(c) => c,
        None => anyhow::bail!("no se pudo arrancar el núcleo de Orquesta (mira core.log en la carpeta de estado)"),
    };
    let out = serde_json::json!({
        "url": format!("http://127.0.0.1:{}/?k={}", core.port, core.token),
        "icon": window::icon_path()?,
        "data": config::state_dir().join("electron-data"),
        "service": core.service,
    });
    println!("{out}");
    Ok(())
}
