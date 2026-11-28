//! Windows 10/11.
use super::NoWindow;
use crate::config;
use anyhow::{Result, anyhow, bail};
use serde_json::Value;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// No hay `sudo`: toda la parte de sudo (candado, askpass, API) queda desactivada.
pub const SUDO: bool = false;

const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

impl NoWindow for Command {
    fn no_window(&mut self) -> &mut Self {
        self.creation_flags(CREATE_NO_WINDOW)
    }
}

impl NoWindow for tokio::process::Command {
    fn no_window(&mut self) -> &mut Self {
        self.creation_flags(CREATE_NO_WINDOW)
    }
}

/// Ruta con `\` para los programas de Windows que no aceptan `/` (explorer, wt…).
fn native(p: &Path) -> String {
    super::simplify(p).to_string_lossy().replace('/', "\\")
}

fn quiet(bin: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut c = Command::new(bin);
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).no_window();
    c
}

// ---------------------------------------------------------------- archivos privados

/// Windows no tiene modos 0600/0700: los archivos de `%APPDATA%` y `%LOCALAPPDATA%` ya son solo del usuario.
pub fn private_dir(_p: &Path) {}

pub fn private_file(_p: &Path) -> std::io::Result<()> {
    Ok(())
}

// ---------------------------------------------------------------- procesos y señales

/// ¿Sigue vivo el proceso `pid`?
pub fn pid_alive(pid: u64) -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    const STILL_ACTIVE: u32 = 259;
    let Ok(pid) = u32::try_from(pid) else { return false };
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return false;
        }
        let mut code = 0u32;
        let alive = GetExitCodeProcess(h, &mut code) != 0 && code == STILL_ACTIVE;
        CloseHandle(h);
        alive
    }
}

/// Termina cuando Windows cierra la sesión o el equipo (el Ctrl+C se atiende aparte).
pub async fn terminate() {
    use tokio::signal::windows;
    let (Ok(mut a), Ok(mut b), Ok(mut c)) = (windows::ctrl_close(), windows::ctrl_shutdown(), windows::ctrl_logoff()) else {
        return std::future::pending::<()>().await;
    };
    tokio::select! {
        _ = a.recv() => {},
        _ = b.recv() => {},
        _ = c.recv() => {},
    }
}

pub fn kill_pid(pid: u32) {
    let _ = quiet("taskkill").args(["/F", "/PID", &pid.to_string()]).status();
}

/// En Windows el PATH del usuario ya está en el entorno de cualquier proceso que arranque con su sesión.
pub fn user_path() {}

pub fn desktop_env() -> Vec<(String, String)> {
    vec![]
}

// ---------------------------------------------------------------- núcleo en segundo plano

/// Lanza el núcleo como proceso independiente (sin consola y fuera del grupo de Ctrl+C), de modo que siga
/// vivo aunque se cierre la ventana. Su salida va a `core.log` en la carpeta de estado.
pub fn spawn_core(exe: &Path) -> bool {
    let dir = config::state_dir();
    let _ = std::fs::create_dir_all(&dir);
    let log = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("core.log"));
    let mut cmd = Command::new(exe);
    cmd.arg("--background").stdin(Stdio::null()).creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
    match log {
        Ok(f) => match f.try_clone() {
            Ok(g) => cmd.stdout(f).stderr(g),
            Err(_) => cmd.stdout(Stdio::null()).stderr(Stdio::null()),
        },
        Err(_) => cmd.stdout(Stdio::null()).stderr(Stdio::null()),
    };
    cmd.spawn().is_ok()
}

const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

/// ¿Orquesta arranca al iniciar sesión en Windows?
pub fn autostart_get() -> Option<bool> {
    Some(quiet("reg").args(["query", RUN_KEY, "/v", "Orquesta"]).status().map(|s| s.success()).unwrap_or(false))
}

/// Activa o quita el arranque con Windows (clave Run del usuario). Arranca el núcleo en segundo plano
/// (`--service`: sigue disponible para otras apps aunque no haya ventana).
pub fn autostart_set(on: bool) -> Result<()> {
    if !on {
        // si no existía, reg falla: da igual
        let _ = quiet("reg").args(["delete", RUN_KEY, "/v", "Orquesta", "/f"]).status();
        return Ok(());
    }
    let exe = std::env::current_exe()?;
    // con el instalador, un arranque por la ventana de Electron no deja consola a la vista
    let cmd = match crate::window::packaged_electron() {
        Some(e) => format!("\"{}\" --orquesta-autostart", native(&e)),
        None => format!("\"{}\" --service", native(&exe)),
    };
    let ok = quiet("reg").args(["add", RUN_KEY, "/v", "Orquesta", "/t", "REG_SZ", "/d", &cmd, "/f"]).status()?.success();
    if !ok {
        bail!("no se pudo escribir la clave de inicio de Windows");
    }
    Ok(())
}

