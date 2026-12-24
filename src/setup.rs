//! Preparación de los worktrees: copia los archivos ignorados por git que hacen falta (.env…) y ejecuta el
//! comando de instalación del proyecto. La configuración es de este equipo, nunca del repositorio: así
//! clonar un repo ajeno no puede hacer que Orquesta ejecute nada.
use crate::app::App;
use crate::config::{self, Project};
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::Write;
use std::os::unix::process::CommandExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Lo que se copia si el proyecto no dice otra cosa ni tiene `.worktreeinclude`.
pub const DEFAULT_COPY: &str = ".env\n.env.*\n";
const TIMEOUT: Duration = Duration::from_secs(30 * 60);
const END: &str = "[orquesta] terminado con código ";
/// Carpetas de dependencias: un patrón como «.env» no debe rebuscar dentro (sí si el patrón las nombra).
const HEAVY: [&str; 7] = ["node_modules", "target", ".venv", "venv", "dist", "build", ".cache"];

/// Carpetas en preparación y el grupo de procesos de su comando.
fn running() -> &'static Mutex<HashMap<PathBuf, i32>> {
    static R: OnceLock<Mutex<HashMap<PathBuf, i32>>> = OnceLock::new();
    R.get_or_init(Default::default)
}

fn base() -> PathBuf {
    config::state_dir().join("worktrees")
}

/// Raíz del worktree al que pertenece una carpeta (`worktrees/<repo>/<nombre>`), si lo creó Orquesta.
pub fn root_of(dir: &str) -> Option<PathBuf> {
    let base = base();
    let rel = Path::new(dir).strip_prefix(&base).ok()?;
    let mut it = rel.components();
    match (it.next()?, it.next()?) {
        (Component::Normal(a), Component::Normal(b)) => Some(base.join(a).join(b)),
        _ => None,
    }
}

fn log_path(root: &Path) -> PathBuf {
    let mut n = root.file_name().unwrap_or_default().to_os_string();
    n.push(".preparacion.log");
    root.with_file_name(n)
}

fn project(app: &App, repo: &Path) -> Option<Project> {
    let main = crate::git::main_root(repo).unwrap_or_else(|| repo.to_path_buf());
    app.cfg.read().unwrap().projects.get(&*main.to_string_lossy()).cloned()
}

/// Configuración de un repositorio, con lo que se usará de verdad y sugerencias para el formulario.
pub fn get(app: &App, cwd: &str) -> Result<Value> {
    let repo = crate::git::main_root(&config::expand(cwd)).ok_or_else(|| anyhow!("la carpeta no es un repositorio git"))?;
    let p = app.cfg.read().unwrap().projects.get(&*repo.to_string_lossy()).cloned();
    let include = repo.join(".worktreeinclude").is_file();
    Ok(json!({
        "repo": repo,
        "copy": p.as_ref().and_then(|p| p.copy.clone()),
        "setup": p.map(|p| p.setup).unwrap_or_default(),
        "include": include,
        "defaultCopy": DEFAULT_COPY,
        "suggested": suggest(&repo),
    }))
}

pub fn save(app: &App, cwd: &str, copy: Option<String>, setup: &str) -> Result<()> {
    let repo = crate::git::main_root(&config::expand(cwd)).ok_or_else(|| anyhow!("la carpeta no es un repositorio git"))?;
    let key = repo.to_string_lossy().to_string();
    let p = Project { copy, setup: setup.trim().to_string() };
    let mut cfg = app.cfg.write().unwrap();
    if p.copy.is_none() && p.setup.is_empty() {
        cfg.projects.remove(&key);
    } else {
        cfg.projects.insert(key, p);
    }
    cfg.save()
}

/// Comando de instalación habitual según los archivos del repositorio (solo se propone, no se ejecuta).
fn suggest(repo: &Path) -> Option<&'static str> {
    [
        ("pnpm-lock.yaml", "pnpm install --frozen-lockfile"),
        ("bun.lock", "bun install --frozen-lockfile"),
        ("bun.lockb", "bun install --frozen-lockfile"),
        ("yarn.lock", "yarn install --frozen-lockfile"),
        ("package-lock.json", "npm ci"),
        ("package.json", "npm install"),
        ("uv.lock", "uv sync"),
        ("poetry.lock", "poetry install"),
        ("requirements.txt", "python -m venv .venv && .venv/bin/pip install -r requirements.txt"),
        ("composer.lock", "composer install"),
        ("Gemfile.lock", "bundle install"),
    ]
    .into_iter()
    .find(|(f, _)| repo.join(f).is_file())
    .map(|(_, c)| c)
}

