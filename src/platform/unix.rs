//! Linux (y otros Unix): el comportamiento original de Orquesta.
use super::NoWindow;
use crate::config;
use anyhow::{Result, anyhow, bail};
use base64::Engine;
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Hay `sudo`: se puede desbloquear y dárselo a las sesiones.
pub const SUDO: bool = true;

impl NoWindow for Command {
    fn no_window(&mut self) -> &mut Self {
        self
    }
}

impl NoWindow for tokio::process::Command {
    fn no_window(&mut self) -> &mut Self {
        self
    }
}

// ---------------------------------------------------------------- archivos privados

pub fn private_dir(p: &Path) {
    let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o700));
}

pub fn private_file(p: &Path) -> std::io::Result<()> {
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o600))
}

// ---------------------------------------------------------------- procesos y señales

/// ¿Sigue vivo el proceso `pid`?
pub fn pid_alive(pid: u64) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

/// Termina cuando el sistema pide cerrar (SIGTERM).
pub async fn terminate() {
    match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
        Ok(mut s) => {
            s.recv().await;
        }
        Err(_) => std::future::pending::<()>().await,
    }
}

/// Mata un proceso por su pid (vigilante de los agentes ACP).
pub fn kill_pid(pid: u32) {
    let _ = Command::new("kill").arg(pid.to_string()).status();
}

