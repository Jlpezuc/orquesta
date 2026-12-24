//! Ramas y marcadores de conversación (solo Claude).
//!
//! Una **rama** es una conversación nueva cuyo historial es la copia exacta del `.jsonl` de la conversación de
//! origen tal como estaba en el punto elegido: las mismas líneas, en el mismo orden, hasta la última entrada de
//! ese punto, con el `sessionId` cambiado y sin los metadatos de presentación (títulos, enlaces de PR, historial
//! de archivos del CLI). Al reanudarla con `--resume`, el CLI reconstruye el contexto igual que lo habría hecho
//! en ese momento —incluidas las compactaciones anteriores— y lo que vino después no existe en la copia.
//!
//! No se usa `--fork-session --resume-session-at` del CLI porque solo ve lo posterior a la última compactación:
//! un punto anterior a una compactación falla o llega resumido (comprobado con el CLI 2.1.332).
//!
//! Un **marcador** («respaldar aquí») guarda un mensaje con nombre para volver a él más tarde.
use crate::app::{App, SessionOpts, now};
use crate::{config, history};
use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

pub const ACP_MSG: &str = "Las ramas y los marcadores solo funcionan con conversaciones de Claude: OpenCode y Codex no permiten \
     reanudar una conversación desde un punto exacto.";

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
#[serde(default)]
pub struct Fork {
    /// Conversación de la que salió ("" si se borró y no tenía a su vez origen).
    pub from: String,
    /// Título del origen al crearla (para nombrarlo si el origen ya no existe).
    pub from_title: String,
    /// Última entrada del historial copiada ("" = rama vacía: se editó el primer mensaje).
    pub at: String,
    /// Último mensaje visible heredado: la interfaz marca ahí dónde empieza lo propio de la rama.
    pub anchor: String,
    /// "continue" (después de la respuesta de ese turno) o "edit" (justo antes de ese mensaje del usuario).
    pub mode: String,
    /// Mensaje del usuario de ese punto (recortado).
    pub label: String,
    /// Número de rama dentro de su origen (1, 2…).
    pub n: u32,
    /// Qué se hizo con los archivos al crearla: "keep", "restore" o "worktree".
    pub files: String,
    /// Carpeta de trabajo del origen (si la rama trabaja en otra, el historial heredado nombra rutas de esta).
    pub cwd: String,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
#[serde(default)]
pub struct Mark {
    pub id: String,
    /// Mensaje marcado (uuid del historial, el mismo en vivo).
    pub uuid: String,
    pub name: String,
    /// Texto del mensaje marcado (recortado).
    pub label: String,
    pub t: u64,
}

// ================================================================ lectura del historial

/// Líneas del `.jsonl`: texto original y JSON (Null si la línea no se entiende).
type Lines = Vec<(String, Value)>;

fn load(path: &Path) -> Result<Lines> {
    let text = std::fs::read_to_string(path)?;
    Ok(text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| (l.to_string(), serde_json::from_str(l).unwrap_or(Value::Null)))
        .collect())
}

/// Entrada de la cadena de la conversación principal (no de subagentes).
fn is_chain(v: &Value) -> bool {
    v["uuid"].is_string() && v.get("parentUuid").is_some() && v["isSidechain"] != true
}

/// Texto de un mensaje del usuario escrito por una persona (no resultados de herramientas, avisos ni resúmenes).
fn prompt_text(v: &Value) -> Option<String> {
    if v["type"] != "user" || !is_chain(v) || v["isMeta"] == true || v["isCompactSummary"] == true {
        return None;
    }
    let c = &v["message"]["content"];
    let (text, has_img) = match c {
        Value::String(s) => (s.clone(), false),
        Value::Array(a) => {
            if a.iter().any(|b| b["type"] == "tool_result") {
                return None;
            }
            let t: Vec<&str> = a.iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect();
            (t.join("\n"), a.iter().any(|b| b["type"] == "image"))
        }
        _ => return None,
    };
    let t = text.trim_start();
    const NOT: [&str; 6] = ["<local-command-stdout>", "<local-command-stderr>", "<local-command-caveat>", "<bash-stdout>", "<bash-stderr>", "[Request interrupted"];
    if NOT.iter().any(|p| t.starts_with(p)) || (t.is_empty() && !has_img) {
        return None;
    }
    Some(text)
}

fn is_prompt(v: &Value) -> bool {
    prompt_text(v).is_some()
}

