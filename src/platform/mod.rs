//! Todo lo que cambia entre sistemas operativos (Linux y Windows) vive aquí: permisos de archivos, procesos,
//! señales, abrir archivos/carpetas/terminales, avisos del escritorio, papelera, capturas y arranque del núcleo.
//! El resto del código llama a estas funciones y no usa `libc`, `cfg(unix)` ni comandos propios de un sistema.
//!
//! * `unix.rs`: Linux (y otros Unix). Es el comportamiento de siempre.
//! * `windows.rs`: Windows 10/11.
use std::path::{Path, PathBuf};

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::*;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

/// `Command` sin ventana de consola. En Windows evita que cada `git` o `claude` lanzado desde el núcleo (que no
/// tiene consola propia) parpadee una ventana; en Linux no hace nada.
pub trait NoWindow {
    fn no_window(&mut self) -> &mut Self;
}

/// Nombre del sistema para la interfaz y la API: `linux`, `windows` o `macos`.
pub fn name() -> &'static str {
    if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    }
}

/// Las pruebas automáticas apagan los avisos del escritorio con `ORQUESTA_NO_NOTIFY=1`.
pub fn notifications_off() -> bool {
    std::env::var_os("ORQUESTA_NO_NOTIFY").is_some()
}

/// Mensaje cuando algo pide sudo en un sistema que no lo tiene.
pub const NO_SUDO: &str = "sudo no existe en Windows: esta función no está disponible";

/// Ruta como la entiende la interfaz web: siempre con `/` (en Windows `C:/Users/…`).
pub fn slash(p: &Path) -> String {
    slash_str(&simplify(p).to_string_lossy())
}

pub fn slash_str(s: &str) -> String {
    if cfg!(windows) { s.replace('\\', "/") } else { s.to_string() }
}

/// Quita el prefijo `\\?\` que deja `canonicalize` en Windows (los programas externos no siempre lo entienden).
pub fn simplify(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    if cfg!(windows) {
        if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{rest}"));
        }
        if let Some(rest) = s.strip_prefix(r"\\?\") {
            return PathBuf::from(rest);
        }
    }
    p.to_path_buf()
}

/// (año·día, hora, minuto, día de la semana 0=domingo) en hora local.
pub fn local_time(t: u64) -> (i64, u32, u32, u32) {
    use chrono::{Datelike, Local, TimeZone, Timelike};
    let dt = Local.timestamp_opt(t as i64, 0).single().unwrap_or_else(|| Local.timestamp_opt(0, 0).unwrap());
    (
        (dt.year() as i64 - 1900) * 400 + dt.ordinal0() as i64,
        dt.hour(),
        dt.minute(),
        dt.weekday().num_days_from_sunday(),
    )
}

/// Parte del nombre del canal de la API local que depende de la carpeta de estado (pruebas aisladas).
#[allow(dead_code)]
pub fn short_hash(s: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.to_lowercase().bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{:08x}", h & 0xffff_ffff)
}

/// Se puede cumplir: ¿existe ya `bin` como ejecutable en alguna forma (con `.exe`, `.cmd`… en Windows)?
#[allow(dead_code)]
pub fn exe_candidates(bin: &Path) -> Vec<PathBuf> {
    let mut v = vec![bin.to_path_buf()];
    if cfg!(windows) && bin.extension().is_none() {
        for ext in ["exe", "cmd", "bat", "com"] {
            let mut s = bin.as_os_str().to_os_string();
            s.push(".");
            s.push(ext);
            v.push(PathBuf::from(s));
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_time_matches_clock() {
        let (_, h, m, wd) = local_time(0);
        assert!(h < 24 && m < 60 && wd < 7);
    }

    #[test]
    fn slash_keeps_unix_paths() {
        assert_eq!(slash_str("/home/x/y"), "/home/x/y");
    }

    #[test]
    fn hash_is_stable() {
        assert_eq!(short_hash("A"), short_hash("a"));
        assert_ne!(short_hash("a"), short_hash("b"));
    }
}