/// Copia al worktree los archivos ignorados por git que coinciden con los patrones (sintaxis de .gitignore).
/// No pisa nada que ya exista. Devuelve las rutas copiadas.
pub fn copy_ignored(repo: &Path, root: &Path, patterns: &str) -> Result<Vec<String>> {
    if patterns.lines().all(|l| l.trim().is_empty() || l.trim_start().starts_with('#')) {
        return Ok(vec![]);
    }
    let heavy: Vec<&str> = HEAVY.into_iter().filter(|h| !patterns.contains(h)).collect();
    let mut copied = vec![];
    for rel in crate::git::ignored_matching(repo, patterns)? {
        let p = Path::new(&rel);
        if p.is_absolute() || p.components().any(|c| !matches!(c, Component::Normal(_))) {
            continue;
        }
        if p.components().any(|c| heavy.iter().any(|h| c.as_os_str() == *h)) {
            continue;
        }
        let (from, to) = (repo.join(p), root.join(p));
        if to.symlink_metadata().is_ok() {
            continue;
        }
        if let Some(d) = to.parent() {
            std::fs::create_dir_all(d)?;
        }
        let meta = from.symlink_metadata()?;
        if meta.file_type().is_symlink() {
            std::os::unix::fs::symlink(std::fs::read_link(&from)?, &to)?;
        } else if meta.is_file() {
            std::fs::copy(&from, &to)?; // conserva los permisos y clona sin ocupar en btrfs/xfs
        } else {
            continue;
        }
        copied.push(rel);
    }
    Ok(copied)
}

/// Prepara un worktree recién creado. La copia es inmediata; el comando corre en segundo plano.
pub fn prepare(app: &Arc<App>, repo: &Path, dir: &str) {
    let Some(root) = root_of(dir) else { return };
    let p = project(app, repo).unwrap_or_default();
    let patterns = p.copy.unwrap_or_else(|| {
        std::fs::read_to_string(repo.join(".worktreeinclude")).unwrap_or_else(|_| DEFAULT_COPY.into())
    });
    let mut head = match copy_ignored(repo, &root, &patterns) {
        Ok(v) if v.is_empty() => String::new(),
        Ok(v) => {
            let more = v.len().saturating_sub(30);
            let list: String = v.iter().take(30).map(|f| format!("  {f}\n")).collect();
            format!("Copiados del repositorio original:\n{list}{}", if more > 0 { format!("  … y {more} más\n") } else { String::new() })
        }
        Err(e) => format!("No se pudieron copiar los archivos ignorados: {e}\n"),
    };
    let failed = head.starts_with("No se");
    if p.setup.is_empty() {
        if !head.is_empty() {
            head.push_str(&format!("{END}{}\n", if failed { 1 } else { 0 }));
            let _ = config::write_private(&log_path(&root), &head);
        }
        return;
    }
    if let Err(e) = run(app, repo, &root, &p.setup, &head) {
        let _ = config::write_private(&log_path(&root), &format!("{head}{e}\n{END}1\n"));
    }
}

fn run(app: &Arc<App>, repo: &Path, root: &Path, setup: &str, head: &str) -> Result<()> {
    let log = log_path(root);
    config::write_private(&log, &format!("{head}$ {setup}\n"))?;
    let file = std::fs::OpenOptions::new().append(true).open(&log)?;
    let mut r = running().lock().unwrap();
    if r.contains_key(root) {
        bail!("la preparación ya está en marcha");
    }
    let sh = config::which("bash").unwrap_or_else(|| "/bin/sh".into());
    let mut child = Command::new(sh)
        .args(["-c", setup])
        .current_dir(root)
        .env("ORQUESTA_REPO", repo)
        .env("CI", "1") // sin preguntas interactivas
        .stdin(Stdio::null())
        .stdout(file.try_clone()?)
        .stderr(file)
        .process_group(0)
        .spawn()?;
    let pid = child.id() as i32;
    r.insert(root.to_path_buf(), pid);
    drop(r);
    let (app, root) = (app.clone(), root.to_path_buf());
    std::thread::spawn(move || {
        let t0 = Instant::now();
        let code = loop {
            match child.try_wait() {
                Ok(Some(s)) => break s.code().unwrap_or(-1),
                Ok(None) if t0.elapsed() > TIMEOUT => {
                    unsafe { libc::killpg(pid, libc::SIGKILL) };
                    let _ = child.wait();
                    break 124;
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(200)),
                Err(_) => break -1,
            }
        };
        if let Ok(mut f) = std::fs::OpenOptions::new().append(true).open(log_path(&root)) {
            let _ = write!(f, "\n{END}{code}\n");
        }
        running().lock().unwrap().remove(&root);
        // en una variable aparte: dentro del `for` el candado duraría todo el bucle y emit_session lo necesita
        let open: Vec<_> = app.sessions.lock().unwrap().values().cloned().collect();
        for l in open {
            let dir = l.st.lock().unwrap().opts.worktree.clone();
            if dir.and_then(|d| root_of(&d)).as_deref() == Some(&*root) {
                app.emit_session(&l);
            }
        }
    });
    Ok(())
}