/// Compactación pedida con /compact (empieza un turno propio; la automática ocurre dentro de un turno).
fn is_manual_boundary(v: &Value) -> bool {
    v["type"] == "system" && v["subtype"] == "compact_boundary" && v["compactMetadata"]["trigger"] != "auto"
}

/// Lo que la interfaz dibuja como mensaje (para marcar el corte).
fn is_visible(v: &Value) -> bool {
    is_chain(v) && (v["type"] == "assistant" || is_prompt(v))
}

/// Texto corto de un mensaje para mostrarlo en listas.
fn short_text(v: &Value) -> String {
    let t = prompt_text(v).unwrap_or_else(|| {
        let mut s = String::new();
        for b in v["message"]["content"].as_array().into_iter().flatten() {
            if b["type"] == "text" {
                s.push_str(b["text"].as_str().unwrap_or(""));
                s.push(' ');
            } else if b["type"] == "tool_use" && s.is_empty() {
                s = format!("[{}]", b["name"].as_str().unwrap_or("herramienta"));
            }
        }
        s
    });
    let one = t.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > 90 { format!("{}…", one.chars().take(90).collect::<String>()) } else if one.is_empty() { "(imagen)".into() } else { one }
}

/// Línea de un mensaje por su uuid (los mensajes encolados se muestran con el uuid de su origen).
fn find_line(lines: &Lines, uuid: &str) -> Option<usize> {
    lines.iter().position(|(_, v)| v["uuid"] == uuid && is_chain(v)).or_else(|| {
        lines.iter().position(|(_, v)| v["type"] == "attachment" && v["attachment"]["source_uuid"] == uuid && is_chain(v))
    })
}

/// Punto de corte calculado.
#[derive(Debug, Default)]
struct Point {
    /// Última línea que se copia (None = rama vacía).
    cut: Option<usize>,
    at: String,
    anchor: String,
    label: String,
    /// Mensaje del usuario antes del cual se guardó la foto de archivos que corresponde al punto
    /// (None = el punto es el estado actual: no hubo mensajes después).
    files_before: Option<usize>,
    /// El turno elegido es el último y podría seguir en curso.
    open_turn: bool,
    /// Para «editar y reenviar»: texto e imágenes del mensaje.
    prefill: Option<(String, Vec<Value>)>,
}

/// «continue»: conserva el turno completo del mensaje elegido (hasta justo antes del siguiente mensaje del usuario),
/// así nunca queda una herramienta a medias. «edit»: corta justo antes del mensaje del usuario elegido.
fn locate(lines: &Lines, uuid: &str, mode: &str) -> Result<Point> {
    let i = find_line(lines, uuid).ok_or_else(|| anyhow!("ese mensaje no está en el historial guardado (si acaba de llegar, prueba en un momento)"))?;
    let mut p = Point::default();
    match mode {
        "edit" => {
            let text = prompt_text(&lines[i].1).ok_or_else(|| anyhow!("«Editar y reenviar» se usa en un mensaje tuyo"))?;
            p.cut = (0..i).rev().find(|&j| is_chain(&lines[j].1));
            p.files_before = Some(i);
            let imgs = lines[i].1["message"]["content"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|b| b["type"] == "image" && b["source"]["type"] == "base64")
                .map(|b| json!({"media_type": b["source"]["media_type"], "data": b["source"]["data"]}))
                .collect();
            p.label = short_text(&lines[i].1);
            p.prefill = Some((text, imgs));
        }
        "continue" | "" => {
            let mut last = i;
            p.open_turn = true;
            for (j, (_, v)) in lines.iter().enumerate().skip(i + 1) {
                if !is_chain(v) {
                    continue;
                }
                if is_prompt(v) || is_manual_boundary(v) {
                    p.open_turn = false;
                    break;
                }
                last = j;
            }
            p.cut = Some(last);
            p.files_before = (last + 1..lines.len()).find(|&j| is_prompt(&lines[j].1));
            p.label = (0..=i).rev().find(|&j| is_prompt(&lines[j].1)).map(|j| short_text(&lines[j].1)).unwrap_or_default();
        }
        _ => bail!("modo desconocido (usa continue o edit)"),
    }
    if let Some(c) = p.cut {
        p.at = lines[c].1["uuid"].as_str().unwrap_or("").to_string();
        p.anchor = (0..=c).rev().find(|&j| is_visible(&lines[j].1)).and_then(|j| lines[j].1["uuid"].as_str()).unwrap_or("").to_string();
    }
    Ok(p)
}

