mod acp;
mod api;
mod app;
mod branch;
mod bridge;
mod config;
mod diag;
mod extra;
mod git;
mod history;
mod icon;
mod inbox;
mod mcp;
mod ops;
mod pr;
mod review;
mod setup;
mod ui;
mod term;
mod voice;
mod web;

use std::path::PathBuf;

const ELECTRON_MAIN: &str = include_str!("../electron/main.js");
const ELECTRON_PRELOAD: &str = include_str!("../electron/preload.js");

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(|s| s.as_str()) {
        Some("mcp") => return mcp::run_mcp(),
        Some("thunderbird") => return inbox::open_thunderbird(&args[2..]),
        Some("diagnostico") => std::process::exit(diag::cli(args.iter().any(|a| a == "--completo"))?),
        Some("instalar-correo") => return inbox::install_mail(&args[2..]),
        Some("askpass") => std::process::exit(mcp::run_askpass()),
        Some("icon") => {
            let size = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(256);
            return icon::write_png(std::path::Path::new(args.get(2).map(|s| s.as_str()).unwrap_or("orquesta.png")), size);
        }
        // Thunderbird ejecuta el binario con la ruta del manifiesto y el id de su extensión
        Some(p) if p.ends_with(&format!("/{}.json", bridge::MAIL_HOST)) => return bridge::run_mail_host(),
        Some("-h") | Some("--help") => {
            println!("orquesta            abre la ventana (o se conecta al núcleo que ya corre en segundo plano)\norquesta --server   solo el núcleo (imprime la URL de la interfaz)\norquesta diagnostico [--completo]   comprueba que todo funcione");
            return Ok(());
        }
        _ => {}
    }
    // --service: igual que --server, pero lanzado por systemd (no imprime la URL, que lleva el token).
    let service = args.iter().any(|a| a == "--service");
    let server_only = service || args.iter().any(|a| a == "--server");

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
        user_path();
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
        tokio::spawn(inbox::idle(app.clone()));
        tokio::spawn(diag::watch(app.clone()));
        tokio::spawn(pr::watch(app.clone()));
        tokio::spawn(voice::idle());
        if app.cfg.read().unwrap().inbox.whatsapp || app.cfg.read().unwrap().inbox.mail {
            let _ = inbox::unpack();
        }
        extra::started();
        tokio::spawn(extra::scheduler(app.clone()));
        tokio::spawn(extra::watch_history(app.clone()));
        let url = format!("http://127.0.0.1:{port}/?k={}", app.ui_token);
        let quit = app.quit.clone();
        if server_only {
            if !service {
                println!("{url}");
            }
        } else {
            let mut child = electron_command(&url)?.spawn()?;
            let code = tokio::select! {
                s = child.wait() => s?.code().unwrap_or(0),
                _ = quit.notified() => 0,
                _ = tokio::signal::ctrl_c() => 0,
                _ = sigterm() => 0,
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
            _ = sigterm() => {},
        }
        anyhow::Ok(0)
    });
    let _ = std::fs::remove_file(core_file());
    let _ = std::fs::remove_file(api::socket_path());
    term::kill_all();
    voice::stop();
    let code = code?;
    // Al salir se detienen los procesos del CLI (kill_on_drop).
    rt.shutdown_timeout(std::time::Duration::from_secs(2));
    std::process::exit(code);
}