/// El servicio puede arrancar (al encender) antes de que el escritorio cargue el PATH del usuario, y los agentes
/// lo necesitan (cargo, ~/.local/bin…): se le pregunta a su shell.
pub fn user_path() {
    let shell = unsafe {
        let pw = libc::getpwuid(libc::getuid());
        if pw.is_null() {
            return;
        }
        std::ffi::CStr::from_ptr((*pw).pw_shell).to_string_lossy().to_string()
    };
    let out = Command::new("timeout")
        .args(["5", &shell, "-l", "-c", "printenv PATH"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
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

/// Variables del escritorio que le faltan al núcleo si arrancó (como servicio) antes de iniciar sesión.
pub fn desktop_env() -> Vec<(String, String)> {
    if std::env::var_os("WAYLAND_DISPLAY").is_some() || std::env::var_os("DISPLAY").is_some() {
        return vec![];
    }
    const KEYS: &[&str] = &["WAYLAND_DISPLAY", "DISPLAY", "XAUTHORITY", "XDG_CURRENT_DESKTOP", "XDG_SESSION_TYPE", "XDG_DATA_DIRS", "KDE_FULL_SESSION",
        "KDE_SESSION_VERSION", "SSH_AUTH_SOCK"];
    let Ok(o) = Command::new("systemctl").args(["--user", "show-environment"]).stdin(Stdio::null()).stderr(Stdio::null()).output() else {
        return vec![];
    };
    String::from_utf8_lossy(&o.stdout)
        .lines()
        .filter_map(|l| l.split_once('='))
        .filter(|(k, v)| KEYS.contains(k) && !v.starts_with('$') && std::env::var_os(k).is_none())
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn quiet(bin: &str) -> Command {
    let mut c = Command::new(bin);
    c.envs(desktop_env());
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    c
}

// ---------------------------------------------------------------- núcleo como servicio

/// Arranca el núcleo como servicio de usuario (systemd), si está instalado. `true` si systemd lo arrancó.
pub fn spawn_core(_exe: &Path) -> bool {
    if std::env::var_os("ORQUESTA_STATE_DIR").is_some() || std::env::var_os("ORQUESTA_CONFIG_DIR").is_some() {
        return false; // núcleo aislado
    }
    if !config::home().join(".config/systemd/user/orquesta.service").exists() {
        return false;
    }
    Command::new("systemctl").args(["--user", "start", "orquesta.service"]).status().map(|s| s.success()).unwrap_or(false)
}

/// Lo que la API/UI cuentan del arranque automático (en Linux lo gestiona systemd).
pub fn autostart_get() -> Option<bool> {
    None
}

pub fn autostart_set(_on: bool) -> Result<()> {
    bail!("el arranque automático se gestiona con systemd (systemctl --user enable orquesta)")
}

// ---------------------------------------------------------------- abrir cosas en el escritorio

/// Archivos que «abrir» ejecutaría en vez de mostrar: mejor no abrirlos con un clic.
pub fn runs_code(p: &Path) -> bool {
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "desktop" | "appimage" | "exe" | "msi" | "bat" | "cmd" | "jar")
        || std::fs::metadata(p).map(|m| m.permissions().mode() & 0o111 != 0).unwrap_or(false)
}

/// Nombre de la app que abre el archivo por defecto (p. ej. «Okular»), si se puede saber.
pub fn default_app(p: &Path) -> Option<String> {
    if runs_code(p) {
        return None;
    }
    let out = |args: &[&str]| -> Option<String> {
        let o = Command::new("xdg-mime").args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
        let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
        (!s.is_empty()).then_some(s)
    };
    let mime = out(&["query", "filetype", &p.to_string_lossy()])?;
    let desktop = out(&["query", "default", &mime])?;
    let mut dirs = vec![config::home().join(".local/share/applications")];
    let data = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    dirs.extend(data.split(':').filter(|d| !d.is_empty()).map(|d| PathBuf::from(d).join("applications")));
    for d in dirs {
        let Ok(txt) = std::fs::read_to_string(d.join(&desktop)) else { continue };
        let name = |key: &str| txt.lines().find_map(|l| l.strip_prefix(key)).map(|s| s.trim().to_string());
        if let Some(n) = name("Name[es]=").or_else(|| name("Name=")) {
            return Some(n);
        }
    }
    Some(desktop.trim_end_matches(".desktop").rsplit('.').next().unwrap_or(&desktop).to_string())
}

fn file_uri(p: &Path) -> String {
    let mut s = String::from("file://");
    for b in p.to_string_lossy().as_bytes() {
        match *b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => s.push(*b as char),
            _ => s.push_str(&format!("%{b:02X}")),
        }
    }
    s
}

/// Abre el archivo con su app predeterminada.
pub fn open_default(p: &Path) -> Result<()> {
    quiet("xdg-open").arg(p).spawn()?;
    Ok(())
}

/// Lo muestra seleccionado en el gestor de archivos.
pub fn reveal(p: &Path) -> Result<()> {
    // estándar freedesktop (Dolphin, Nautilus, Nemo, Thunar…): abre la carpeta con el archivo seleccionado
    let ok = quiet("gdbus")
        .args(["call", "--session", "--dest", "org.freedesktop.FileManager1", "--object-path",
            "/org/freedesktop/FileManager1", "--method", "org.freedesktop.FileManager1.ShowItems"])
        .arg(format!("['{}']", file_uri(p)))
        .arg("")
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !ok {
        let dir = if p.is_dir() { p.to_path_buf() } else { p.parent().map(Path::to_path_buf).unwrap_or(p.to_path_buf()) };
        quiet("xdg-open").arg(dir).spawn()?;
    }
    Ok(())
}

/// Abre la carpeta de una sesión en una terminal, el editor o el gestor de archivos.
pub fn open_in(what: &str, dir: &Path) -> Result<()> {
    let spawn = |bin: &str, args: &[&str]| -> Result<()> {
        Command::new(bin)
            .envs(desktop_env())
            .args(args)
            .current_dir(dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        Ok(())
    };
    let d = dir.to_string_lossy().to_string();
    match what {
        "terminal" => {
            for (bin, args) in [
                ("konsole", vec!["--workdir", d.as_str()]),
                ("kitty", vec!["--directory", d.as_str()]),
                ("alacritty", vec!["--working-directory", d.as_str()]),
                ("gnome-terminal", vec!["--working-directory", d.as_str()]),
                ("xterm", vec![]),
            ] {
                if config::which(bin).is_some() {
                    return spawn(bin, &args);
                }
            }
            bail!("no encontré una terminal")
        }
        "editor" => {
            for bin in ["code", "codium", "cursor", "zed", "kate", "gnome-text-editor"] {
                if config::which(bin).is_some() {
                    return spawn(bin, &[d.as_str()]);
                }
            }
            bail!("no encontré un editor (code, zed, kate…)")
        }
        "files" => spawn("xdg-open", &[d.as_str()]),
        _ => bail!("destino desconocido"),
    }
}

/// Cita un texto para la shell (bash).
pub fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Línea de shell que ejecuta `prog args…` con las variables `env`.
pub fn term_line(env: &[(&str, String)], prog: &str, args: &[&str]) -> String {
    let mut line = String::new();
    for (k, v) in env {
        line.push_str(&format!("{k}={} ", shell_quote(v)));
    }
    line.push_str(&shell_quote(prog));
    for a in args {
        line.push(' ');
        line.push_str(a);
    }
    line
}

/// Abre una terminal que ejecuta `line` (una línea de shell) y espera una tecla al terminar.
pub fn open_terminal(line: &str) -> Result<()> {
    let line = format!("{line}; echo; read -p 'Listo. Pulsa Enter para cerrar…' _");
    for (bin, args) in [
        ("konsole", vec!["-e", "bash", "-c"]),
        ("alacritty", vec!["-e", "bash", "-c"]),
        ("kitty", vec!["bash", "-c"]),
        ("gnome-terminal", vec!["--", "bash", "-c"]),
        ("xterm", vec!["-e", "bash", "-c"]),
    ] {
        if config::which(bin).is_some() {
            Command::new(bin).envs(desktop_env()).args(args).arg(&line).spawn()?;
            return Ok(());
        }
    }
    bail!("no encontré una terminal (konsole, alacritty, kitty…)")
}

/// Shell de las terminales integradas: (programa, nombre para la pestaña).
pub fn default_shell() -> (String, String) {
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/bash".into());
    let name = shell.rsplit('/').next().unwrap_or("shell").to_string();
    (shell, name)
}

// ---------------------------------------------------------------- captura de pantalla

/// Pide al usuario una región de la pantalla (Spectacle en KDE; grim+slurp o gnome-screenshot como
/// alternativa) y la devuelve como PNG en base64. `null` si la cancela.
pub fn screenshot() -> Result<Value> {
    let out = std::env::temp_dir().join(format!("orquesta-captura-{}.png", uuid::Uuid::new_v4().simple()));
    let o = out.to_string_lossy().to_string();
    let status = if config::which("spectacle").is_some() {
        quiet("spectacle").args(["--region", "--background", "--nonotify", "--output", &o]).status()?
    } else if config::which("grim").is_some() && config::which("slurp").is_some() {
        let region = Command::new("slurp").stdin(Stdio::null()).stderr(Stdio::null()).output()?;
        if !region.status.success() {
            return Ok(Value::Null);
        }
        let g = String::from_utf8_lossy(&region.stdout).trim().to_string();
        quiet("grim").args(["-g", &g, &o]).status()?
    } else if config::which("gnome-screenshot").is_some() {
        quiet("gnome-screenshot").args(["-a", "-f", &o]).status()?
    } else {
        bail!("no encontré una herramienta de capturas (spectacle, grim+slurp o gnome-screenshot)");
    };
    let data = std::fs::read(&out).ok().filter(|d| !d.is_empty());
    let _ = std::fs::remove_file(&out);
    match data {
        Some(d) => Ok(json!({"media_type": "image/png", "data": base64::engine::general_purpose::STANDARD.encode(d)})),
        None if status.success() => Ok(Value::Null), // cancelada
        None => bail!("la captura falló"),
    }
}

// ---------------------------------------------------------------- papelera

/// Mueve un archivo o carpeta a la papelera (gio/kioclient; si no hay, a ~/.local/share/Trash).
pub fn trash(p: &Path) -> Result<()> {
    for (bin, args) in [("gio", vec!["trash"]), ("kioclient", vec!["move"])] {
        if config::which(bin).is_some() {
            let mut cmd = Command::new(bin);
            cmd.args(&args).arg(p);
            if bin == "kioclient" {
                cmd.arg("trash:/");
            }
            if cmd.status().map(|s| s.success()).unwrap_or(false) {
                return Ok(());
            }
        }
    }
    let dir = config::home().join(".local/share/Trash/files");
    std::fs::create_dir_all(&dir)?;
    let name = p.file_name().ok_or_else(|| anyhow!("ruta inválida"))?;
    std::fs::rename(p, dir.join(name))?;
    Ok(())
}

// ---------------------------------------------------------------- avisos del escritorio

/// Aviso del escritorio sin ventana abierta. Con «Abrir» vuelve a abrir la ventana.
pub fn notify(exe: &Path, title: &str, body: &str) {
    if super::notifications_off() {
        return;
    }
    let (title, body, exe) = (title.to_string(), body.to_string(), exe.to_path_buf());
    let icon = config::state_dir().join("electron/icon.png");
    std::thread::spawn(move || {
        let out = Command::new("notify-send")
            .envs(desktop_env())
            .args(["-a", "Orquesta", "-i"])
            .arg(&icon)
            .args(["--wait", "-A", "open=Abrir", &title, &body])
            .stdin(Stdio::null())
            .output();
        if let Ok(o) = out {
            if String::from_utf8_lossy(&o.stdout).trim() == "open" {
                let _ = Command::new(exe).envs(desktop_env()).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
            }
        }
    });
}

// ---------------------------------------------------------------- sudo

/// Crea el helper SUDO_ASKPASS y un `sudo` envoltorio que añade `-A`.
pub fn install_helpers(bin_dir: &Path, exe: &Path) -> Result<()> {
    let askpass = bin_dir.join("askpass");
    std::fs::write(&askpass, format!("#!/bin/sh\nexec '{}' askpass \"$@\"\n", exe.display()))?;
    std::fs::set_permissions(&askpass, std::fs::Permissions::from_mode(0o755))?;
    let real = ["/usr/bin/sudo", "/bin/sudo", "/usr/local/bin/sudo"]
        .into_iter()
        .find(|p| Path::new(p).exists())
        .unwrap_or("/usr/bin/sudo");
    let shim = bin_dir.join("shim/sudo");
    std::fs::write(&shim, format!("#!/bin/sh\nexec {real} -A \"$@\"\n"))?;
    std::fs::set_permissions(&shim, std::fs::Permissions::from_mode(0o755))?;
    Ok(())
}

// ---------------------------------------------------------------- API local

/// Dónde escucha la API local: un socket Unix privado.
pub fn api_endpoint() -> String {
    api_socket_path().to_string_lossy().to_string()
}

pub fn api_socket_path() -> PathBuf {
    if std::env::var_os("ORQUESTA_STATE_DIR").is_some() {
        return config::state_dir().join("api.sock"); // núcleo aislado (pruebas)
    }
    let run = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| format!("/run/user/{}", unsafe { libc::getuid() }));
    PathBuf::from(run).join("orquesta").join("api.sock")
}

/// Crea el socket de la API (0600, en una carpeta 0700) y devuelve el listener para `axum::serve`.
pub fn api_bind() -> Result<tokio::net::UnixListener> {
    let path = api_socket_path();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    let _ = std::fs::remove_file(&path); // de una ejecución anterior
    let listener = tokio::net::UnixListener::bind(&path)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

pub fn api_cleanup() {
    let _ = std::fs::remove_file(api_socket_path());
}