/// Metadatos que no se copian: títulos y nombre (la rama tiene el suyo), puentes y enlaces de la sesión original,
/// el historial de archivos del CLI (sus copias van por id de sesión) y el último prompt (el CLI lo reescribe).
const DROP: [&str; 10] = [
    "custom-title", "ai-title", "agent-name", "summary", "bridge-session", "pr-link", "relocated", "file-history-snapshot",
    "file-history-delta", "last-prompt",
];

/// Escribe la copia del historial hasta la línea `cut` con el id nuevo.
fn write_copy(lines: &Lines, cut: usize, new_id: &str, dest: &Path) -> Result<()> {
    let mut out = String::new();
    for (raw, v) in &lines[..=cut] {
        if v.is_null() || DROP.contains(&v["type"].as_str().unwrap_or("")) {
            continue;
        }
        // Solo cambia el id de la sesión (fuera de los textos: ahí las comillas van escapadas y no coinciden).
        let line = match v["sessionId"].as_str() {
            Some(sid) => raw.replace(&format!("\"sessionId\":\"{sid}\""), &format!("\"sessionId\":\"{new_id}\"")),
            None => raw.clone(),
        };
        out.push_str(&line);
        out.push('\n');
    }
    use std::os::unix::fs::PermissionsExt;
    if let Some(dir) = dest.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = dest.with_extension("tmp");
    std::fs::write(&tmp, out)?;
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    std::fs::rename(&tmp, dest)?;
    Ok(())
}

/// "2026-12-13T19:31:05.123Z" → segundos Unix.
fn parse_ts(s: &str) -> Option<u64> {
    let n = |a: usize, b: usize| s.get(a..b)?.parse::<i64>().ok();
    let (y, m, d, hh, mm, ss) = (n(0, 4)?, n(5, 7)?, n(8, 10)?, n(11, 13)?, n(14, 16)?, n(17, 19)?);
    let (y2, m2) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * m2 + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    u64::try_from(days * 86400 + hh * 3600 + mm * 60 + ss).ok()
}

// ================================================================ marcadores

fn marks_store() -> &'static Mutex<HashMap<String, Vec<Mark>>> {
    static S: OnceLock<Mutex<HashMap<String, Vec<Mark>>>> = OnceLock::new();
    S.get_or_init(|| {
        let v = std::fs::read_to_string(config::state_dir().join("marks.json"))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        Mutex::new(v)
    })
}

fn edit_marks<T>(f: impl FnOnce(&mut HashMap<String, Vec<Mark>>) -> T) -> T {
    let mut m = marks_store().lock().unwrap();
    let r = f(&mut m);
    m.retain(|_, v| !v.is_empty());
    let _ = config::write_private(&config::state_dir().join("marks.json"), &serde_json::to_string(&*m).unwrap_or_default());
    r
}

pub fn own_marks(id: &str) -> Vec<Mark> {
    marks_store().lock().unwrap().get(id).cloned().unwrap_or_default()
}

pub fn forget_marks(id: &str) {
    edit_marks(|m| m.remove(id));
}

// ================================================================ operaciones

impl App {
    /// Opciones de una conversación aunque no esté abierta (sin registrarla como abierta).
    pub fn conv_opts(&self, id: &str) -> Result<SessionOpts> {
        if let Some(l) = self.live(id) {
            return Ok(l.st.lock().unwrap().opts.clone());
        }
        if let Some(o) = self.meta.lock().unwrap().get(id).cloned() {
            return Ok(o);
        }
        let it = self.hist.scan(&self.roots()).into_iter().find(|i| i.id == id).ok_or_else(|| anyhow!("no existe esa conversación"))?;
        let mut o = self.opts_from(&json!({}));
        if let Some(c) = it.cwd {
            o.cwd = c;
        }
        if let Some(a) = self.guess_account(id, it.org.as_deref()) {
            o.account = a;
        }
        o.created = it.mtime;
        Ok(o)
    }

    fn claude_history(&self, id: &str) -> Result<(SessionOpts, PathBuf)> {
        let o = self.conv_opts(id)?;
        if self.conv_is_acp(id) || self.account(&o.account).map(|a| a.is_acp()).unwrap_or(false) {
            bail!("{ACP_MSG}");
        }
        let path = history::find(&self.roots(), id).ok_or_else(|| anyhow!("esta conversación todavía no tiene historial guardado"))?;
        Ok((o, path))
    }

