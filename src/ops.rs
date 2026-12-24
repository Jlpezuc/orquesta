//! Operaciones de alto nivel que usa la interfaz (y el servidor MCP).
use crate::app::{App, Live, SessionOpts, now};
use crate::config::{self, Account, Defaults};
use crate::history::{self, HistItem};
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;

pub fn slug(s: &str) -> String {
    let mut out: String =
        s.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    while out.contains("--") {
        out = out.replace("--", "-");
    }
    let t = out.trim_matches('-').to_string();
    if t.is_empty() { "cuenta".into() } else { t }
}

fn store_token(id: &str, token: &str) -> Result<String> {
    let token = token.trim();
    if token.len() < 20 || token.contains(char::is_whitespace) {
        bail!("el token no parece válido");
    }
    let path = config::tokens_dir().join(id);
    config::write_private(&path, token)?;
    Ok(path.to_string_lossy().to_string())
}

#[derive(Clone, Debug, PartialEq)]
pub enum AuthMethod {
    Token,
    Folder,
    Login,
}

pub struct NewAccount {
    pub kind: String,
    pub label: String,
    pub color: String,
    pub email: String,
    pub method: AuthMethod,
    pub token: String,
    pub config_dir: String,
}

pub struct DirListing {
    pub path: PathBuf,
    pub parent: Option<PathBuf>,
    pub git: bool,
    pub dirs: Vec<(String, PathBuf, bool)>,
}

#[derive(Clone, Debug)]
pub struct HistRow {
    pub item: HistItem,
    pub account: Option<String>,
    pub name: Option<String>,
    /// Cuántas sesiones creó esta conversación (si es jefe).
    pub children: usize,
    /// Si es una rama: de dónde salió.
    pub fork: Option<crate::branch::Fork>,
    /// Cuántas ramas salieron de ella.
    pub forks: usize,
}

#[derive(Clone, Debug)]
pub struct ChildRow {
    pub id: String,
    pub title: String,
    pub status: String,
    pub opts: SessionOpts,
    /// cuántas tareas creó a su vez
    pub children: usize,
}

