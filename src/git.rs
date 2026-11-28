//! Git para el panel de cambios: estado, diff, commit, push, PR y worktrees aislados por sesión.
use crate::config;
use crate::platform::NoWindow;
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const MAX_DIFF: usize = 600 * 1024;

fn git(cwd: &Path) -> Command {
    let mut c = Command::new("git");
    c.no_window().arg("-C")
        .arg(cwd)
        .stdin(Stdio::null())
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes")
        .env("LC_ALL", "C");
    c
}

/// Ejecuta git y devuelve stdout; si falla, el error lleva stderr.
fn run(cwd: &Path, args: &[&str]) -> Result<String> {
    let out = git(cwd).args(args).output()?;
    if !out.status.success() {
        let e = String::from_utf8_lossy(&out.stderr).trim().to_string();
        bail!("{}", if e.is_empty() { format!("git {} falló", args.join(" ")) } else { e });
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

fn ok(cwd: &Path, args: &[&str]) -> Option<String> {
    run(cwd, args).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

pub fn root(cwd: &Path) -> Option<PathBuf> {
    ok(cwd, &["rev-parse", "--show-toplevel"]).map(PathBuf::from)
}

fn has_head(cwd: &Path) -> bool {
    ok(cwd, &["rev-parse", "--verify", "-q", "HEAD"]).is_some()
}

fn slug(s: &str) -> String {
    let s: String = s
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let s = s.split('-').filter(|x| !x.is_empty()).collect::<Vec<_>>().join("-");
    let s: String = s.chars().take(32).collect();
    if s.is_empty() { "tarea".into() } else { s.trim_end_matches('-').to_string() }
}

/// Crea un worktree con una rama nueva desde HEAD. Devuelve (carpeta de trabajo, rama, raíz del repo).
pub fn create_worktree(cwd: &str, name: &str) -> Result<(PathBuf, String, PathBuf)> {
    let cwd = config::expand(cwd);
    let repo = root(&cwd).ok_or_else(|| anyhow!("la carpeta no es un repositorio git: no se puede aislar en un worktree"))?;
    if !has_head(&repo) {
        bail!("el repositorio no tiene commits todavía: haz un primer commit para usar worktrees");
    }
    let short: String = uuid::Uuid::new_v4().simple().to_string().chars().take(6).collect();
    let s = slug(name);
    let branch = format!("orquesta/{s}-{short}");
    let repo_name = repo.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "repo".into());
    let dir = config::state_dir().join("worktrees").join(&repo_name).join(format!("{s}-{short}"));
    std::fs::create_dir_all(dir.parent().unwrap())?;
    run(&repo, &["worktree", "add", "-b", &branch, &dir.to_string_lossy(), "HEAD"])?;
    // Si se pidió una subcarpeta del repo, se trabaja en la misma subcarpeta del worktree.
    let sub = cwd.strip_prefix(&repo).map(|p| p.to_path_buf()).unwrap_or_default();
    let work = if sub.as_os_str().is_empty() { dir } else { dir.join(sub) };
    Ok((work, branch, repo))
}

fn parse_numstat(s: &str) -> std::collections::HashMap<String, (i64, i64)> {
    let mut m = std::collections::HashMap::new();
    for line in s.lines() {
        let mut it = line.splitn(3, '\t');
        let (a, d, p) = (it.next().unwrap_or(""), it.next().unwrap_or(""), it.next().unwrap_or(""));
        // renombres: «dir/{viejo => nuevo}» o «viejo => nuevo»
        let path = if let (Some(i), Some(j)) = (p.find('{'), p.find('}')) {
            let inner = &p[i + 1..j];
            let new = inner.split(" => ").last().unwrap_or(inner);
            format!("{}{}{}", &p[..i], new, &p[j + 1..]).replace("//", "/")
        } else {
            p.split(" => ").last().unwrap_or(p).to_string()
        };
        m.insert(path, (a.parse().unwrap_or(-1), d.parse().unwrap_or(-1)));
    }
    m
}

/// Estado del repositorio de una carpeta: rama, remoto, adelantos y archivos cambiados.
pub fn status(cwd: &str) -> Value {
    let cwd = config::expand(cwd);
    let Some(repo) = root(&cwd) else { return json!({"isRepo": false}) };
    let head = has_head(&repo);
    let branch = ok(&repo, &["rev-parse", "--abbrev-ref", "HEAD"]).unwrap_or_else(|| "(sin commits)".into());
    let upstream = ok(&repo, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"]);
    let (mut ahead, mut behind) = (0, 0);
    if upstream.is_some() {
        if let Some(c) = ok(&repo, &["rev-list", "--left-right", "--count", "@{u}...HEAD"]) {
            let mut it = c.split_whitespace();
            behind = it.next().and_then(|x| x.parse().ok()).unwrap_or(0);
            ahead = it.next().and_then(|x| x.parse().ok()).unwrap_or(0);
        }
    }
    let git_dir = ok(&repo, &["rev-parse", "--git-dir"]).unwrap_or_default();
    let common = ok(&repo, &["rev-parse", "--git-common-dir"]).unwrap_or_default();
    let numstat = if head { ok(&repo, &["diff", "HEAD", "--numstat"]).unwrap_or_default() } else { String::new() };
    let counts = parse_numstat(&numstat);
    let mut files = vec![];
    let porcelain = run(&repo, &["status", "--porcelain=v1", "-z", "--untracked-files=all"]).unwrap_or_default();
    let mut parts = porcelain.split('\0');
    while let Some(entry) = parts.next() {
        if entry.len() < 4 {
            continue;
        }
        let (code, path) = (&entry[..2], &entry[3..]);
        if code.starts_with('R') || code.starts_with('C') {
            parts.next(); // origen del renombre
        }
        let st = match code {
            "??" => "nuevo",
            c if c.contains('D') => "borrado",
            c if c.contains('A') => "nuevo",
            c if c.starts_with('R') => "renombrado",
            c if c.contains('U') => "conflicto",
            _ => "modificado",
        };
        let (mut add, del) = counts.get(path).copied().unwrap_or((0, 0));
        if code == "??" {
            let p = repo.join(path);
            add = std::fs::read(&p)
                .ok()
                .filter(|b| b.len() < 4 * 1024 * 1024 && !b.contains(&0))
                .map(|b| b.iter().filter(|c| **c == b'\n').count() as i64)
                .unwrap_or(-1);
        }
        files.push(json!({"path": path, "status": st, "add": add, "del": del}));
        if files.len() >= 2000 {
            break;
        }
    }
    json!({
        "isRepo": true,
        "root": repo,
        "branch": branch,
        "upstream": upstream,
        "ahead": ahead,
        "behind": behind,
        "hasHead": head,
        "remote": ok(&repo, &["remote", "get-url", "origin"]),
        "linkedWorktree": git_dir.contains("/worktrees/") && git_dir != common,
        "files": files,
        "hasGh": config::which("gh").is_some(),
    })
}

/// Diff de la carpeta de trabajo contra HEAD (incluye archivos nuevos). Con `path`, solo ese archivo.
pub fn diff(cwd: &str, path: Option<&str>) -> Result<String> {
    let cwd = config::expand(cwd);
    let repo = root(&cwd).ok_or_else(|| anyhow!("no es un repositorio git"))?;
    let mut out = String::new();
    let mut args: Vec<String> = vec!["diff".into(), "--no-color".into(), "--no-ext-diff".into()];
    if has_head(&repo) {
        args.push("HEAD".into());
    }
    args.push("--".into());
    if let Some(p) = path {
        args.push(p.into());
    }
    let a: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    out.push_str(&run(&repo, &a).unwrap_or_default());
    let untracked = run(&repo, &["ls-files", "--others", "--exclude-standard", "-z"]).unwrap_or_default();
    for f in untracked.split('\0').filter(|f| !f.is_empty()) {
        if path.map(|p| p != f).unwrap_or(false) {
            continue;
        }
        if out.len() > MAX_DIFF {
            break;
        }
        // --no-index sale con código 1 cuando hay diferencias: se usa la salida igual.
        if let Ok(o) = git(&repo).args(["diff", "--no-color", "--no-index", "--", "/dev/null", f]).output() {
            out.push_str(&String::from_utf8_lossy(&o.stdout));
        }
    }
    if out.len() > MAX_DIFF {
        let mut cut = MAX_DIFF;
        while !out.is_char_boundary(cut) {
            cut -= 1;
        }
        out.truncate(cut);
        out.push_str("\n… (diff recortado)\n");
    }
    Ok(out)
}

pub fn commit(cwd: &str, message: &str) -> Result<String> {
    let msg = message.trim();
    if msg.is_empty() {
        bail!("escribe un mensaje para el commit");
    }
    let repo = root(&config::expand(cwd)).ok_or_else(|| anyhow!("no es un repositorio git"))?;
    run(&repo, &["add", "-A"])?;
    let out = run(&repo, &["commit", "-m", msg])?;
    Ok(out.lines().next().unwrap_or("").to_string())
}

pub fn push(cwd: &str) -> Result<String> {
    let repo = root(&config::expand(cwd)).ok_or_else(|| anyhow!("no es un repositorio git"))?;
    if ok(&repo, &["remote"]).is_none() {
        bail!("el repositorio no tiene remoto (origin)");
    }
    let out = git(&repo).args(["push", "-u", "origin", "HEAD"]).output()?;
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    if !out.status.success() {
        bail!("{}", text.trim());
    }
    Ok(text.trim().to_string())
}

/// Sube la rama y crea un pull request con gh. Devuelve la URL.
pub fn pr(cwd: &str, title: &str, body: &str) -> Result<String> {
    let repo = root(&config::expand(cwd)).ok_or_else(|| anyhow!("no es un repositorio git"))?;
    let gh = config::which("gh").ok_or_else(|| anyhow!("falta el CLI gh (GitHub)"))?;
    push(cwd)?;
    let mut cmd = Command::new(gh);
    cmd.no_window().current_dir(&repo).stdin(Stdio::null()).env("GH_PROMPT_DISABLED", "1").args(["pr", "create"]);
    if title.trim().is_empty() {
        cmd.arg("--fill");
    } else {
        cmd.args(["--title", title.trim(), "--body", body]);
    }
    let out = cmd.output()?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if !out.status.success() {
        bail!("{}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(text.lines().last().unwrap_or(&text).to_string())
}

/// Fusiona la rama del worktree en la rama actual del repositorio original (sin fast-forward).
pub fn merge_into(repo: &str, branch: &str) -> Result<String> {
    let repo = PathBuf::from(repo);
    let dirty = run(&repo, &["status", "--porcelain", "--untracked-files=no"])?;
    if !dirty.trim().is_empty() {
        bail!("el repositorio original tiene cambios sin commit: guárdalos antes de fusionar");
    }
    let target = ok(&repo, &["rev-parse", "--abbrev-ref", "HEAD"]).unwrap_or_default();
    match run(&repo, &["merge", "--no-ff", "--no-edit", branch]) {
        Ok(_) => Ok(format!("«{branch}» fusionada en «{target}»")),
        Err(e) => {
            let _ = run(&repo, &["merge", "--abort"]);
            bail!("no se pudo fusionar (se deshizo el intento): {e}")
        }
    }
}

pub fn remove_worktree(repo: &str, dir: &str, branch: &str) -> Result<()> {
    let repo = PathBuf::from(repo);
    run(&repo, &["worktree", "remove", "--force", dir])?;
    // La rama se conserva si tiene trabajo sin fusionar (-d falla en ese caso).
    let _ = run(&repo, &["branch", "-d", branch]);
    Ok(())
}

/// Archivos de una carpeta (relativos) para las menciones con @. Respeta .gitignore si es un repo.
pub fn files(cwd: &str) -> Vec<String> {
    let cwd = config::expand(cwd);
    if root(&cwd).is_some() {
        if let Ok(s) = run(&cwd, &["ls-files", "-co", "--exclude-standard"]) {
            return s.lines().take(20000).map(String::from).collect();
        }
    }
    let mut out = vec![];
    let skip = ["node_modules", "target", ".git", "dist", "build", ".venv", "__pycache__", ".cache"];
    let mut stack = vec![(cwd.clone(), 0)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') && depth == 0 && name != ".github" || skip.contains(&name.as_str()) {
                continue;
            }
            let p = e.path();
            if p.is_dir() {
                if depth < 6 {
                    stack.push((p, depth + 1));
                }
            } else if let Ok(rel) = p.strip_prefix(&cwd) {
                out.push(crate::platform::slash(rel));
                if out.len() >= 5000 {
                    return out;
                }
            }
        }
    }
    out
}