async fn sigterm() {
    match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
        Ok(mut s) => {
            s.recv().await;
        }
        Err(_) => std::future::pending::<()>().await,
    }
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
    if !std::path::Path::new(&format!("/proc/{pid}")).exists() {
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

/// El servicio puede arrancar (al encender) antes de que el escritorio cargue el PATH del usuario, y los agentes
/// lo necesitan (cargo, ~/.local/bin…): se le pregunta a su shell.
fn user_path() {
    let shell = unsafe {
        let pw = libc::getpwuid(libc::getuid());
        if pw.is_null() {
            return;
        }
        std::ffi::CStr::from_ptr((*pw).pw_shell).to_string_lossy().to_string()
    };
    let out = std::process::Command::new("timeout")
        .args(["5", &shell, "-l", "-c", "printenv PATH"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output();
    let Ok(out) = out else { return };
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let Some(line) = text.lines().rev().find(|l| l.starts_with('/')) else { return };
    let now = std::env::var("PATH").unwrap_or_default();
    let mut dirs: Vec<&str> = vec![];
    for d in now.split(':').chain(line.split(':')).filter(|d| !d.is_empty()) {
        if !dirs.contains(&d) {
            dirs.push(d);
        }
    }
    // aún no hay más hilos
    unsafe { std::env::set_var("PATH", dirs.join(":")) };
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

/// Arranca el núcleo como servicio de usuario (si está instalado) y espera a que responda.
fn start_service() -> Option<Core> {
    if std::env::var_os("ORQUESTA_STATE_DIR").is_some() || std::env::var_os("ORQUESTA_CONFIG_DIR").is_some() {
        return None; // núcleo aislado
    }
    if !config::home().join(".config/systemd/user/orquesta.service").exists() {
        return None;
    }
    let ok = std::process::Command::new("systemctl").args(["--user", "start", "orquesta.service"]).status().ok()?.success();
    if !ok {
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
    let code = rt.block_on(async { electron_command(&url)?.status().await.map_err(anyhow::Error::from) })?.code();
    // 0: el usuario eligió salir del todo. 10: segundo plano. 11: ya había una ventana abierta.
    // Como servicio no depende de la ventana: «Salir de Orquesta» ya lo detiene desde la interfaz.
    if code == Some(0) && !core.service {
        let _ = ureq::post(&format!("http://127.0.0.1:{}/api/quit", core.port))
            .header("x-orquesta-ui", &core.token)
            .send_empty();
    }
    Ok(())
}

/// Electron del sistema (`electron`, `electron43`…) o el indicado en ORQUESTA_ELECTRON.
pub(crate) fn find_electron() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("ORQUESTA_ELECTRON") {
        return config::which(&p);
    }
    if let Some(p) = config::which("electron") {
        return Some(p);
    }
    let mut best: Option<(u32, PathBuf)> = None;
    for dir in std::env::var("PATH").unwrap_or_default().split(':') {
        let Ok(rd) = std::fs::read_dir(dir) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if let Some(v) = name.strip_prefix("electron").and_then(|v| v.parse::<u32>().ok()) {
                if best.as_ref().map(|(b, _)| v > *b).unwrap_or(true) {
                    best = Some((v, e.path()));
                }
            }
        }
    }
    best.map(|(_, p)| p)
}

fn electron_command(url: &str) -> anyhow::Result<tokio::process::Command> {
    let bin = find_electron().ok_or_else(|| {
        anyhow::anyhow!("no encontré Electron. Instálalo (p. ej. «sudo pacman -S electron») o usa «orquesta --server».")
    })?;
    let dir = config::state_dir().join("electron");
    std::fs::create_dir_all(&dir)?;
    let write_if_changed = |name: &str, body: &str| -> std::io::Result<()> {
        let p = dir.join(name);
        if std::fs::read_to_string(&p).ok().as_deref() != Some(body) {
            std::fs::write(p, body)?;
        }
        Ok(())
    };
    write_if_changed("main.js", ELECTRON_MAIN)?;
    write_if_changed("preload.js", ELECTRON_PRELOAD)?;
    write_if_changed(
        "package.json",
        r#"{"name":"orquesta","productName":"Orquesta","main":"main.js","desktopName":"orquesta.desktop"}"#,
    )?;
    // se regenera siempre: si el logo cambia entre versiones, la ventana y los avisos usan el nuevo
    let icon = dir.join("icon.png");
    let tmp = dir.join("icon.png.tmp");
    icon::write_png(&tmp, 256)?;
    if std::fs::read(&tmp).ok() != std::fs::read(&icon).ok() {
        std::fs::rename(&tmp, &icon)?;
    } else {
        let _ = std::fs::remove_file(&tmp);
    }
    let mut cmd = tokio::process::Command::new(bin);
    cmd.arg(&dir)
        .arg(format!("--orquesta-url={url}"))
        .arg(format!("--orquesta-icon={}", icon.display()))
        .arg(format!("--orquesta-data={}", config::state_dir().join("electron-data").display()))
        .kill_on_drop(true);
    // Wayland nativo cuando existe (nítido con escalado); si no, X11.
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        cmd.arg("--ozone-platform=wayland").arg("--enable-wayland-ime");
    }
    cmd.env("CHROME_DESKTOP", "orquesta.desktop");
    if let Ok(extra) = std::env::var("ORQUESTA_ELECTRON_ARGS") {
        cmd.args(extra.split_whitespace());
    }
    Ok(cmd)
}