/// Mueve un archivo o carpeta a la papelera (gio/kioclient; si no hay, a ~/.local/share/Trash).
pub fn trash(p: &std::path::Path) -> Result<()> {
    for (bin, args) in [("gio", vec!["trash"]), ("kioclient", vec!["move"])] {
        if config::which(bin).is_some() {
            let mut cmd = std::process::Command::new(bin);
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

impl App {
    pub fn add_account(&self, n: NewAccount) -> Result<String> {
        let label = n.label.trim().to_string();
        if label.is_empty() {
            bail!("ponle un nombre a la cuenta");
        }
        let id = {
            let cfg = self.cfg.read().unwrap();
            let base = slug(&label);
            let mut id = base.clone();
            let mut k = 2;
            while cfg.account(&id).is_some() {
                id = format!("{base}-{k}");
                k += 1;
            }
            id
        };
        let mut acc = Account {
            id: id.clone(),
            kind: n.kind.clone(),
            label,
            color: n.color,
            email: Some(n.email.trim().to_string()).filter(|e| !e.is_empty()),
            ..Default::default()
        };
        match (n.kind.as_str(), n.method) {
            ("codex", _) => {
                let dir = config::config_dir().join("codex").join(&id);
                std::fs::create_dir_all(&dir)?;
                acc.config_dir = Some(dir.to_string_lossy().to_string());
            }
            ("opencode", _) => {}
            (_, AuthMethod::Token) => acc.token_file = Some(store_token(&id, &n.token)?),
            (_, AuthMethod::Folder) => {
                let d = n.config_dir.trim();
                if d.is_empty() {
                    bail!("indica la carpeta de configuración");
                }
                std::fs::create_dir_all(config::expand(d))?;
                acc.config_dir = Some(d.to_string());
            }
            (_, AuthMethod::Login) => {}
        }
        let mut cfg = self.cfg.write().unwrap();
        cfg.accounts.push(acc);
        if cfg.default_account.is_none() {
            cfg.default_account = Some(id.clone());
        }
        cfg.save()?;
        drop(cfg);
        self.emit(json!({"t": "accounts"}));
        Ok(id)
    }

    /// Devuelve true si cambió el token (conviene volver a verificar).
    pub fn edit_account(&self, id: &str, label: &str, color: &str, email: &str, token: &str) -> Result<bool> {
        let mut cfg = self.cfg.write().unwrap();
        let acc = cfg.accounts.iter_mut().find(|a| a.id == id).ok_or_else(|| anyhow!("no existe"))?;
        if !label.trim().is_empty() {
            acc.label = label.trim().to_string();
        }
        acc.color = color.to_string();
        acc.email = Some(email.trim().to_string()).filter(|e| !e.is_empty());
        let mut changed = false;
        if !token.trim().is_empty() {
            acc.token_file = Some(store_token(id, token)?);
            changed = true;
        }
        cfg.save()?;
        drop(cfg);
        self.emit(json!({"t": "accounts"}));
        Ok(changed)
    }

    /// Guarda un token nuevo (p. ej. el que sacó `claude setup-token` al volver a iniciar sesión).
    pub fn replace_token(&self, id: &str, token: &str) -> Result<()> {
        let path = store_token(id, token)?;
        let mut cfg = self.cfg.write().unwrap();
        let acc = cfg.accounts.iter_mut().find(|a| a.id == id).ok_or_else(|| anyhow!("no existe"))?;
        acc.token_file = Some(path);
        cfg.save()?;
        Ok(())
    }

    pub fn set_default_account(&self, id: &str) -> Result<()> {
        let mut cfg = self.cfg.write().unwrap();
        cfg.default_account = Some(id.to_string());
        cfg.save()?;
        drop(cfg);
        self.emit(json!({"t": "accounts"}));
        Ok(())
    }

    pub fn delete_account(&self, id: &str) -> Result<()> {
        let mut cfg = self.cfg.write().unwrap();
        let i = cfg.accounts.iter().position(|a| a.id == id).ok_or_else(|| anyhow!("no existe"))?;
        let acc = cfg.accounts.remove(i);
        // Solo se borra el token que guardó Orquesta (no los de otras apps).
        if let Some(t) = &acc.token_file {
            let p = config::expand(t);
            if p.starts_with(config::tokens_dir()) {
                let _ = std::fs::remove_file(p);
            }
        }
        if cfg.default_account.as_deref() == Some(id) {
            cfg.default_account = cfg.accounts.first().map(|a| a.id.clone());
        }
        cfg.save()?;
        drop(cfg);
        self.emit(json!({"t": "accounts"}));
        Ok(())
    }

    pub fn save_defaults(&self, d: Defaults) -> Result<()> {
        let mut cfg = self.cfg.write().unwrap();
        cfg.defaults = d;
        cfg.save()
    }

    pub fn toggle_favorite(&self, path: &str) -> Result<()> {
        let mut cfg = self.cfg.write().unwrap();
        if let Some(i) = cfg.favorites.iter().position(|f| f == path) {
            cfg.favorites.remove(i);
        } else {
            cfg.favorites.push(path.to_string());
        }
        cfg.save()
    }

    /// Opciones para una sesión nueva a partir de JSON (campos ausentes = valores por defecto).
    pub fn opts_from(&self, b: &Value) -> SessionOpts {
        let cfg = self.cfg.read().unwrap();
        let s = |k: &str| b.get(k).and_then(|x| x.as_str()).filter(|x| !x.is_empty()).map(String::from);
        let mut o = SessionOpts {
            account: s("account").or(cfg.default_account.clone()).unwrap_or_default(),
            cwd: s("cwd").unwrap_or_else(|| config::home().to_string_lossy().to_string()),
            model: s("model").unwrap_or(cfg.defaults.model.clone()),
            effort: s("effort").unwrap_or(cfg.defaults.effort.clone()),
            permission_mode: s("permission_mode").unwrap_or(cfg.defaults.permission_mode.clone()),
            autocompact: s("autocompact").filter(|x| x != "default"),
            sudo: b["sudo"].as_bool().unwrap_or(false),
            boss: b["boss"].as_bool().unwrap_or(false),
            name: s("name"),
            parent: s("parent"),
            add_dirs: b["add_dirs"]
                .as_array()
                .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                .unwrap_or_default(),
            created: now(),
            engine_id: None,
            want_worktree: b["worktree"].as_bool().unwrap_or(false),
            mcp: b["mcp"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()),
            inbox: b["inbox"].as_bool().unwrap_or(false),
            ..Default::default()
        };
        if o.inbox {
            crate::inbox::harden(&mut o);
        }
        o
    }

    /// Refresca conversaciones de las cuentas ACP y los modelos de opencode (bloqueante).
    pub fn refresh_acp(&self) {
        let (accounts, oc_bin, cx_bin) = {
            let cfg = self.cfg.read().unwrap();
            (cfg.accounts.iter().filter(|a| a.is_acp()).cloned().collect::<Vec<_>>(), cfg.opencode(), cfg.codex_acp())
        };
        let mut models_done = false;
        for a in accounts {
            let list = if a.is_opencode() {
                if !models_done {
                    *self.oc_models.lock().unwrap() = crate::acp::list_models(&oc_bin);
                    models_done = true;
                }
                crate::acp::list_sessions(&oc_bin, &["acp"], &[])
            } else {
                match &cx_bin {
                    Some(b) => crate::acp::list_sessions(b, &[], &[("CODEX_HOME", a.codex_home())]),
                    None => continue,
                }
            };
            if let Ok(list) = list {
                self.acp_hist.lock().unwrap().insert(a.id.clone(), list);
            }
        }
    }

    /// Ids (propios y del motor) de todas las sesiones creadas por un jefe.
    pub fn child_ids(&self) -> std::collections::HashSet<String> {
        let meta = self.meta.lock().unwrap();
        let mut out = std::collections::HashSet::new();
        for (id, o) in meta.iter() {
            if o.parent.is_some() {
                out.insert(id.clone());
                if let Some(e) = &o.engine_id {
                    out.insert(e.clone());
                }
            }
        }
        out
    }

    /// Sesiones creadas por `parent` (abiertas o no), más recientes primero.
    /// Tareas registradas de una sesión (incluye las que ya no tienen archivo).
    fn child_keys(&self, parent: &str) -> Vec<String> {
        self.meta.lock().unwrap().iter().filter(|(_, o)| o.parent.as_deref() == Some(parent)).map(|(k, _)| k.clone()).collect()
    }

    /// Tarea cuya conversación se borró por fuera de Orquesta (p. ej. Claude eliminó el archivo). Solo se
    /// oculta: si el archivo vuelve (papelera), reaparece.
    pub fn is_gone(&self, id: &str, o: &SessionOpts) -> bool {
        if o.parent.is_none() || o.created + 60 > crate::app::now() {
            return false;
        }
        if !self.account(&o.account).map(|a| !a.is_acp()).unwrap_or(false) {
            return false; // el historial de opencode/codex no está en estos archivos
        }
        if let Some(l) = self.live(id) {
            if !matches!(l.st.lock().unwrap().status.as_str(), "idle" | "stopped") {
                return false;
            }
        }
        history::find(&self.roots(), id).is_none()
    }

    /// Cierra las tareas abiertas cuya conversación ya no existe.
    pub fn close_gone(&self) {
        let open: Vec<(String, SessionOpts)> =
            self.sessions.lock().unwrap().values().map(|l| (l.id.clone(), l.st.lock().unwrap().opts.clone())).collect();
        for (id, o) in open {
            if self.is_gone(&id, &o) {
                self.close_session(&id);
            }
        }
    }

    /// ¿`id` es una tarea creada por `boss`, directa o indirectamente?
    pub fn descends_from(&self, id: &str, boss: &str) -> bool {
        let meta = self.meta.lock().unwrap();
        let mut cur = id.to_string();
        for _ in 0..20 {
            match meta.get(&cur).and_then(|o| o.parent.clone()) {
                Some(p) if p == boss => return true,
                Some(p) => cur = p,
                None => return false,
            }
        }
        false
    }

    pub fn children_of(&self, parent: &str) -> Vec<ChildRow> {
        let meta = self.meta.lock().unwrap().clone();
        let titles: std::collections::HashMap<String, String> = {
            let mut t: std::collections::HashMap<String, String> =
                self.hist.scan(&self.roots()).into_iter().map(|i| (i.id.clone(), crate::extra::shown_title(&i.id, i.custom, &i.title))).collect();
            for list in self.acp_hist.lock().unwrap().values() {
                for i in list {
                    t.insert(i.id.clone(), i.title.clone());
                }
            }
            t
        };
        let mut v: Vec<ChildRow> = meta
            .into_iter()
            .filter(|(id, o)| o.parent.as_deref() == Some(parent) && !self.is_gone(id, o))
            .map(|(id, o)| {
                let children = self.child_keys(&id).len();
                let live = self.live(&id);
                let status = live.as_ref().map(|l| l.st.lock().unwrap().status.clone()).unwrap_or_else(|| "stopped".into());
                let title = o
                    .name
                    .clone()
                    .or_else(|| titles.get(&id).cloned())
                    .or_else(|| crate::extra::auto_title(&id))
                    .or_else(|| o.engine_id.as_ref().and_then(|e| titles.get(e).cloned()))
                    .unwrap_or_else(|| "(tarea sin título)".into());
                ChildRow { id, title, status, opts: o, children }
            })
            .collect();
        v.sort_by(|a, b| b.opts.created.cmp(&a.opts.created));
        v
    }

    fn acp_account_of(&self, id: &str) -> Option<(String, HistItem)> {
        self.acp_hist
            .lock()
            .unwrap()
            .iter()
            .find_map(|(acc, list)| list.iter().find(|i| i.id == id).map(|i| (acc.clone(), i.clone())))
    }

    pub fn history(&self, query: &str, limit: usize) -> Vec<HistRow> {
        let mut items = self.hist.scan(&self.roots());
        let mut acp_acc: std::collections::HashMap<String, String> = Default::default();
        for (acc, list) in self.acp_hist.lock().unwrap().iter() {
            for i in list {
                acp_acc.insert(i.id.clone(), acc.clone());
                items.push(i.clone());
            }
        }
        items.sort_by(|a, b| b.mtime.cmp(&a.mtime));
        // título automático (Haiku) salvo que el usuario la haya renombrado
        let by_engine: std::collections::HashMap<String, String> = self
            .meta
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(k, o)| Some((o.engine_id.clone()?, k.clone())))
            .collect();
        for it in items.iter_mut() {
            let key = by_engine.get(&it.id).unwrap_or(&it.id);
            it.title = crate::extra::shown_title(key, it.custom, &it.title);
        }
        let children = self.child_ids();
        let q = query.to_lowercase();
        let meta = self.meta.lock().unwrap().clone();
        let child_count = |id: &str| meta.iter().filter(|(k, o)| o.parent.as_deref() == Some(id) && !self.is_gone(k, o)).count();
        items
            .into_iter()
            .filter(|it| !children.contains(&it.id))
            .filter(|it| {
                q.is_empty()
                    || it.title.to_lowercase().contains(&q)
                    || it.cwd.as_deref().unwrap_or("").to_lowercase().contains(&q)
            })
            .take(limit)
            .map(|it| {
                let account = match acp_acc.get(&it.id) {
                    Some(a) => self.guess_account(&it.id, None).or(Some(a.clone())),
                    None => self.guess_account(&it.id, it.org.as_deref()),
                };
                let m = meta.get(by_engine.get(&it.id).unwrap_or(&it.id));
                let name = m.and_then(|m| m.name.clone());
                let fork = m.and_then(|m| m.fork.clone());
                let children = child_count(&it.id);
                let forks = meta.values().filter(|o| o.fork.as_ref().is_some_and(|f| f.from == it.id)).count();
                HistRow { item: it, account, name, children, fork, forks }
            })
            .collect()
    }

    /// Registra una conversación del historial como sesión abierta
    /// (las de opencode/codex se cargan de inmediato para ver su historial).
    pub fn open_session(self: &Arc<Self>, id: &str) -> Result<Arc<Live>> {
        if let Some(l) = self.live(id) {
            return Ok(l);
        }
        // sesión hija u otra registrada por Orquesta (p. ej. creada por un jefe)
        let registered = self.meta.lock().unwrap().get(id).cloned();
        if let Some(o) = registered {
            let acp = self.account(&o.account).map(|a| a.is_acp()).unwrap_or(false);
            let l = self.ensure_live(id, Some(o))?;
            if acp && l.st.lock().unwrap().stdin.is_none() {
                self.spawn(&l)?;
            }
            return Ok(l);
        }
        if let Some((acc, it)) = self.acp_account_of(id) {
            let mut o = self.opts_from(&json!({}));
            o.account = acc;
            o.model = String::new();
            o.permission_mode = String::new();
            o.engine_id = Some(id.to_string());
            if let Some(c) = it.cwd {
                o.cwd = c;
            }
            let l = self.ensure_live(id, Some(o))?;
            if l.st.lock().unwrap().stdin.is_none() {
                self.spawn(&l)?;
            }
            return Ok(l);
        }
        let mut fallback = self.opts_from(&json!({}));
        let mut org = None;
        if let Some(it) = self.hist.scan(&self.roots()).into_iter().find(|i| i.id == id) {
            if let Some(c) = it.cwd {
                fallback.cwd = c;
            }
            org = it.org;
        }
        if let Some(a) = self.guess_account(id, org.as_deref()) {
            fallback.account = a;
        }
        self.ensure_live(id, Some(fallback))
    }

    /// Borra una conversación (y opcionalmente las que creó). Claude: a la papelera.
    /// OpenCode/Codex: con su propio comando de borrado (definitivo). Sus ramas se conservan.
    pub fn delete_conversation(self: &Arc<Self>, id: &str, with_children: bool) -> Result<()> {
        self.delete_conversation_full(id, with_children, false)
    }

    /// Como `delete_conversation`, eligiendo también qué pasa con sus ramas: se borran o pasan a colgar del
    /// origen de esta (si no tenía, quedan como conversaciones independientes que recuerdan de dónde salieron).
    pub fn delete_conversation_full(self: &Arc<Self>, id: &str, with_children: bool, with_branches: bool) -> Result<()> {
        self.detach_branches(id, with_branches)?;
        for c in self.child_keys(id) {
            if with_children {
                self.delete_conversation(&c, true)?;
            } else {
                // se quedan como conversaciones normales; si no, no se verían en ningún sitio
                if let Some(o) = self.meta.lock().unwrap().get_mut(&c) {
                    o.parent = None;
                }
                if let Some(l) = self.live(&c) {
                    l.st.lock().unwrap().opts.parent = None;
                    self.emit_session(&l);
                }
            }
        }
        let meta = self.meta.lock().unwrap().get(id).cloned();
        let live = self.live(id);
        self.close_session(id);
        // espera a que el proceso muera, para que no vuelva a escribir el archivo
        if let Some(l) = live {
            for _ in 0..60 {
                if l.st.lock().unwrap().stdin.is_none() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        }
        let engine_id = meta.as_ref().and_then(|m| m.engine_id.clone());
        let acp = match &meta {
            Some(m) => self.account(&m.account).ok().filter(|a| a.is_acp()).map(|a| (a, engine_id.clone().unwrap_or(id.to_string()))),
            None => self.acp_account_of(id).and_then(|(acc, _)| self.account(&acc).ok()).map(|a| (a, id.to_string())),
        };
        if let Some((acc, eid)) = acp {
            let cfg = self.cfg.read().unwrap().clone();
            let out = if acc.is_opencode() {
                std::process::Command::new(cfg.opencode()).args(["session", "delete", &eid]).output()?
            } else {
                let bin = cfg.codex().ok_or_else(|| anyhow!("no encuentro el comando codex"))?;
                std::process::Command::new(bin).args(["delete", &eid]).env("CODEX_HOME", acc.codex_home()).output()?
            };
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            // si el motor ya no la tiene, solo falta olvidarla aquí
            if !out.status.success() && !err.to_lowercase().contains("not found") {
                bail!("{err}");
            }
            for list in self.acp_hist.lock().unwrap().values_mut() {
                list.retain(|i| i.id != eid);
            }
        } else {
            // al cambiar de cuenta puede haber una copia en otra carpeta de configuración
            for _ in 0..10 {
                let Some(p) = history::find(&self.roots(), id) else { break };
                trash(&p)?;
                let dir = p.with_extension("");
                if dir.is_dir() {
                    let _ = trash(&dir);
                }
            }
        }
        self.forget_meta(id);
        self.emit(json!({"t": "history"}));
        Ok(())
    }

    pub fn transcript(&self, id: &str) -> Vec<Value> {
        self.transcript_n(id, 1500)
    }

    /// Cuántas tareas creó una sesión (sin contar las que ya no existen).
    pub fn children_count(&self, id: &str) -> usize {
        let meta = self.meta.lock().unwrap().clone();
        meta.iter().filter(|(k, o)| o.parent.as_deref() == Some(id) && !self.is_gone(k, o)).count()
    }

    /// ¿La conversación (abierta o no) es de OpenCode/Codex?
    pub fn conv_is_acp(&self, id: &str) -> bool {
        if let Some(l) = self.live(id) {
            return self.is_acp(&l);
        }
        match self.meta.lock().unwrap().get(id).map(|o| o.account.clone()) {
            Some(a) => self.account(&a).map(|a| a.is_acp()).unwrap_or(false),
            None => self.acp_account_of(id).is_some(),
        }
    }

    pub fn transcript_n(&self, id: &str, limit: usize) -> Vec<Value> {
        let live = self.live(id);
        if let Some(l) = &live {
            if self.is_acp(l) {
                return l.st.lock().unwrap().events.clone();
            }
        }
        let t = match history::find(&self.roots(), id) {
            Some(p) => history::transcript(&p, limit),
            None => vec![],
        };
        // recién creada: Claude aún no escribió su historial, se muestran los mensajes enviados
        match live {
            Some(l) if t.is_empty() => l.st.lock().unwrap().events.clone(),
            _ => t,
        }
    }

    pub fn close_session(&self, id: &str) {
        if let Some(l) = self.live(id) {
            self.stop(&l);
            self.sessions.lock().unwrap().remove(id);
        }
        self.emit(json!({"t": "closed", "sid": id}));
    }
}

pub fn list_dir(path: &str, hidden: bool) -> Result<DirListing> {
    let path = config::expand(if path.trim().is_empty() { "~" } else { path.trim() });
    let rd = std::fs::read_dir(&path).map_err(|e| anyhow!("{}: {e}", path.display()))?;
    let mut dirs: Vec<(String, PathBuf, bool)> = rd
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            if !hidden && name.starts_with('.') {
                return None;
            }
            let p = e.path();
            let git = p.join(".git").exists();
            Some((name, p, git))
        })
        .collect();
    dirs.sort_by_key(|d| d.0.to_lowercase());
    Ok(DirListing { parent: path.parent().map(|p| p.to_path_buf()), git: path.join(".git").exists(), path, dirs })
}

pub fn mkdir(parent: &str, name: &str) -> Result<PathBuf> {
    let name = name.trim();
    if name.is_empty() || name.contains('/') || name == "." || name == ".." {
        bail!("nombre inválido");
    }
    let p = config::expand(parent).join(name);
    std::fs::create_dir(&p)?;
    Ok(p)
}

pub async fn git_clone(url: &str, parent: &str) -> Result<PathBuf> {
    let url = url.trim();
    if url.is_empty() || url.starts_with('-') {
        bail!("URL inválida");
    }
    let name = url.trim_end_matches('/').rsplit(['/', ':']).next().unwrap_or("repo").trim_end_matches(".git").to_string();
    let dest = config::expand(parent).join(&name);
    if dest.exists() {
        bail!("ya existe {}", dest.display());
    }
    let out = tokio::process::Command::new("git")
        .args(["clone", "--", url])
        .arg(&dest)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .await?;
    if !out.status.success() {
        bail!("{}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(dest)
}

fn opencode_file() -> std::path::PathBuf {
    config::home().join(".config/opencode/opencode.json")
}

/// Proveedores de opencode que corren en este equipo: (id, dirección). opencode detecta Ollama, LM Studio y vLLM por su cuenta;
/// los demás (llama.cpp…) están en su configuración con una dirección local. Se aceptan los dos formatos de opencode.json.
pub fn local_providers() -> Vec<(String, String)> {
    let cfg = std::fs::read_to_string(opencode_file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
    local_in(&cfg)
}

fn local_in(cfg: &Value) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = [("ollama", 11434), ("lmstudio", 1234), ("vllm", 8000)]
        .iter()
        .map(|(id, port)| (id.to_string(), format!("http://127.0.0.1:{port}/v1")))
        .collect();
    for (key, opts) in [("provider", "options"), ("providers", "settings")] {
        for (id, p) in cfg[key].as_object().into_iter().flatten() {
            let Some(url) = p[opts]["baseURL"].as_str() else { continue };
            let host = url.split("://").nth(1).unwrap_or(url).split('/').next().unwrap_or("");
            let host = if host.starts_with('[') { host } else { host.split(':').next().unwrap_or("") };
            out.retain(|(x, _)| x != id);
            if matches!(host, "localhost" | "127.0.0.1" | "0.0.0.0") || host.starts_with("[::1]") {
                out.push((id.clone(), url.trim_end_matches('/').to_string()));
            }
        }
    }
    out
}

/// ¿El modelo «proveedor/modelo» corre en este equipo?
pub fn is_local(model: &str, local: &[(String, String)]) -> bool {
    model.split_once('/').is_some_and(|(p, _)| local.iter().any(|(id, _)| id == p))
}

fn get_json(url: &str) -> Option<Value> {
    let c = ureq::get(url).config().timeout_global(Some(std::time::Duration::from_secs(4))).build();
    c.call().ok()?.body_mut().read_json().ok()
}

/// Agrega a ~/.config/opencode/opencode.json los modelos de Ollama y los de un servidor de llama.cpp en marcha.
/// No cambia las entradas que ya existan.
pub fn sync_local() -> Result<usize> {
    let path = opencode_file();
    let mut cfg: Value = match std::fs::read_to_string(&path) {
        Ok(t) => serde_json::from_str(&t).map_err(|e| anyhow!("no se pudo leer {}: {e}", path.display()))?,
        Err(_) => json!({"$schema": "https://opencode.ai/config.json"}),
    };
    let before = cfg.clone();
    let (mut n, mut found) = (0, false);
    if let Some(tags) = get_json("http://127.0.0.1:11434/api/tags") {
        found = true;
        for name in tags["models"].as_array().into_iter().flatten().filter_map(|m| m["name"].as_str()) {
            let p = entry(&mut cfg, "provider", "ollama", || {
                json!({"npm": "@ai-sdk/openai-compatible", "name": "Ollama (local)", "options": {"baseURL": "http://localhost:11434/v1"}, "models": {}})
            })?;
            p.entry(name.to_string()).or_insert_with(|| json!({"name": format!("{name} (local)")}));
            n += 1;
        }
    }
    // el puerto ya configurado, el que usa Orquesta en su guía y el de fábrica
    let mut urls: Vec<String> = local_in(&cfg).into_iter().filter(|(id, _)| id == "llamacpp").map(|(_, u)| u).collect();
    urls.extend([11435, 8080].map(|p| format!("http://127.0.0.1:{p}/v1")));
    for url in urls {
        let Some(list) = get_json(&format!("{url}/models")) else { continue };
        let models: Vec<&Value> = list["data"].as_array().into_iter().flatten().filter(|m| m["owned_by"] == "llamacpp").collect();
        if models.is_empty() {
            continue;
        }
        found = true;
        for m in models {
            let Some(id) = m["id"].as_str() else { continue };
            let p = entry(&mut cfg, "providers", "llamacpp", || {
                // leer un contexto largo puede tardar varios minutos antes de la primera palabra
                json!({"name": "llama.cpp (local)", "package": "@opencode/ai/providers/openai-compatible",
                       "settings": {"baseURL": url, "headerTimeout": 1_800_000, "chunkTimeout": 1_800_000}, "models": {}})
            })?;
            p.entry(id.to_string()).or_insert_with(|| {
                let mut v = json!({"name": format!("{id} (local)"), "capabilities": {"tools": true}});
                if let Some(c) = m["context_length"].as_u64().or(m["meta"]["n_ctx"].as_u64()).filter(|c| *c > 0) {
                    v["limit"] = json!({"context": c, "output": (c / 4).min(16_384)});
                }
                v
            });
            n += 1;
        }
        break;
    }
    if !found {
        bail!("no hay ningún motor local en marcha (Ollama o llama.cpp)");
    }
    if cfg != before {
        if path.exists() {
            let _ = std::fs::copy(&path, path.with_extension("json.bak"));
        }
        std::fs::create_dir_all(path.parent().unwrap())?;
        std::fs::write(&path, serde_json::to_string_pretty(&cfg)?)?;
    }
    Ok(n)
}

/// Los modelos de un proveedor de opencode.json (lo crea con `new` si falta).
fn entry<'a>(cfg: &'a mut Value, key: &str, id: &str, new: impl FnOnce() -> Value) -> Result<&'a mut serde_json::Map<String, Value>> {
    cfg.as_object_mut()
        .and_then(|c| c.entry(key).or_insert_with(|| json!({})).as_object_mut())
        .and_then(|p| p.entry(id).or_insert_with(new).as_object_mut())
        .and_then(|p| p.entry("models").or_insert_with(|| json!({})).as_object_mut())
        .ok_or_else(|| anyhow!("opencode.json tiene un formato inesperado en «{key}.{id}»"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconoce_los_motores_locales() {
        let l = local_in(&json!({
            "provider": {"ollama": {"options": {"baseURL": "http://192.168.1.5:11434/v1"}}, "otro": {"options": {"baseURL": "https://localhost.ejemplo.com/v1"}}},
            "providers": {"llamacpp": {"settings": {"baseURL": "http://127.0.0.1:11435/v1/"}}, "deepseek": {}},
        }));
        assert!(is_local("llamacpp/qwen4", &l) && is_local("lmstudio/x", &l));
        // un Ollama en otro equipo no gasta la gráfica de este
        assert!(!is_local("ollama/qwen3", &l) && !is_local("otro/x", &l) && !is_local("deepseek/x", &l) && !is_local("llamacpp", &l));
        assert!(l.contains(&("llamacpp".into(), "http://127.0.0.1:11435/v1".into())));
    }
}