// ---------------------------------------------------------------- abrir cosas en el escritorio

/// Archivos que «abrir» ejecutaría en vez de mostrar: mejor no abrirlos con un clic.
pub fn runs_code(p: &Path) -> bool {
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    matches!(
        ext.as_str(),
        "exe" | "msi" | "bat" | "cmd" | "com" | "scr" | "ps1" | "psm1" | "vbs" | "vbe" | "js" | "jse" | "wsf" | "wsh" | "hta" | "reg" | "lnk"
            | "jar" | "appx" | "msix" | "pif" | "cpl" | "msc"
    )
}

pub fn default_app(p: &Path) -> Option<String> {
    (!runs_code(p)).then(|| "la aplicación predeterminada".to_string())
}

pub fn open_default(p: &Path) -> Result<()> {
    // `explorer <archivo>` abre con la app asociada, sin pasar por cmd (que interpretaría & ^ % del nombre)
    quiet("explorer").arg(native(p)).spawn()?;
    Ok(())
}

pub fn reveal(p: &Path) -> Result<()> {
    let mut c = quiet("explorer");
    c.raw_arg(format!("/select,\"{}\"", native(p)));
    c.spawn()?;
    Ok(())
}

fn new_console(prog: &str, dir: &Path, args: &[&str]) -> Result<()> {
    Command::new(prog)
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()?;
    Ok(())
}

/// Abre la carpeta de una sesión en una terminal, el editor o el explorador de archivos.
pub fn open_in(what: &str, dir: &Path) -> Result<()> {
    match what {
        "terminal" => {
            // Windows Terminal si está; si no, PowerShell en una consola nueva
            if quiet("wt").arg("-d").arg(native(dir)).spawn().is_ok() {
                return Ok(());
            }
            new_console("powershell", dir, &["-NoLogo"])
        }
        "editor" => {
            for bin in ["code", "codium", "cursor", "zed"] {
                if let Some(p) = config::which(bin) {
                    quiet(p).arg(native(dir)).current_dir(dir).spawn()?;
                    return Ok(());
                }
            }
            bail!("no encontré un editor (code, cursor, zed…)")
        }
        "files" => {
            quiet("explorer").arg(native(dir)).spawn()?;
            Ok(())
        }
        _ => bail!("destino desconocido"),
    }
}

/// Cita un texto para PowerShell (comillas simples).
pub fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// Línea de PowerShell que ejecuta `prog args…` con las variables `env`.
pub fn term_line(env: &[(&str, String)], prog: &str, args: &[&str]) -> String {
    let mut line = String::new();
    for (k, v) in env {
        line.push_str(&format!("$env:{k}={}; ", shell_quote(v)));
    }
    line.push_str(&format!("& {}", shell_quote(prog)));
    for a in args {
        line.push(' ');
        line.push_str(a);
    }
    line
}

/// Abre una terminal (Windows Terminal o una consola de PowerShell) que ejecuta `line` y espera una tecla.
pub fn open_terminal(line: &str) -> Result<()> {
    let dir = config::state_dir().join("tmp");
    std::fs::create_dir_all(&dir)?;
    // los .ps1 con tildes necesitan BOM para que Windows PowerShell 5 los lea como UTF-8
    let script = dir.join(format!("terminal-{}.ps1", uuid::Uuid::new_v4().simple()));
    let body = format!("\u{feff}{line}\r\nWrite-Host ''\r\nRead-Host 'Listo. Pulsa Enter para cerrar'\r\nRemove-Item -LiteralPath $PSCommandPath -ErrorAction SilentlyContinue\r\n");
    std::fs::write(&script, body)?;
    let s = native(&script);
    let args = ["powershell.exe", "-NoLogo", "-ExecutionPolicy", "Bypass", "-File", s.as_str()];
    if quiet("wt").args(args).spawn().is_ok() {
        return Ok(());
    }
    new_console("powershell", &config::home(), &args[1..])
}

