//! Lectura de las conversaciones que el CLI guarda en <config>/projects/<carpeta>/<id>.jsonl.
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

#[derive(Clone, Serialize, Debug)]
pub struct HistItem {
    pub id: String,
    pub path: PathBuf,
    pub cwd: Option<String>,
    pub title: String,
    pub mtime: u64,
    pub size: u64,
    pub org: Option<String>,
    /// el título lo puso el usuario (/rename en el CLI): no se reemplaza por uno automático
    pub custom: bool,
}

#[derive(Default)]
pub struct HistCache {
    items: Mutex<HashMap<PathBuf, (u64, u64, HistItem)>>,
}

const HEAD: u64 = 512 * 1024;
const TAIL: u64 = 256 * 1024;

pub fn user_text(msg: &Value) -> Option<String> {
    let c = msg.get("content")?;
    if let Some(s) = c.as_str() {
        return Some(s.to_string());
    }
    let mut out = String::new();
    for b in c.as_array()? {
        if b.get("type").and_then(|t| t.as_str()) == Some("text") {
            if let Some(t) = b.get("text").and_then(|t| t.as_str()) {
                out.push_str(t);
            }
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

fn clean_title(s: &str) -> String {
    let one: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut t: String = one.chars().take(90).collect();
    if one.chars().count() > 90 {
        t.push('…');
    }
    t
}

fn scan_lines(buf: &[u8], skip_first: bool, f: &mut dyn FnMut(&Value)) {
    let mut first = true;
    for line in buf.split(|b| *b == b'\n') {
        if first && skip_first {
            first = false;
            continue;
        }
        first = false;
        if line.is_empty() {
            continue;
        }
        if let Ok(v) = serde_json::from_slice::<Value>(line) {
            f(&v);
        }
    }
}

fn parse(path: &Path, size: u64, mtime: u64) -> Option<HistItem> {
    let id = path.file_stem()?.to_str()?.to_string();
    let mut file = std::fs::File::open(path).ok()?;
    let mut head = Vec::new();
    (&mut file).take(HEAD).read_to_end(&mut head).ok()?;
    let mut cwd = None;
    let mut first_prompt = None;
    let mut title = None;
    let mut org = None;
    let mut custom = false;
    let mut visit = |v: &Value| {
        let t = v.get("type").and_then(|t| t.as_str()).unwrap_or("");
        if cwd.is_none() {
            if let Some(c) = v.get("cwd").and_then(|c| c.as_str()) {
                cwd = Some(crate::platform::slash_str(c));
            }
        }
        match t {
            "user" if first_prompt.is_none() => {
                if v.get("isMeta").and_then(|m| m.as_bool()) == Some(true) {
                    return;
                }
                if let Some(txt) = v.get("message").and_then(user_text) {
                    let tt = txt.trim();
                    if !tt.is_empty() && !tt.starts_with('<') {
                        first_prompt = Some(clean_title(tt));
                    }
                }
            }
            "custom-title" => {
                title = v.get("customTitle").and_then(|x| x.as_str()).map(clean_title);
                custom = title.is_some();
            }
            "ai-title" | "summary" if title.is_none() => {
                title = v
                    .get("aiTitle")
                    .or_else(|| v.get("summary"))
                    .and_then(|x| x.as_str())
                    .map(clean_title);
            }
            "session-owner" => {
                org = v.get("organizationUuid").and_then(|x| x.as_str()).map(String::from);
            }
            _ => {}
        }
    };
    scan_lines(&head, false, &mut visit);
    if size > HEAD {
        let start = size.saturating_sub(TAIL).max(HEAD);
        let mut tail = Vec::new();
        if file.seek(SeekFrom::Start(start)).is_ok() {
            let _ = (&mut file).take(TAIL).read_to_end(&mut tail);
            scan_lines(&tail, true, &mut visit);
        }
    }
    if cwd.is_none() && first_prompt.is_none() && title.is_none() {
        return None;
    }
    Some(HistItem {
        id,
        path: path.to_path_buf(),
        cwd,
        title: title.or(first_prompt).unwrap_or_else(|| "(sin título)".into()),
        mtime,
        size,
        org,
        custom,
    })
}

impl HistCache {
    pub fn scan(&self, roots: &[PathBuf]) -> Vec<HistItem> {
        let mut out: HashMap<String, HistItem> = HashMap::new();
        let mut cache = self.items.lock().unwrap();
        for root in roots {
            let Ok(dirs) = std::fs::read_dir(root) else { continue };
            for d in dirs.flatten() {
                let Ok(files) = std::fs::read_dir(d.path()) else { continue };
                for f in files.flatten() {
                    let p = f.path();
                    if p.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                        continue;
                    }
                    let Ok(meta) = f.metadata() else { continue };
                    if !meta.is_file() || meta.len() == 0 {
                        continue;
                    }
                    let mtime = meta
                        .modified()
                        .ok()
                        .and_then(|m| m.duration_since(UNIX_EPOCH).ok())
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    let size = meta.len();
                    let item = match cache.get(&p) {
                        Some((m, s, it)) if *m == mtime && *s == size => Some(it.clone()),
                        _ => {
                            let it = parse(&p, size, mtime);
                            if let Some(it) = &it {
                                cache.insert(p.clone(), (mtime, size, it.clone()));
                            }
                            it
                        }
                    };
                    if let Some(it) = item {
                        match out.get(&it.id) {
                            Some(prev) if prev.mtime >= it.mtime => {}
                            _ => {
                                out.insert(it.id.clone(), it);
                            }
                        }
                    }
                }
            }
        }
        let mut v: Vec<HistItem> = out.into_values().collect();
        v.sort_by(|a, b| b.mtime.cmp(&a.mtime));
        v
    }
}

pub fn find(roots: &[PathBuf], id: &str) -> Option<PathBuf> {
    let name = format!("{id}.jsonl");
    let mut best: Option<(u64, PathBuf)> = None;
    for root in roots {
        let Ok(dirs) = std::fs::read_dir(root) else { continue };
        for d in dirs.flatten() {
            let p = d.path().join(&name);
            if let Ok(m) = p.metadata() {
                let t = m
                    .modified()
                    .ok()
                    .and_then(|m| m.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                if best.as_ref().map(|(bt, _)| t > *bt).unwrap_or(true) {
                    best = Some((t, p));
                }
            }
        }
    }
    best.map(|(_, p)| p)
}

/// Nombre de carpeta que el CLI usa para un cwd.
pub fn project_dir_name(cwd: &str) -> String {
    cwd.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '-' }).collect()
}

fn truncate_value(v: &mut Value, max: usize) {
    match v {
        Value::String(s) if s.len() > max => {
            let mut cut = max;
            while !s.is_char_boundary(cut) {
                cut -= 1;
            }
            let extra = s.len() - cut;
            s.truncate(cut);
            s.push_str(&format!("\n… ({extra} bytes más)"));
        }
        Value::Array(a) => a.iter_mut().for_each(|x| truncate_value(x, max)),
        Value::Object(o) => {
            for (k, x) in o.iter_mut() {
                if k == "data" || k == "signature" {
                    if let Value::String(s) = x {
                        if s.len() > 64 {
                            *s = String::new();
                        }
                    }
                    continue;
                }
                truncate_value(x, max)
            }
        }
        _ => {}
    }
}

/// Resultado estructurado de una herramienta (rutas, diffs…) sin la copia completa del archivo original.
pub fn tool_result(v: Option<&Value>) -> Value {
    let mut v = match v {
        Some(v) if !v.is_null() => v.clone(),
        _ => return Value::Null,
    };
    if let Some(o) = v.as_object_mut() {
        o.remove("originalFile");
    }
    truncate_value(&mut v, 16_000);
    v
}

pub fn slim(mut v: Value) -> Value {
    truncate_value(&mut v, 16_000);
    v
}

/// Mensajes de una conversación en el mismo formato que el stream en vivo.
pub fn transcript(path: &Path, limit: usize) -> Vec<Value> {
    let Ok(file) = std::fs::File::open(path) else { return vec![] };
    let mut out = Vec::new();
    for line in BufReader::new(file).lines().map_while(Result::ok) {
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        let t = v.get("type").and_then(|t| t.as_str()).unwrap_or("");
        if v.get("isSidechain").and_then(|x| x.as_bool()) == Some(true) {
            continue;
        }
        match t {
            "user" | "assistant" => {
                let Some(msg) = v.get("message") else { continue };
                out.push(slim(json!({
                    "type": t,
                    "message": msg,
                    "uuid": v.get("uuid"),
                    "timestamp": v.get("timestamp"),
                    "isMeta": v.get("isMeta"),
                    "isCompactSummary": v.get("isCompactSummary"),
                    "toolUseResult": tool_result(v.get("toolUseResult")),
                })));
            }
            // mensaje enviado mientras el agente usaba una herramienta: el CLI no lo guarda como «user»
            "attachment" if v["attachment"]["type"] == "queued_command" && v["attachment"]["commandMode"] == "prompt" && v["attachment"]["isMeta"] != true => {
                let a = &v["attachment"];
                let prompt = match &a["prompt"] {
                    Value::Null => continue,
                    p => p.clone(),
                };
                let uuid = if a["source_uuid"].is_string() { &a["source_uuid"] } else { &v["uuid"] };
                out.push(slim(json!({"type": "user", "message": {"role": "user", "content": prompt}, "uuid": uuid,
                    "timestamp": v.get("timestamp"), "queued": true})));
            }
            "system" if v.get("subtype").and_then(|s| s.as_str()) == Some("compact_boundary") => {
                out.push(json!({"type": "system", "subtype": "compact_boundary", "uuid": v.get("uuid"),
                    "timestamp": v.get("timestamp"), "compactMetadata": v.get("compactMetadata")}));
            }
            _ => {}
        }
    }
    if out.len() > limit {
        out.drain(0..out.len() - limit);
    }
    out
}

/// Últimos textos del asistente (para el jefe).
pub fn last_texts(path: &Path, n: usize) -> Vec<(String, String)> {
    let mut msgs: Vec<(String, String)> = Vec::new();
    for v in transcript(path, 4000) {
        let role = v["type"].as_str().unwrap_or("").to_string();
        if v["isMeta"].as_bool() == Some(true) {
            continue;
        }
        let msg = &v["message"];
        let text = if role == "user" {
            user_text(msg).filter(|t| !t.trim_start().starts_with('<'))
        } else {
            let mut s = String::new();
            for b in msg["content"].as_array().into_iter().flatten() {
                if b["type"] == "text" {
                    s.push_str(b["text"].as_str().unwrap_or(""));
                } else if b["type"] == "tool_use" {
                    s.push_str(&format!("[herramienta {}]\n", b["name"].as_str().unwrap_or("?")));
                }
            }
            if s.is_empty() { None } else { Some(s) }
        };
        if let Some(t) = text {
            msgs.push((role, t));
        }
    }
    let len = msgs.len();
    msgs.into_iter().skip(len.saturating_sub(n)).collect()
}

/// Primer mensaje del usuario (el que inició la conversación), para ponerle título.
pub fn first_prompt(path: &Path) -> Option<String> {
    let f = std::fs::File::open(path).ok()?;
    for line in BufReader::new(f).lines().map_while(Result::ok).take(400) {
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        if v["type"] != "user" || v["isMeta"] == true {
            continue;
        }
        if let Some(t) = v.get("message").and_then(user_text) {
            let t = t.trim();
            if !t.is_empty() && !t.starts_with('<') {
                return Some(t.to_string());
            }
        }
    }
    None
}
