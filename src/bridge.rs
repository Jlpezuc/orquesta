//! Puentes con programas del escritorio (Thunderbird, ZapZap). Cada uno escucha en un socket Unix privado y
//! habla una línea JSON por petición: `{id, op, args}` → `{id, ok}` o `{id, error}`.
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Nombre del manifiesto de mensajería nativa (Thunderbird ejecuta el binario con su ruta como argumento).
pub const MAIL_HOST: &str = "orquesta_correo";

pub fn socket(name: &str) -> PathBuf {
    crate::api::socket_path().with_file_name(format!("{name}.sock"))
}

/// Una petición a un puente. `Err` con «no responde» si el programa no está abierto o no contesta.
pub fn call(name: &str, op: &str, args: Value, timeout: Duration) -> Result<Value> {
    let mut s = UnixStream::connect(socket(name)).map_err(|_| anyhow!("sin conexión"))?;
    s.set_read_timeout(Some(timeout))?;
    s.set_write_timeout(Some(Duration::from_secs(10)))?;
    writeln!(s, "{}", json!({"id": 1, "op": op, "args": args}))?;
    let mut line = String::new();
    BufReader::new(s).read_line(&mut line).map_err(|_| anyhow!("no respondió a tiempo"))?;
    if line.is_empty() {
        bail!("se cortó la conexión");
    }
    let mut v: Value = serde_json::from_str(&line)?;
    match v["error"].as_str() {
        Some(e) => bail!("{e}"),
        None => Ok(v["ok"].take()),
    }
}

fn write_native(out: &mut impl Write, v: &Value) -> std::io::Result<()> {
    let b = v.to_string();
    out.write_all(&(b.len() as u32).to_ne_bytes())?;
    out.write_all(b.as_bytes())?;
    out.flush()
}

/// Lo lanza Thunderbird (mensajería nativa): une su extensión con el socket `correo.sock`.
pub fn run_mail_host() -> Result<()> {
    type Waiting = Arc<Mutex<HashMap<u64, (Value, UnixStream)>>>;
    let path = socket("correo");
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    let waiting: Waiting = Default::default();
    let stdout = Arc::new(Mutex::new(std::io::stdout()));
    {
        let waiting = waiting.clone();
        std::thread::spawn(move || {
            let mut next = 0u64;
            for conn in listener.incoming().flatten() {
                next += 1000;
                let (waiting, stdout, base) = (waiting.clone(), stdout.clone(), next);
                std::thread::spawn(move || {
                    let Ok(reader) = conn.try_clone() else { return };
                    for (i, line) in BufReader::new(reader).lines().map_while(|l| l.ok()).enumerate() {
                        let Ok(mut v) = serde_json::from_str::<Value>(&line) else { continue };
                        let Ok(back) = conn.try_clone() else { return };
                        let id = base + i as u64;
                        waiting.lock().unwrap().insert(id, (v["id"].clone(), back));
                        v["id"] = json!(id);
                        if write_native(&mut *stdout.lock().unwrap(), &v).is_err() {
                            return;
                        }
                    }
                });
            }
        });
    }
    let mut stdin = std::io::stdin().lock();
    loop {
        let mut len = [0u8; 4];
        if stdin.read_exact(&mut len).is_err() {
            break; // Thunderbird se cerró
        }
        let mut buf = vec![0u8; u32::from_ne_bytes(len) as usize];
        stdin.read_exact(&mut buf)?;
        let Ok(mut v) = serde_json::from_slice::<Value>(&buf) else { continue };
        let Some(id) = v["id"].as_u64() else { continue };
        if let Some((orig, mut conn)) = waiting.lock().unwrap().remove(&id) {
            v["id"] = orig;
            let _ = writeln!(conn, "{v}");
        }
    }
    // el socket no se borra: otra instancia de Thunderbird puede haber creado ya el suyo con el mismo nombre
    Ok(())
}