    fn fork_of(&self, id: &str) -> Option<Fork> {
        let o = self.live(id).map(|l| l.st.lock().unwrap().opts.clone()).or_else(|| self.meta.lock().unwrap().get(id).cloned());
        o.and_then(|o| o.fork).filter(|f| !f.from.is_empty())
    }

    /// Origen, origen del origen… (sin repetir, por si acaso).
    fn ancestors(&self, id: &str) -> Vec<String> {
        let mut out: Vec<String> = vec![];
        let mut cur = id.to_string();
        while let Some(f) = self.fork_of(&cur) {
            if out.contains(&f.from) || f.from == id || out.len() > 50 {
                break;
            }
            out.push(f.from.clone());
            cur = f.from;
        }
        out
    }

    /// Ramas que salieron directamente de `id`.
    pub fn branch_keys(&self, id: &str) -> Vec<String> {
        let mut v: Vec<(u32, u64, String)> = self
            .meta
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(k, o)| o.fork.as_ref().filter(|f| f.from == id).map(|f| (f.n, o.created, k.clone())))
            .collect();
        v.sort();
        v.into_iter().map(|(_, _, k)| k).collect()
    }

    /// Foto de archivos que corresponde a un punto: la que se guardó antes del siguiente mensaje del usuario.
    fn point_commit(&self, id: &str, lines: &Lines, p: &Point) -> Result<Option<String>> {
        let Some(i) = p.files_before else { return Ok(None) };
        let v = &lines[i].1;
        let uuid = v["uuid"].as_str().unwrap_or("");
        let key: String = prompt_text(v).map(|t| if t.trim().is_empty() { "(imagen)".into() } else { t }).unwrap_or_default().chars().take(120).collect();
        let ts = v["timestamp"].as_str().and_then(parse_ts).unwrap_or(u64::MAX);
        let mut sids = vec![id.to_string()];
        sids.extend(self.ancestors(id));
        let lists: Vec<Vec<Value>> = sids.iter().map(|s| crate::extra::checkpoints(s)).collect();
        let by_uuid = lists.iter().flatten().find(|c| c["uuids"].as_array().is_some_and(|a| a.iter().any(|x| x == uuid)));
        // los puntos anteriores a esta versión no tienen uuid: se buscan por texto y hora
        let by_text = || {
            lists.iter().flatten().filter(|c| c["text"].as_str() == Some(key.as_str()) && c["t"].as_u64().unwrap_or(0) <= ts.saturating_add(5)).max_by_key(|c| c["t"].as_u64())
        };
        match by_uuid.or_else(by_text).and_then(|c| c["commit"].as_str()) {
            Some(c) => Ok(Some(c.to_string())),
            None => bail!(
                "no hay un punto de restauración de archivos para ese momento (solo existen en repositorios git y para \
                 mensajes enviados desde Orquesta): crea la rama dejando los archivos como están"
            ),
        }
    }

    /// Conversación original de la familia de `id` y todas sus ramas (en profundidad).
    fn family(&self, id: &str) -> (String, Vec<String>) {
        let root = self.ancestors(id).last().cloned().unwrap_or_else(|| id.to_string());
        let mut out = vec![];
        let mut stack = vec![root.clone()];
        while let Some(c) = stack.pop() {
            if out.contains(&c) || out.len() > 500 {
                continue;
            }
            stack.extend(self.branch_keys(&c));
            out.push(c);
        }
        (root, out)
    }

    /// Número de la próxima rama (único en toda la familia), título de `from` y nombre por defecto:
    /// «<título de la original> · rama N».
    fn next_branch_name(&self, from: &str) -> (u32, String, String) {
        let (root, fam) = self.family(from);
        let n = fam.iter().filter_map(|k| self.fork_of(k)).map(|f| f.n).max().unwrap_or(0) + 1;
        let title = crate::api::title_of(self, from);
        let root_title = if root == from { title.clone() } else { crate::api::title_of(self, &root) };
        let base = match root_title.rfind(" · rama ") {
            Some(i) if root_title[i + " · rama ".len()..].chars().all(|c| c.is_ascii_digit()) => root_title[..i].to_string(),
            _ => root_title.clone(),
        };
        (n, title, format!("{base} · rama {n}"))
    }

    /// Información de un punto para el diálogo de «nueva rama» (sin crear nada).
    pub fn fork_preview(&self, id: &str, uuid: &str, mode: &str) -> Result<Value> {
        let id = self.own_id(id);
        let (o, path) = self.claude_history(&id)?;
        let lines = load(&path)?;
        let p = locate(&lines, uuid, mode)?;
        let busy = self.live(&id).is_some_and(|l| matches!(l.st.lock().unwrap().status.as_str(), "working" | "permission"));
        let repo = crate::git::root(&config::expand(&o.cwd)).is_some();
        let files = if !repo { json!("norepo") } else {
            match self.point_commit(&id, &lines, &p) {
                Ok(Some(_)) => json!("checkpoint"),
                Ok(None) => json!("current"),
                Err(_) => json!("missing"),
            }
        };
        Ok(json!({
            "label": p.label, "at": p.at, "empty": p.cut.is_none(), "busy": busy, "openTurn": p.open_turn && busy,
            "files": files, "cwd": o.cwd, "worktree": o.worktree, "title": crate::api::title_of(self, &id),
            "name": self.next_branch_name(&id).2,
        }))
    }

    /// Crea una rama de `from` en el mensaje `uuid`. `files`: "keep" (no tocar), "restore" (devolver la carpeta
    /// al estado de ese punto) o "worktree" (carpeta aislada con los archivos de ese punto).
    pub fn fork(self: &Arc<Self>, from: &str, uuid: &str, mode: &str, files: &str, name: Option<&str>) -> Result<Value> {
        let from = self.own_id(from);
        let (src, path) = self.claude_history(&from)?;
        let lines = load(&path)?;
        let p = locate(&lines, uuid, mode)?;
        let busy = self.live(&from).is_some_and(|l| matches!(l.st.lock().unwrap().status.as_str(), "working" | "permission"));
        if busy && p.open_turn {
            bail!("ese turno todavía está en curso: espera a que termine (o interrúmpelo) para ramificar desde ahí");
        }
        if busy && files == "restore" {
            bail!("la conversación de origen está trabajando en esa carpeta: espera a que termine (o interrúmpela) antes de restaurar archivos, o usa un worktree");
        }
        let commit = match files {
            "keep" | "" => None,
            "restore" | "worktree" => self.point_commit(&from, &lines, &p)?,
            _ => bail!("opción de archivos desconocida (keep, restore o worktree)"),
        };
        let (n, from_title, default_name) = self.next_branch_name(&from);
        let name = name.map(str::trim).filter(|n| !n.is_empty()).map(String::from).unwrap_or(default_name);
        let new_id = uuid::Uuid::new_v4().to_string();
        let mut opts = src.clone();
        opts.name = Some(name.clone());
        opts.created = now();
        opts.parent = None; // una rama no es una tarea de un jefe
        opts.engine_id = None;
        opts.want_worktree = false;
        opts.pr = None; // lo sigue la conversación original
        let mut note = String::new();
        match files {
            "restore" => match &commit {
                Some(c) => {
                    crate::extra::restore(&new_id, &src.cwd, c)?;
                    self.emit(json!({"t": "checkpoints", "sid": from}));
                    note = "Archivos restaurados a ese punto (el estado anterior quedó guardado en «Restaurar» de la rama).".into();
                }
                None => note = "Los archivos ya están como en ese punto (no hubo mensajes después).".into(),
            },
            "worktree" => {
                let c = match commit {
                    Some(c) => c,
                    None => crate::extra::snapshot(&src.cwd)?,
                };
                let (work, branch, repo) = crate::git::create_worktree(&src.cwd, &name)?;
                let work_s = work.to_string_lossy().to_string();
                if let Err(e) = crate::extra::restore(&new_id, &work_s, &c) {
                    let _ = crate::git::remove_worktree(&repo.to_string_lossy(), &work_s, &branch);
                    return Err(e);
                }
                crate::setup::prepare(self, &repo, &work_s);
                opts.cwd = work_s.clone();
                opts.worktree = Some(work_s);
                opts.branch = Some(branch.clone());
                opts.repo = Some(repo.to_string_lossy().to_string());
                note = format!("Trabaja en un worktree propio (rama git «{branch}») con los archivos de ese punto.");
            }
            _ => {}
        }
        if let Some(cut) = p.cut {
            let acc = self.account(&opts.account)?;
            let dest = acc.projects_root().join(history::project_dir_name(&opts.cwd)).join(format!("{new_id}.jsonl"));
            write_copy(&lines, cut, &new_id, &dest)?;
        }
        opts.fork = Some(Fork {
            from: from.clone(),
            from_title,
            at: p.at.clone(),
            anchor: p.anchor.clone(),
            mode: if mode == "edit" { "edit".into() } else { "continue".into() },
            label: p.label.clone(),
            n,
            files: if files.is_empty() { "keep".into() } else { files.to_string() },
            // si el origen ya era una rama en otra carpeta, el historial nombra las rutas de la primera
            cwd: src.fork.as_ref().filter(|f| !f.cwd.is_empty() && f.cwd != src.cwd).map(|f| f.cwd.clone()).unwrap_or_else(|| src.cwd.clone()),
        });
        self.meta.lock().unwrap().insert(new_id.clone(), opts);
        self.save_meta();
        self.emit(json!({"t": "history"}));
        self.emit(json!({"t": "branches", "sid": from}));
        let (prefill, images) = p.prefill.unwrap_or_default();
        Ok(json!({"id": new_id, "name": name, "prefill": prefill, "images": images, "note": note}))
    }

    /// uuid del mensaje del usuario del turno `turn` (1 = el primero, -1 = el último).
    pub fn prompt_uuid(&self, id: &str, turn: i64) -> Result<String> {
        let (_, path) = self.claude_history(id)?;
        let lines = load(&path)?;
        let prompts: Vec<&str> = lines.iter().filter(|(_, v)| is_prompt(v)).filter_map(|(_, v)| v["uuid"].as_str()).collect();
        let n = prompts.len() as i64;
        let i = if turn > 0 { turn - 1 } else { n + turn };
        if turn == 0 || i < 0 || i >= n {
            bail!("esa sesión tiene {n} turnos: usa turn entre 1 y {n} (o -1 para el último)");
        }
        Ok(prompts[i as usize].to_string())
    }

    /// Marcador en un mensaje (sin uuid: en el último mensaje guardado).
    pub fn add_mark(&self, id: &str, uuid: Option<&str>, name: &str) -> Result<Mark> {
        let id = self.own_id(id);
        let (_, path) = self.claude_history(&id)?;
        let lines = load(&path)?;
        let i = match uuid.filter(|u| !u.is_empty()) {
            Some(u) => find_line(&lines, u).ok_or_else(|| anyhow!("ese mensaje no está en el historial guardado (si acaba de llegar, prueba en un momento)"))?,
            None => (0..lines.len()).rev().find(|&j| is_visible(&lines[j].1)).ok_or_else(|| anyhow!("la conversación todavía no tiene mensajes"))?,
        };
        let m = Mark {
            id: uuid::Uuid::new_v4().simple().to_string()[..10].to_string(),
            uuid: uuid.filter(|u| !u.is_empty()).map(String::from).unwrap_or_else(|| lines[i].1["uuid"].as_str().unwrap_or("").to_string()),
            name: name.trim().chars().take(80).collect(),
            label: short_text(&lines[i].1),
            t: now(),
        };
        edit_marks(|all| all.entry(id.clone()).or_default().push(m.clone()));
        self.emit(json!({"t": "branches", "sid": id}));
        Ok(m)
    }

    pub fn rename_mark(&self, id: &str, mark: &str, name: &str) -> Result<()> {
        let id = self.own_id(id);
        let ok = edit_marks(|all| match all.get_mut(&id).and_then(|v| v.iter_mut().find(|m| m.id == mark)) {
            Some(m) => {
                m.name = name.trim().chars().take(80).collect();
                true
            }
            None => false,
        });
        if !ok {
            bail!("ese marcador ya no existe");
        }
        self.emit(json!({"t": "branches", "sid": id}));
        Ok(())
    }

    pub fn delete_mark(&self, id: &str, mark: &str) -> Result<()> {
        let id = self.own_id(id);
        edit_marks(|all| {
            if let Some(v) = all.get_mut(&id) {
                v.retain(|m| m.id != mark);
            }
        });
        self.emit(json!({"t": "branches", "sid": id}));
        Ok(())
    }

    /// Marcadores visibles en una conversación: los suyos y los heredados de su origen (la interfaz muestra los
    /// heredados solo si su mensaje forma parte de la copia).
    pub fn marks_view(&self, id: &str) -> Vec<Value> {
        let id = self.own_id(id);
        let mut out: Vec<Value> = own_marks(&id).into_iter().map(|m| json!({"mark": m, "owner": id, "inherited": false})).collect();
        for a in self.ancestors(&id) {
            out.extend(own_marks(&a).into_iter().map(|m| json!({"mark": m, "owner": a, "inherited": true})));
        }
        out
    }

    /// Árbol de ramas al que pertenece `id`: la conversación original y todas sus ramas (en profundidad), cada una
    /// con su punto de origen y sus marcadores.
    pub fn branch_tree(&self, id: &str) -> Value {
        let id = self.own_id(id);
        let root = self.ancestors(&id).last().cloned().unwrap_or_else(|| id.clone());
        let hist: HashMap<String, history::HistItem> = self.hist.scan(&self.roots()).into_iter().map(|i| (i.id.clone(), i)).collect();
        let mut nodes = vec![];
        let mut stack = vec![(root.clone(), 0usize)];
        let mut seen = std::collections::HashSet::new();
        while let Some((cur, depth)) = stack.pop() {
            if !seen.insert(cur.clone()) || nodes.len() > 500 {
                continue;
            }
            let o = self.live(&cur).map(|l| l.st.lock().unwrap().opts.clone()).or_else(|| self.meta.lock().unwrap().get(&cur).cloned());
            let it = hist.get(&cur);
            let status = self.live(&cur).map(|l| l.st.lock().unwrap().status.clone()).unwrap_or_else(|| "closed".into());
            let title = match o.as_ref().and_then(|o| o.name.clone()) {
                Some(n) => n,
                None => match it {
                    Some(it) => crate::extra::shown_title(&cur, it.custom, &it.title),
                    None => crate::extra::shown_title(&cur, false, "(sin mensajes todavía)"),
                },
            };
            nodes.push(json!({
                "id": cur, "depth": depth, "title": title, "fork": o.as_ref().and_then(|o| o.fork.clone()),
                "created": o.as_ref().map(|o| o.created).filter(|c| *c > 0).or(it.map(|i| i.mtime)),
                "mtime": it.map(|i| i.mtime), "exists": it.is_some(), "status": status, "open": self.live(&cur).is_some(),
                "account": o.as_ref().map(|o| o.account.clone()), "cwd": o.as_ref().map(|o| o.cwd.clone()).or(it.and_then(|i| i.cwd.clone())),
                "worktree": o.as_ref().and_then(|o| o.worktree.clone()), "gitBranch": o.as_ref().and_then(|o| o.branch.clone()),
                "marks": own_marks(&cur), "current": cur == id,
            }));
            // en orden de creación (rama 1, rama 2…): se apilan al revés
            for k in self.branch_keys(&cur).into_iter().rev() {
                stack.push((k, depth + 1));
            }
        }
        json!({"root": root, "nodes": nodes})
    }

    /// Al borrar una conversación: sus ramas se borran o pasan a colgar del origen de la borrada.
    pub(crate) fn detach_branches(self: &Arc<Self>, id: &str, delete: bool) -> Result<()> {
        let up = self.fork_of(id).map(|f| f.from).unwrap_or_default();
        let up_title = if up.is_empty() { None } else { Some(crate::api::title_of(self, &up)) };
        for b in self.branch_keys(id) {
            if delete {
                self.delete_conversation_full(&b, true, true)?;
                continue;
            }
            let fix = |o: &mut SessionOpts| {
                if let Some(f) = o.fork.as_mut() {
                    f.from = up.clone();
                    if let Some(t) = &up_title {
                        f.from_title = t.clone();
                    }
                }
            };
            if let Some(o) = self.meta.lock().unwrap().get_mut(&b) {
                fix(o);
            }
            if let Some(l) = self.live(&b) {
                fix(&mut l.st.lock().unwrap().opts);
                self.emit_session(&l);
            }
        }
        self.save_meta();
        forget_marks(id);
        Ok(())
    }

    /// ¿Otra conversación (una rama) trabaja en este mismo worktree?
    pub fn worktree_shared(&self, id: &str, dir: &str) -> bool {
        self.meta.lock().unwrap().iter().any(|(k, o)| k != id && o.worktree.as_deref() == Some(dir))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ln(v: Value) -> (String, Value) {
        (v.to_string(), v)
    }

    fn sample() -> Lines {
        vec![
            ln(json!({"type": "queue-operation", "sessionId": "S"})),
            ln(json!({"type": "user", "uuid": "u1", "parentUuid": null, "sessionId": "S", "message": {"content": "hola"}, "timestamp": "2026-12-13T19:31:05.123Z"})),
            ln(json!({"type": "attachment", "uuid": "a1", "parentUuid": "u1", "sessionId": "S"})),
            ln(json!({"type": "assistant", "uuid": "x1", "parentUuid": "a1", "sessionId": "S", "message": {"content": [{"type": "tool_use", "name": "Bash"}]}})),
            ln(json!({"type": "user", "uuid": "r1", "parentUuid": "x1", "sessionId": "S", "message": {"content": [{"type": "tool_result"}]}})),
            ln(json!({"type": "assistant", "uuid": "x2", "parentUuid": "r1", "sessionId": "S", "message": {"content": [{"type": "text", "text": "listo"}]}})),
            ln(json!({"type": "last-prompt", "leafUuid": "x2", "sessionId": "S"})),
            ln(json!({"type": "custom-title", "customTitle": "T", "sessionId": "S"})),
            ln(json!({"type": "user", "uuid": "u2", "parentUuid": "x2", "sessionId": "S", "message": {"content": [{"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "QUJD"}}, {"type": "text", "text": "y esto"}]}})),
            ln(json!({"type": "assistant", "uuid": "x3", "parentUuid": "u2", "sessionId": "S", "message": {"content": [{"type": "text", "text": "visto"}]}})),
            ln(json!({"type": "system", "subtype": "compact_boundary", "uuid": "c1", "parentUuid": null, "logicalParentUuid": "x3", "sessionId": "S", "compactMetadata": {"trigger": "manual"}})),
            ln(json!({"type": "user", "uuid": "s1", "parentUuid": "c1", "isCompactSummary": true, "sessionId": "S", "message": {"content": "This session is being continued"}})),
            ln(json!({"type": "user", "uuid": "k1", "parentUuid": "s1", "sessionId": "S", "message": {"content": "<command-name>/compact</command-name>"}})),
            ln(json!({"type": "user", "uuid": "k2", "parentUuid": "k1", "sessionId": "S", "message": {"content": "<local-command-stdout>Compacted</local-command-stdout>"}})),
            ln(json!({"type": "user", "uuid": "u3", "parentUuid": "k2", "sessionId": "S", "message": {"content": "sigue"}})),
            ln(json!({"type": "assistant", "uuid": "x4", "parentUuid": "u3", "sessionId": "S", "message": {"content": [{"type": "text", "text": "ok"}]}})),
        ]
    }

    #[test]
    fn continuar_conserva_el_turno_entero() {
        let l = sample();
        for u in ["u1", "x1", "x2"] {
            let p = locate(&l, u, "continue").unwrap();
            assert_eq!(p.at, "x2", "desde {u}");
            assert_eq!(p.anchor, "x2");
            assert_eq!(p.files_before, Some(8));
            assert_eq!(p.label, "hola");
            assert!(!p.open_turn);
        }
        // el turno antes de /compact termina antes de la compactación
        let p = locate(&l, "x3", "continue").unwrap();
        assert_eq!(p.at, "x3");
        assert_eq!(p.files_before, Some(12));
        // el último turno queda abierto
        let p = locate(&l, "x4", "continue").unwrap();
        assert_eq!(p.at, "x4");
        assert!(p.open_turn);
        assert_eq!(p.files_before, None);
    }

    #[test]
    fn editar_corta_antes_del_mensaje() {
        let l = sample();
        let p = locate(&l, "u2", "edit").unwrap();
        assert_eq!(p.at, "x2");
        assert_eq!(p.anchor, "x2");
        let (t, imgs) = p.prefill.unwrap();
        assert_eq!(t, "y esto");
        assert_eq!(imgs[0]["data"], "QUJD");
        let p = locate(&l, "u1", "edit").unwrap();
        assert!(p.cut.is_none());
        assert!(locate(&l, "x2", "edit").is_err());
        assert!(locate(&l, "zz", "continue").is_err());
    }

    #[test]
    fn copia_con_id_nuevo() {
        let l = sample();
        let dir = std::env::temp_dir().join(format!("orq-branch-{}", std::process::id()));
        let dest = dir.join("N.jsonl");
        write_copy(&l, 5, "N", &dest).unwrap();
        let out = std::fs::read_to_string(&dest).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let rows: Vec<Value> = out.lines().map(|x| serde_json::from_str(x).unwrap()).collect();
        assert_eq!(rows.len(), 6);
        assert!(rows.iter().all(|r| r["sessionId"] == "N"));
        assert_eq!(rows.last().unwrap()["uuid"], "x2");
        assert!(!out.contains("custom-title"));
    }

    #[test]
    fn fechas() {
        assert_eq!(parse_ts("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_ts("2026-12-13T19:31:05.123Z"), Some(1797190265));
    }
}
