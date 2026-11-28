//! La ventana: Electron. En Linux se usa el Electron del sistema; en Windows el que lleva empaquetado el
//! instalador (`Orquesta.exe`, junto a la carpeta `resources` donde está este binario).
use crate::{config, icon};
use std::path::{Path, PathBuf};

const ELECTRON_MAIN: &str = include_str!("../electron/main.js");
const ELECTRON_PRELOAD: &str = include_str!("../electron/preload.js");

/// Electron empaquetado con el instalador de Windows, si este binario está dentro de él.
#[allow(dead_code)]
pub fn packaged_electron() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    [dir.parent()?.join("Orquesta.exe"), dir.join("Orquesta.exe")].into_iter().find(|p| p.is_file())
}

/// Electron del sistema (`electron`, `electron43`…) o el indicado en ORQUESTA_ELECTRON.
pub fn find_electron() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("ORQUESTA_ELECTRON") {
        return config::which(&p);
    }
    #[cfg(windows)]
    if let Some(p) = packaged_electron() {
        return Some(p);
    }
    if let Some(p) = config::which("electron") {
        return Some(p);
    }
    let mut best: Option<(u32, PathBuf)> = None;
    for dir in std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()) {
        let Ok(rd) = std::fs::read_dir(dir) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if let Some(v) = name.strip_prefix("electron").and_then(|v| v.parse::<u32>().ok())
                && best.as_ref().map(|(b, _)| v > *b).unwrap_or(true)
            {
                best = Some((v, e.path()));
            }
        }
    }
    best.map(|(_, p)| p)
}

/// El Electron del instalador ya trae `main.js` y `preload.js` dentro de su `app.asar`.
fn is_packaged(electron: &Path) -> bool {
    electron.parent().is_some_and(|d| d.join("resources/app.asar").is_file())
}

struct Prepared {
    /// carpeta con main.js (solo si Electron no es el empaquetado)
    dir: Option<PathBuf>,
    icon: PathBuf,
}

fn prepare(electron: &Path) -> anyhow::Result<Prepared> {
    let dir = config::state_dir().join("electron");
    std::fs::create_dir_all(&dir)?;
    let write_if_changed = |name: &str, body: &str| -> std::io::Result<()> {
        let p = dir.join(name);
        if std::fs::read_to_string(&p).ok().as_deref() != Some(body) {
            std::fs::write(p, body)?;
        }
        Ok(())
    };
    let packaged = is_packaged(electron);
    if !packaged {
        write_if_changed("main.js", ELECTRON_MAIN)?;
        write_if_changed("preload.js", ELECTRON_PRELOAD)?;
        write_if_changed(
            "package.json",
            r#"{"name":"orquesta","productName":"Orquesta","main":"main.js","desktopName":"orquesta.desktop"}"#,
        )?;
    }
    // se regenera siempre: si el logo cambia entre versiones, la ventana y los avisos usan el nuevo
    let icon = dir.join("icon.png");
    let tmp = dir.join("icon.png.tmp");
    icon::write_png(&tmp, 256)?;
    if std::fs::read(&tmp).ok() != std::fs::read(&icon).ok() {
        std::fs::rename(&tmp, &icon)?;
    } else {
        let _ = std::fs::remove_file(&tmp);
    }
    Ok(Prepared { dir: (!packaged).then_some(dir), icon })
}

fn base_command(electron: &Path, data: &Path) -> anyhow::Result<std::process::Command> {
    let p = prepare(electron)?;
    let mut cmd = std::process::Command::new(electron);
    if let Some(d) = &p.dir {
        cmd.arg(d);
    }
    cmd.arg(format!("--orquesta-icon={}", p.icon.display())).arg(format!("--orquesta-data={}", data.display()));
    Ok(cmd)
}

pub fn command(url: &str) -> anyhow::Result<tokio::process::Command> {
    let bin = find_electron().ok_or_else(|| {
        anyhow::anyhow!(if cfg!(windows) {
            "no encontré la ventana de Orquesta (Orquesta.exe del instalador). Reinstala o usa «orquesta-core --server»."
        } else {
            "no encontré Electron. Instálalo (p. ej. «sudo pacman -S electron») o usa «orquesta --server»."
        })
    })?;
    let std_cmd = base_command(&bin, &config::state_dir().join("electron-data"))?;
    let mut cmd = tokio::process::Command::from(std_cmd);
    cmd.arg(format!("--orquesta-url={url}")).kill_on_drop(true);
    #[cfg(unix)]
    {
        // Wayland nativo cuando existe (nítido con escalado); si no, X11.
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            cmd.arg("--ozone-platform=wayland").arg("--enable-wayland-ime");
        }
        cmd.env("CHROME_DESKTOP", "orquesta.desktop");
    }
    if let Ok(extra) = std::env::var("ORQUESTA_ELECTRON_ARGS") {
        cmd.args(extra.split_whitespace());
    }
    Ok(cmd)
}

/// Muestra una notificación nativa con un Electron mínimo (sin ventana) y espera. `true` si el usuario la pulsó.
#[allow(dead_code)]
pub fn notify_blocking(title: &str, body: &str) -> bool {
    let Some(bin) = find_electron() else { return false };
    let Ok(mut cmd) = base_command(&bin, &config::state_dir().join("electron-notify-data")) else { return false };
    cmd.arg("--orquesta-notify").arg(format!("--orquesta-title={title}")).arg(format!("--orquesta-body={body}"));
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    cmd.status().map(|s| s.code() == Some(12)).unwrap_or(false)
}

/// Prepara lo que necesita la ventana empaquetada cuando es ella la que arranca (icono) y devuelve su ruta.
#[allow(dead_code)]
pub fn icon_path() -> anyhow::Result<PathBuf> {
    let bin = find_electron().unwrap_or_default();
    Ok(prepare(&bin)?.icon)
}
