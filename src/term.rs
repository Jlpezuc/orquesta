//! Terminales integradas: una shell real (PTY) por pestaña, que vive en el núcleo.
//! Siguen corriendo aunque se cierre la ventana; al reconectar se reenvía lo último que mostraron.
use anyhow::{Result, anyhow};
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use tokio::sync::broadcast;

const SCROLLBACK: usize = 512 * 1024;

pub struct Term {
    pub id: String,
    pub owner: String,
    pub cwd: String,
    pub title: String,
    pub created: u64,
    master: Mutex<Box<dyn MasterPty + Send>>,
    writer: Mutex<Box<dyn Write + Send>>,
    child: Mutex<Box<dyn Child + Send + Sync>>,
    buf: Mutex<VecDeque<u8>>,
    pub tx: broadcast::Sender<Vec<u8>>,
    pub alive: AtomicBool,
    /// Enlace que mostró el programa (la URL de inicio de sesión), para abrirlo desde la interfaz.
    pub link: Mutex<Option<String>>,
}

fn terms() -> &'static Mutex<HashMap<String, Arc<Term>>> {
    static T: OnceLock<Mutex<HashMap<String, Arc<Term>>>> = OnceLock::new();
    T.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn get(id: &str) -> Option<Arc<Term>> {
    terms().lock().unwrap().get(id).cloned()
}

/// Abre una shell en `cwd`. `owner` es la sesión a la que pertenece la pestaña.
pub fn create(app: Arc<crate::app::App>, owner: &str, cwd: &str, cols: u16, rows: u16) -> Result<Arc<Term>> {
    let dir = crate::config::expand(cwd);
    if !dir.is_dir() {
        anyhow::bail!("la carpeta no existe: {}", dir.display());
    }
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/bash".into());
    let mut cmd = CommandBuilder::new(&shell);
    cmd.cwd(&dir);
    cmd.env_remove("CLAUDECODE");
    cmd.env_remove("CLAUDE_CODE_ENTRYPOINT");
    let name = shell.rsplit('/').next().unwrap_or("shell").to_string();
    spawn(app, owner, cmd, &name, cols, rows, None)
}

/// Al terminar el programa se llama con todo lo que mostró.
pub type OnExit = Box<dyn FnOnce(Vec<u8>) + Send>;

/// Ejecuta un programa concreto (p. ej. `claude auth login`) en una PTY que la interfaz muestra como terminal.
pub fn spawn(app: Arc<crate::app::App>, owner: &str, mut cmd: CommandBuilder, title: &str, cols: u16, rows: u16, on_exit: Option<OnExit>) -> Result<Arc<Term>> {
    let pair = native_pty_system().openpty(PtySize { rows: rows.max(2), cols: cols.max(10), pixel_width: 0, pixel_height: 0 })?;
    cmd.env("TERM", "xterm-256color");
    cmd.env("COLORTERM", "truecolor");
    let cwd = cmd.get_cwd().map(|c| c.to_string_lossy().to_string()).unwrap_or_default();
    let child = pair.slave.spawn_command(cmd)?;
    drop(pair.slave);
    let mut reader = pair.master.try_clone_reader()?;
    let writer = pair.master.take_writer()?;
    let id = uuid::Uuid::new_v4().simple().to_string();
    let (tx, _) = broadcast::channel(1024);
    let t = Arc::new(Term {
        id: id.clone(),
        owner: owner.to_string(),
        cwd,
        title: title.to_string(),
        created: crate::app::now(),
        master: Mutex::new(pair.master),
        writer: Mutex::new(writer),
        child: Mutex::new(child),
        buf: Mutex::new(VecDeque::new()),
        tx,
        alive: AtomicBool::new(true),
        link: Mutex::new(None),
    });
    terms().lock().unwrap().insert(id.clone(), t.clone());
    let tc = t.clone();
    std::thread::spawn(move || {
        let mut chunk = [0u8; 16 * 1024];
        loop {
            match reader.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let data = chunk[..n].to_vec();
                    let link = {
                        let mut b = tc.buf.lock().unwrap();
                        b.extend(&data);
                        let extra = b.len().saturating_sub(SCROLLBACK);
                        b.drain(..extra);
                        // primer enlace (OSC 8) que muestre el programa: la URL para iniciar sesión
                        let mut l = tc.link.lock().unwrap();
                        if l.is_none() && b.len() < 256 * 1024 {
                            *l = first_link(b.make_contiguous());
                            l.clone()
                        } else {
                            None
                        }
                    };
                    let _ = tc.tx.send(data);
                    if link.is_some() {
                        app.emit(json!({"t": "terms", "owner": tc.owner}));
                    }
                }
            }
        }
        tc.alive.store(false, Ordering::Relaxed);
        let code = tc.child.lock().unwrap().wait().map(|s| s.exit_code()).unwrap_or(1);
        let end = if on_exit.is_some() {
            format!("\r\n\x1b[2m[terminó{}]\x1b[0m\r\n", if code == 0 { String::new() } else { format!(" con código {code}") })
        } else {
            "\r\n\x1b[2m[la shell terminó]\x1b[0m\r\n".to_string()
        };
        let _ = tc.tx.send(end.into_bytes());
        // si la cerraron a mano (term_kill la quita de la lista) no hay nada que rematar
        if let Some(f) = on_exit.filter(|_| get(&tc.id).is_some()) {
            f(tc.scrollback());
        }
        app.emit(json!({"t": "terms", "owner": tc.owner}));
    });
    Ok(t)
}