/// Shell de las terminales integradas: (programa, nombre para la pestaña). PowerShell 7 si existe.
pub fn default_shell() -> (String, String) {
    if let Some(p) = config::which("pwsh") {
        return (p.to_string_lossy().to_string(), "pwsh".into());
    }
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let ps = PathBuf::from(root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    if ps.is_file() {
        return (ps.to_string_lossy().to_string(), "powershell".into());
    }
    (std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".into()), "cmd".into())
}

// ---------------------------------------------------------------- captura de pantalla

/// La captura con recorte la hace la ventana de Orquesta (Electron + herramienta de recortes de Windows).
pub fn screenshot() -> Result<Value> {
    bail!("en Windows la captura se hace desde la ventana de Orquesta (botón de captura o Ctrl+Shift+S)")
}

// ---------------------------------------------------------------- papelera

/// Envía un archivo o carpeta a la Papelera de reciclaje.
pub fn trash(p: &Path) -> Result<()> {
    const SCRIPT: &str = "Add-Type -AssemblyName Microsoft.VisualBasic; $p = $env:ORQUESTA_TRASH; \
        if (Test-Path -LiteralPath $p -PathType Container) { [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteDirectory($p, 'OnlyErrorDialogs', 'SendToRecycleBin') } \
        else { [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile($p, 'OnlyErrorDialogs', 'SendToRecycleBin') }";
    let out = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
        .env("ORQUESTA_TRASH", native(p))
        .stdin(Stdio::null())
        .no_window()
        .output()?;
    if !out.status.success() {
        bail!("no se pudo enviar a la papelera: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}

// ---------------------------------------------------------------- avisos del escritorio

/// Aviso sin ventana abierta: lo muestra un Electron mínimo (notificación nativa de Windows). Si el usuario
/// pulsa el aviso, se vuelve a abrir la ventana.
pub fn notify(exe: &Path, title: &str, body: &str) {
    if super::notifications_off() {
        return;
    }
    let (title, body, exe) = (title.to_string(), body.to_string(), exe.to_path_buf());
    std::thread::spawn(move || {
        if crate::window::notify_blocking(&title, &body) {
            let _ = quiet(exe).spawn();
        }
    });
}

// ---------------------------------------------------------------- sudo

/// Sin sudo no hay helpers que instalar.
pub fn install_helpers(_bin_dir: &Path, _exe: &Path) -> Result<()> {
    Ok(())
}

// ---------------------------------------------------------------- API local

/// Canal con nombre de la API local: `\\.\pipe\orquesta-<usuario>` (más un sufijo en pruebas aisladas).
pub fn api_endpoint() -> String {
    let user: String = std::env::var("USERNAME")
        .unwrap_or_else(|_| "usuario".into())
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    if std::env::var_os("ORQUESTA_STATE_DIR").is_some() {
        format!(r"\\.\pipe\orquesta-{user}-{}", super::short_hash(&config::state_dir().to_string_lossy()))
    } else {
        format!(r"\\.\pipe\orquesta-{user}")
    }
}

/// Escucha en un canal con nombre. Cada conexión aceptada deja listo el siguiente ejemplar del canal.
pub struct PipeListener {
    name: String,
    next: tokio::net::windows::named_pipe::NamedPipeServer,
}

fn pipe_options() -> tokio::net::windows::named_pipe::ServerOptions {
    let mut o = tokio::net::windows::named_pipe::ServerOptions::new();
    o.reject_remote_clients(true);
    o
}

impl axum::serve::Listener for PipeListener {
    type Io = tokio::net::windows::named_pipe::NamedPipeServer;
    type Addr = ();

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        loop {
            if self.next.connect().await.is_err() {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                continue;
            }
            // El ejemplar conectado se entrega; hay que tener otro esperando antes de volver a aceptar.
            let fresh = loop {
                match pipe_options().create(&self.name) {
                    Ok(s) => break s,
                    Err(_) => tokio::time::sleep(std::time::Duration::from_millis(100)).await,
                }
            };
            return (std::mem::replace(&mut self.next, fresh), ());
        }
    }

    fn local_addr(&self) -> std::io::Result<Self::Addr> {
        Ok(())
    }
}

pub fn api_bind() -> Result<PipeListener> {
    let name = api_endpoint();
    let next = pipe_options()
        .first_pipe_instance(true)
        .create(&name)
        .map_err(|e| anyhow!("no se pudo crear el canal {name}: {e} (¿ya hay otra Orquesta en marcha?)"))?;
    // los clientes lo leen de aquí si no quieren calcular el nombre
    let _ = config::write_private(&config::state_dir().join("api-endpoint"), &name);
    Ok(PipeListener { name, next })
}

pub fn api_cleanup() {
    let _ = std::fs::remove_file(config::state_dir().join("api-endpoint"));
}