/// Vuelve a ejecutar la preparación (tras cambiar el comando o si falló).
pub fn again(app: &Arc<App>, repo: &str, dir: &str) -> Result<()> {
    let root = root_of(dir).ok_or_else(|| anyhow!("esta sesión no usa un worktree de Orquesta"))?;
    if running().lock().unwrap().contains_key(&root) {
        bail!("la preparación ya está en marcha");
    }
    prepare(app, Path::new(repo), &root.to_string_lossy());
    Ok(())
}

/// Estado de la preparación: «running», «ok», «error» (con `code`) o nada si no la hubo.
pub fn status(dir: &str) -> Option<Value> {
    let root = root_of(dir)?;
    if running().lock().unwrap().contains_key(&root) {
        return Some(json!({"status": "running"}));
    }
    let text = tail(&log_path(&root), 400)?;
    let code = text.trim_end().lines().last().and_then(|l| l.strip_prefix(END)).and_then(|c| c.parse::<i32>().ok());
    Some(match code {
        Some(0) => json!({"status": "ok"}),
        Some(c) => json!({"status": "error", "code": c}),
        None => json!({"status": "error", "code": null}), // Orquesta se cerró a medias
    })
}

fn tail(p: &Path, n: u64) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(p).ok()?;
    let len = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(len.saturating_sub(n))).ok()?;
    let mut b = vec![];
    f.read_to_end(&mut b).ok()?;
    Some(String::from_utf8_lossy(&b).to_string())
}

pub fn log(dir: &str) -> Option<String> {
    tail(&log_path(&root_of(dir)?), 64 * 1024)
}

/// Lo que debe saber el agente si hay un comando de preparación.
pub fn note(app: &App, repo: &str, dir: &str) -> String {
    let Some(root) = root_of(dir) else { return String::new() };
    let Some(p) = project(app, Path::new(repo)).filter(|p| !p.setup.is_empty()) else { return String::new() };
    format!(
        " Al crear el worktree, Orquesta ejecuta en segundo plano su comando de preparación (`{}`). Su salida está en {} y al acabar \
         añade la línea «{END}N». Antes de compilar, probar o instalar dependencias comprueba que terminó (0 = bien); mientras tanto \
         puedes leer y editar.",
        p.setup.replace('`', "'"),
        log_path(&root).display()
    )
}

/// Al eliminar el worktree: detiene lo que siga corriendo y borra el registro.
pub fn forget(dir: &str) {
    let Some(root) = root_of(dir) else { return };
    let pid = running().lock().unwrap().get(&root).copied();
    if let Some(pid) = pid {
        unsafe { libc::killpg(pid, libc::SIGKILL) };
        for _ in 0..25 {
            if !running().lock().unwrap().contains_key(&root) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    let _ = std::fs::remove_file(log_path(&root));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(dir: &Path, c: &str) {
        assert!(Command::new("sh").args(["-c", c]).current_dir(dir).status().unwrap().success(), "{c}");
    }

    #[test]
    fn copia_solo_lo_ignorado_que_coincide() {
        let t = std::env::temp_dir().join(format!("orq-setup-{}", uuid::Uuid::new_v4()));
        let (a, b) = (t.join("a"), t.join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(b.join("sub")).unwrap();
        sh(&a, "git init -q && printf '.env*\\nnode_modules\\nsecreto/\\n*.log\\n' > .gitignore && mkdir -p sub node_modules/x secreto 'con espacio'");
        sh(&a, "echo 1 > .env; echo 2 > sub/.env.local; echo 3 > node_modules/x/.env; echo 4 > secreto/k; echo 5 > a.log; echo 6 > 'con espacio/.env'; echo 7 > visible.env");
        std::fs::write(b.join("sub/.env.local"), "mío").unwrap();
        let mut v = copy_ignored(&a, &b, DEFAULT_COPY).unwrap();
        v.sort();
        assert_eq!(v, [".env", "con espacio/.env"]);
        assert_eq!(std::fs::read_to_string(b.join("sub/.env.local")).unwrap(), "mío", "no pisa lo que ya existe");
        let mut v = copy_ignored(&a, &b, "node_modules\nsecreto/\nvisible.env\n").unwrap();
        v.sort();
        assert_eq!(v, ["node_modules/x/.env", "secreto/k"], "visible.env no está ignorado: ya viene con git o no toca");
        assert!(copy_ignored(&a, &b, "# nada\n\n").unwrap().is_empty());
        std::fs::remove_dir_all(t).unwrap();
    }
}