/// Busca el primer hipervínculo OSC 8 (`ESC ] 8 ; params ; URL BEL|ST`) con http(s).
fn first_link(b: &[u8]) -> Option<String> {
    let s = String::from_utf8_lossy(b);
    let mut rest = &s[..];
    while let Some(i) = rest.find("\x1b]8;") {
        rest = &rest[i + 4..];
        let Some(j) = rest.find(';') else { break };
        let after = &rest[j + 1..];
        let end = after.find(['\x07', '\x1b']).unwrap_or(after.len());
        let url = &after[..end];
        if url.starts_with("https://") || url.starts_with("http://") {
            return Some(url.to_string());
        }
    }
    None
}

/// Quita las secuencias de escape y deja el texto (los saltos de cursor cuentan como espacio).
pub fn plain(b: &[u8]) -> String {
    let s = String::from_utf8_lossy(b);
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\x1b' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('[') => {
                // CSI: parámetros hasta una letra final
                while let Some(&x) = it.peek() {
                    it.next();
                    if ('@'..='~').contains(&x) {
                        if x == 'G' || x == 'C' || x == 'H' {
                            out.push(' ');
                        }
                        break;
                    }
                }
            }
            Some(']') => {
                // OSC: hasta BEL o ESC \\
                while let Some(x) = it.next() {
                    if x == '\x07' {
                        break;
                    }
                    if x == '\x1b' {
                        it.next();
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

impl Term {
    pub fn write(&self, data: &[u8]) -> Result<()> {
        let mut w = self.writer.lock().unwrap();
        w.write_all(data)?;
        w.flush()?;
        Ok(())
    }

    pub fn resize(&self, cols: u16, rows: u16) -> Result<()> {
        self.master
            .lock()
            .unwrap()
            .resize(PtySize { rows: rows.max(2), cols: cols.max(10), pixel_width: 0, pixel_height: 0 })
            .map_err(|e| anyhow!("{e}"))
    }

    /// Lo que la terminal mostró últimamente (para pintar al reconectar).
    pub fn scrollback(&self) -> Vec<u8> {
        self.buf.lock().unwrap().iter().copied().collect()
    }

    pub fn json(&self) -> Value {
        json!({"id": self.id, "owner": self.owner, "cwd": self.cwd, "title": self.title,
               "created": self.created, "alive": self.alive.load(Ordering::Relaxed),
               "link": self.link.lock().unwrap().clone()})
    }
}

pub fn list(owner: &str) -> Vec<Value> {
    let mut v: Vec<Arc<Term>> = terms().lock().unwrap().values().filter(|t| t.owner == owner).cloned().collect();
    v.sort_by_key(|t| t.created);
    v.iter().map(|t| t.json()).collect()
}

pub fn kill(id: &str) {
    if let Some(t) = terms().lock().unwrap().remove(id) {
        let _ = t.child.lock().unwrap().kill();
    }
}

/// Al salir de Orquesta se cierran todas las shells.
pub fn kill_all() {
    let all: Vec<Arc<Term>> = terms().lock().unwrap().drain().map(|(_, t)| t).collect();
    for t in all {
        let _ = t.child.lock().unwrap().kill();
    }
}
