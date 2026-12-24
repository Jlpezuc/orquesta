//! Estado central: cuentas, sesiones vivas del CLI, uso y sudo.
use crate::config::{self, Account, Config};
use crate::history::{self, HistCache};
use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::{Notify, broadcast, mpsc, oneshot, watch};

/// Contenido de un mensaje de usuario: imágenes (formato de la API de Claude) y texto.
pub fn user_content(text: &str, images: &[Value]) -> Value {
    if images.is_empty() {
        return json!(text);
    }
    let mut v: Vec<Value> = images
        .iter()
        .map(|i| json!({"type": "image", "source": {"type": "base64", "media_type": i["media_type"], "data": i["data"]}}))
        .collect();
    if !text.trim().is_empty() {
        v.push(json!({"type": "text", "text": text}));
    }
    Value::Array(v)
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
#[serde(default)]
pub struct SessionOpts {
    pub account: String,
    pub cwd: String,
    pub model: String,
    pub effort: String,
    pub permission_mode: String,
    pub autocompact: Option<String>,
    pub sudo: bool,
    pub boss: bool,
    /// Conversación de «Mensajes»: solo correo y WhatsApp, sin archivos ni terminal (ver `inbox.rs`).
    pub inbox: bool,
    pub name: Option<String>,
    pub parent: Option<String>,
    pub add_dirs: Vec<String>,
    pub created: u64,
    /// Id de la sesión en el motor externo (opencode: "ses_…").
    pub engine_id: Option<String>,
    /// Worktree aislado creado por Orquesta para esta sesión: rama y repositorio original.
    pub worktree: Option<String>,
    pub branch: Option<String>,
    pub repo: Option<String>,
    /// Servidores MCP elegidos para esta sesión (None = los activados por defecto).
    pub mcp: Option<Vec<String>>,
    /// Pull request de esta sesión y qué hacer con él (ver `pr.rs`).
    pub pr: Option<crate::pr::Watch>,
    /// Rama de otra conversación: de dónde salió y desde qué punto (ver `branch.rs`).
    pub fork: Option<crate::branch::Fork>,
    /// Solo al crear: pedir un worktree aislado.
    #[serde(skip)]
    pub want_worktree: bool,
}

pub struct LiveState {
    pub opts: SessionOpts,
    pub status: String,
    pub stdin: Option<mpsc::UnboundedSender<String>>,
    pub kill: Option<oneshot::Sender<()>>,
    pub run_id: u64,
    pub pending: Vec<Value>,
    pub ctx_tokens: u64,
    pub cost: f64,
    pub last_text: String,
    pub last_error: Option<String>,
    pub stderr: Vec<String>,
    pub commands: Vec<Value>,
    pub model_actual: Option<String>,
    pub turns: u64,
    pub sudo_waiting: bool,
    /// opencode: opciones configurables (modelo, modo…) que informa el agente.
    pub config_options: Vec<Value>,
    pub ctx_window: Option<u64>,
    /// opencode: eventos ya convertidos, para volver a mostrar la conversación.
    pub events: Vec<Value>,
    pub acp: Option<crate::acp::AcpState>,
    /// El último mensaje llegó por la API (no desde la ventana).
    pub remote: bool,
}

pub struct Live {
    pub id: String,
    pub askpass_token: String,
    pub st: Mutex<LiveState>,
    pub changed: watch::Sender<u64>,
    /// El turno en curso lo detuvo el usuario (no hay que avisar de que falló).
    pub interrupted: std::sync::atomic::AtomicBool,
    /// Peticiones de control al CLI que esperan respuesta (por request_id).
    pub ctl: Mutex<HashMap<String, tokio::sync::oneshot::Sender<Value>>>,
    /// Identifica a esta sesión ante el servidor MCP de Orquesta (una no puede hacerse pasar por otra).
    pub mcp_token: String,
    /// Preguntas de la propia Orquesta que esperan al usuario: (permitido, motivo). Ver `ask_user`.
    pub asks: Mutex<HashMap<String, oneshot::Sender<(bool, String)>>>,
}

impl Live {
    fn bump(&self) {
        self.changed.send_modify(|x| *x += 1);
    }
}

/// Lo que pide una solicitud pendiente, para los avisos: «usar Bash», «crear un subagente en …».
pub fn wants(p: &Value) -> String {
    match p["title"].as_str() {
        Some(t) => t.to_string(),
        None => format!("usar {}", p["tool"].as_str().unwrap_or("una herramienta")),
    }
}

/// Opciones con que se abre cada sesión del CLI (el diagnóstico comprueba que las siga aceptando).
pub const CLI_BASE: [&str; 12] = [
    "-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose",
    "--include-partial-messages", "--permission-prompt-tool", "stdio",
    "--allow-dangerously-skip-permissions", "--system-prompt-snapshot", "off",
];

pub struct App {
    pub cfg: RwLock<Config>,
    pub secret: String,
    /// Token de la interfaz de esta ejecución (la ventana lo canjea por una cookie).
    pub ui_token: String,
    pub exe: PathBuf,
    pub bin_dir: PathBuf,
    pub sessions: Mutex<HashMap<String, Arc<Live>>>,
    pub meta: Mutex<HashMap<String, SessionOpts>>,
    pub usage: Mutex<HashMap<String, Value>>,
    /// Cuentas de Claude cuya sesión caducó o se cerró (se ve en la interfaz para volver a iniciarla).
    pub logged_out: Mutex<std::collections::HashSet<String>>,
    pub tx: broadcast::Sender<String>,
    /// Últimos eventos numerados, para la API local (Puente…).
    pub bus: crate::api::Bus,
    /// El núcleo corre como servicio: sigue vivo aunque se cierre la ventana.
    pub service: bool,
    pub hist: HistCache,
    pub sudo_pw: Mutex<Option<String>>,
    pub sudo_set: Notify,
    run_counter: Mutex<u64>,
    /// Conversaciones y modelos de opencode (se refrescan en segundo plano).
    /// Conversaciones de las cuentas ACP (opencode/codex), por id de cuenta.
    pub acp_hist: Mutex<HashMap<String, Vec<crate::history::HistItem>>>,
    pub oc_models: Mutex<Vec<String>>,
    /// Ventanas conectadas (WebSocket de la interfaz). Sin ventanas, los avisos van al escritorio.
    pub windows: std::sync::atomic::AtomicUsize,
    /// Pide al núcleo que se cierre (detiene todas las sesiones).
    pub quit: Arc<Notify>,
}

fn load_json<T: for<'a> Deserialize<'a> + Default>(name: &str) -> T {
    std::fs::read_to_string(config::state_dir().join(name))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// ¿El error de `claude` dice que hay que volver a iniciar sesión?
pub fn auth_error(msg: &str) -> bool {
    let m = msg.to_lowercase();
    ["/login", "not logged in", "oauth token has expired", "authentication_error", "invalid api key", "token has been revoked"]
        .iter()
        .any(|k| m.contains(k))
}

const MODEL_WINDOWS: &[(&str, u64)] = &[("[1m]", 1_000_000)];

pub fn ctx_window(model: &str) -> u64 {
    for (suffix, w) in MODEL_WINDOWS {
        if model.contains(suffix) {
            return *w;
        }
    }
    1_000_000 // los modelos actuales (Fable, Opus, Sonnet, Haiku) traen 1M; el CLI confirma el real tras el primer turno
}

impl App {
    pub fn new(cfg: Config, exe: PathBuf, service: bool) -> Result<Arc<App>> {
        let state = config::state_dir();
        let bin_dir = state.join("bin");
        std::fs::create_dir_all(bin_dir.join("shim"))?;
        install_helpers(&bin_dir, &exe)?;
        let (tx, _) = broadcast::channel(4096);
        let secret = uuid::Uuid::new_v4().simple().to_string();
        Ok(Arc::new(App {
            cfg: RwLock::new(cfg),
            secret,
            ui_token: uuid::Uuid::new_v4().simple().to_string(),
            exe,
            bin_dir,
            sessions: Mutex::new(HashMap::new()),
            meta: Mutex::new(load_json("sessions.json")),
            usage: Mutex::new(load_json("usage.json")),
            logged_out: Mutex::new(Default::default()),
            tx,
            bus: crate::api::Bus::new(),
            service,
            hist: HistCache::default(),
            sudo_pw: Mutex::new(None),
            sudo_set: Notify::new(),
            run_counter: Mutex::new(0),
            acp_hist: Mutex::new(HashMap::new()),
            oc_models: Mutex::new(vec![]),
            windows: std::sync::atomic::AtomicUsize::new(0),
            quit: Arc::new(Notify::new()),
        }))
    }

    pub fn emit(&self, v: Value) {
        self.bus.push(&v);
        let _ = self.tx.send(v.to_string());
    }

    pub(crate) fn save_meta(&self) {
        let data = serde_json::to_string(&*self.meta.lock().unwrap()).unwrap_or_default();
        let _ = config::write_private(&config::state_dir().join("sessions.json"), &data);
    }

    fn save_usage(&self) {
        let data = serde_json::to_string(&*self.usage.lock().unwrap()).unwrap_or_default();
        let _ = config::write_private(&config::state_dir().join("usage.json"), &data);
    }

    pub fn account(&self, id: &str) -> Result<Account> {
        self.cfg.read().unwrap().account(id).cloned().ok_or_else(|| anyhow!("no existe la cuenta «{id}»"))
    }

    pub fn roots(&self) -> Vec<PathBuf> {
        let cfg = self.cfg.read().unwrap();
        let mut v: Vec<PathBuf> = vec![config::home().join(".claude/projects")];
        for a in &cfg.accounts {
            let r = a.projects_root();
            if !v.contains(&r) {
                v.push(r);
            }
        }
        v
    }

    /// Cuenta a la que pertenece una conversación del historial.
    pub fn guess_account(&self, id: &str, org: Option<&str>) -> Option<String> {
        if let Some(m) = self.meta.lock().unwrap().get(id) {
            return Some(m.account.clone());
        }
        let cfg = self.cfg.read().unwrap();
        // la última cuenta con la que Puente usó la conversación (si esa cuenta existe aquí)
        if let Some(a) = crate::extra::puente_account(id).filter(|a| cfg.account(a).is_some()) {
            return Some(a);
        }
        let org = org?;
        cfg.accounts.iter().find(|a| a.org_id.as_deref() == Some(org)).map(|a| a.id.clone())
    }

    // ---------------------------------------------------------------- uso

    pub fn record_rate(&self, account: &str, info: &Value) {
        let w = &info["unifiedWindows"];
        let win = |k: &str| {
            json!({
                "utilization": w[k]["utilization"],
                "resetsAt": w[k]["resetsAt"],
                "status": w[k]["status"],
            })
        };
        let entry = json!({
            "fiveHour": win("five_hour"),
            "sevenDay": win("seven_day"),
            "status": info["status"],
            "updated": now(),
        });
        crate::extra::record_usage(account, w["five_hour"]["utilization"].as_f64(), w["seven_day"]["utilization"].as_f64());
        self.usage.lock().unwrap().insert(account.to_string(), entry.clone());
        self.save_usage();
        self.emit(json!({"t": "usage", "account": account, "usage": entry}));
    }

    pub fn accounts_json(&self) -> Value {
        let cfg = self.cfg.read().unwrap();
        let usage = self.usage.lock().unwrap();
        let out = self.logged_out.lock().unwrap().clone();
        let sessions = self.sessions.lock().unwrap();
        let mut live: HashMap<String, (u64, u64)> = HashMap::new();
        for l in sessions.values() {
            let st = l.st.lock().unwrap();
            let e = live.entry(st.opts.account.clone()).or_default();
            if st.stdin.is_some() {
                e.0 += 1;
            }
            if st.status == "working" || st.status == "permission" {
                e.1 += 1;
            }
        }
        Value::Array(
            cfg.accounts
                .iter()
                .map(|a| {
                    let (running, busy) = live.get(&a.id).copied().unwrap_or_default();
                    json!({
                        "id": a.id, "label": a.label, "color": a.color, "email": a.email,
                        "plan": a.plan, "auth": a.auth_kind(), "configDir": a.config_dir,
                        "isDefault": cfg.default_account.as_deref() == Some(a.id.as_str()),
                        "usage": usage.get(&a.id), "running": running, "busy": busy,
                        "loggedOut": out.contains(&a.id),
                    })
                })
                .collect(),
        )
    }

    /// Ejecuta `claude auth status` con el entorno de la cuenta y guarda email/plan/org.
    pub async fn verify_account(&self, id: &str) -> Result<Value> {
        let acc = self.account(id)?;
        if acc.is_acp() {
            return Ok(json!({"loggedIn": true}));
        }
        let bin = self.cfg.read().unwrap().bin();
        let mut cmd = Command::new(bin);
        cmd.args(["auth", "status", "--json"]).stdin(Stdio::null());
        acc.apply_env(&mut cmd)?;
        let out = tokio::time::timeout(std::time::Duration::from_secs(30), cmd.output()).await??;
        let v: Value = serde_json::from_slice(&out.stdout).map_err(|_| {
            anyhow!("respuesta inesperada: {}", String::from_utf8_lossy(&out.stderr).trim().to_string())
        })?;
        if v["loggedIn"].as_bool() != Some(true) {
            if self.logged_out.lock().unwrap().insert(id.to_string()) {
                self.emit(json!({"t": "accounts"}));
            }
            bail!("la cuenta no tiene sesión iniciada");
        }
        self.logged_out.lock().unwrap().remove(id);
        {
            let mut cfg = self.cfg.write().unwrap();
            if let Some(a) = cfg.accounts.iter_mut().find(|a| a.id == id) {
                a.email = v["email"].as_str().map(String::from).or(a.email.take());
                a.plan = v["planTier"].as_str().or(v["subscriptionType"].as_str()).map(String::from);
                a.org_id = v["orgId"].as_str().map(String::from);
            }
            cfg.save()?;
        }
        self.emit(json!({"t": "accounts"}));
        Ok(v)
    }

    /// Consulta mínima con Haiku para leer los límites de uso de la cuenta.
    pub async fn refresh_usage(&self, id: &str) -> Result<()> {
        let acc = self.account(id)?;
        if acc.is_acp() {
            return Ok(());
        }
        let bin = self.cfg.read().unwrap().bin();
        let mut cmd = Command::new(bin);
        cmd.args([
            "-p", "responde solo: ok", "--model", "haiku", "--effort", "low", "--output-format", "stream-json",
            "--verbose", "--no-session-persistence", "--tools", "",
        ])
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
        acc.apply_env(&mut cmd)?;
        let out = tokio::time::timeout(std::time::Duration::from_secs(90), cmd.output()).await??;
        let mut got = false;
        for line in out.stdout.split(|b| *b == b'\n') {
            if let Ok(v) = serde_json::from_slice::<Value>(line) {
                if v["type"] == "rate_limit_event" {
                    self.record_rate(id, &v["rate_limit_info"]);
                    got = true;
                }
                if v["type"] == "result" && v["is_error"] == true && !got {
                    let msg = v["result"].as_str().unwrap_or("error");
                    if auth_error(msg) && self.logged_out.lock().unwrap().insert(id.to_string()) {
                        self.emit(json!({"t": "accounts"}));
                    }
                    bail!("{msg}");
                }
            }
        }
        if !got {
            bail!("sin datos de uso ({})", String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("").trim());
        }
        Ok(())
    }

    // ---------------------------------------------------------- sesiones

    pub fn live(&self, id: &str) -> Option<Arc<Live>> {
        self.sessions.lock().unwrap().get(id).cloned()
    }

    pub fn summary(&self, l: &Live) -> Value {
        let st = l.st.lock().unwrap();
        let model = st.model_actual.clone().unwrap_or_else(|| st.opts.model.clone());
        json!({
            "id": l.id,
            "opts": st.opts,
            "status": st.status,
            "running": st.stdin.is_some(),
            "pending": st.pending,
            "ctxTokens": st.ctx_tokens,
            "ctxWindow": st.ctx_window.unwrap_or_else(|| ctx_window(&st.opts.model).max(ctx_window(&model))),
            "configOptions": st.config_options,
            "cost": st.cost,
            "model": model,
            "lastError": st.last_error,
            "turns": st.turns,
            "sudoWaiting": st.sudo_waiting,
            "setup": st.opts.worktree.as_deref().and_then(crate::setup::status),
            "autoTitle": crate::extra::auto_title(&format!("user:{}", l.id)).or_else(|| crate::extra::auto_title(&l.id)),
        })
    }

    /// La sesión usa un motor ACP (opencode o codex) en vez del CLI de Claude.
    pub fn is_acp(&self, l: &Live) -> bool {
        let acc = l.st.lock().unwrap().opts.account.clone();
        self.cfg.read().unwrap().account(&acc).map(|a| a.is_acp()).unwrap_or(false)
    }

    pub(crate) fn emit_session(&self, l: &Live) {
        l.bump();
        // si ya se cerró (p. ej. su proceso termina justo después), la interfaz no debe volver a listarla
        if self.live(&l.id).is_some() {
            self.emit(json!({"t": "session", "s": self.summary(l)}));
        }
    }

    pub fn sessions_json(&self) -> Value {
        let list: Vec<Arc<Live>> = self.sessions.lock().unwrap().values().cloned().collect();
        let mut v: Vec<Value> = list.iter().map(|l| self.summary(l)).collect();
        v.sort_by(|a, b| b["opts"]["created"].as_u64().cmp(&a["opts"]["created"].as_u64()));
        Value::Array(v)
    }

    /// Obtiene la sesión viva o la registra (sin lanzar el proceso) a partir del historial.
    pub fn ensure_live(&self, id: &str, fallback: Option<SessionOpts>) -> Result<Arc<Live>> {
        if let Some(l) = self.live(id) {
            return Ok(l);
        }
        let opts = match self.meta.lock().unwrap().get(id).cloned() {
            Some(o) => o,
            None => {
                let mut o = fallback.ok_or_else(|| anyhow!("sesión desconocida"))?;
                if o.created == 0 {
                    o.created = now();
                }
                o
            }
        };
        let l = Arc::new(Live {
            id: id.to_string(),
            askpass_token: uuid::Uuid::new_v4().simple().to_string(),
            st: Mutex::new(LiveState {
                opts,
                status: "stopped".into(),
                stdin: None,
                kill: None,
                run_id: 0,
                pending: vec![],
                ctx_tokens: 0,
                cost: 0.0,
                last_text: String::new(),
                last_error: None,
                stderr: vec![],
                commands: vec![],
                model_actual: None,
                turns: 0,
                sudo_waiting: false,
                config_options: vec![],
                ctx_window: None,
                events: vec![],
                acp: None,
                remote: false,
            }),
            changed: watch::channel(0).0,
            interrupted: Default::default(),
            ctl: Default::default(),
            mcp_token: uuid::Uuid::new_v4().simple().to_string(),
            asks: Default::default(),
        });
        self.sessions.lock().unwrap().insert(id.to_string(), l.clone());
        Ok(l)
    }

    pub fn forget_meta(&self, id: &str) {
        crate::extra::forget_titles(id);
        self.meta.lock().unwrap().remove(id);
        self.save_meta();
    }

    /// Id con el que Orquesta registra una conversación (las de opencode/codex tienen además el de su motor).
    pub fn own_id(&self, id: &str) -> String {
        let m = self.meta.lock().unwrap();
        if m.contains_key(id) {
            return id.to_string();
        }
        m.iter().find(|(_, o)| o.engine_id.as_deref() == Some(id)).map(|(k, _)| k.clone()).unwrap_or_else(|| id.to_string())
    }

    /// Renombra una conversación, abierta o no (vacío = volver al título automático).
    pub fn rename(self: &Arc<Self>, id: &str, name: &str) -> Result<()> {
        let id = self.own_id(id);
        if let Some(l) = self.live(&id) {
            crate::extra::set_user_title(&id, "");
            self.update_settings(&l, &json!({"name": name}))?;
            return Ok(());
        }
        let known = match self.meta.lock().unwrap().get_mut(&id) {
            Some(o) => {
                o.name = Some(name.to_string()).filter(|n| !n.is_empty());
                true
            }
            None => false,
        };
        if known {
            self.save_meta();
        }
        crate::extra::set_user_title(&id, if known { "" } else { name });
        Ok(())
    }

    pub(crate) fn persist_opts(&self, l: &Live) {
        let opts = l.st.lock().unwrap().opts.clone();
        self.meta.lock().unwrap().insert(l.id.clone(), opts);
        self.save_meta();
    }

    pub fn create_session(self: &Arc<Self>, mut opts: SessionOpts) -> Result<Arc<Live>> {
        let cwd = config::expand(&opts.cwd);
        if !cwd.is_dir() {
            bail!("la carpeta no existe: {}", cwd.display());
        }
        opts.cwd = cwd.to_string_lossy().to_string();
        if opts.want_worktree {
            let name = opts.name.clone().unwrap_or_else(|| "tarea".into());
            let (work, branch, repo) = crate::git::create_worktree(&opts.cwd, &name)?;
            opts.cwd = work.to_string_lossy().to_string();
            opts.worktree = Some(opts.cwd.clone());
            opts.branch = Some(branch);
            opts.repo = Some(repo.to_string_lossy().to_string());
            crate::setup::prepare(self, &repo, &opts.cwd);
        }
        let acc = self.account(&opts.account)?;
        let claude_alias = ["fable", "opus", "sonnet", "haiku"].iter().any(|m| opts.model.starts_with(m));
        if (acc.is_opencode() && !opts.model.contains('/')) || (acc.is_codex() && claude_alias) {
            opts.model = String::new(); // el modelo por defecto del agente
        }
        opts.created = now();
        let id = uuid::Uuid::new_v4().to_string();
        let l = self.ensure_live(&id, Some(opts))?;
        self.persist_opts(&l);
        self.emit_session(&l);
        Ok(l)
    }

    pub(crate) fn system_prompt(&self, l: &Live, opts: &SessionOpts) -> String {
        let mut s = String::from(
            "Esta sesión corre dentro de Orquesta, una interfaz local que gestiona varias cuentas de Claude y otros modelos.",
        );
        if opts.sudo {
            s.push_str(
                " Para comandos con privilegios usa `sudo -A …` (SUDO_ASKPASS está configurado y la \
                 contraseña la entrega Orquesta; nunca pidas la contraseña al usuario ni la escribas).",
            );
        }
        if let (Some(b), Some(r)) = (&opts.branch, &opts.repo) {
            s.push_str(&format!(
                " Trabajas en un worktree aislado creado por Orquesta (rama «{b}» del repositorio {r}): \
                 otras sesiones pueden estar editando el repositorio original en paralelo. Haz tus commits en esta rama; \
                 el usuario la fusionará desde Orquesta."
            ));
            s.push_str(&crate::setup::note(self, r, opts.worktree.as_deref().unwrap_or(&opts.cwd)));
        }
        // Rama en otra carpeta: los mensajes heredados nombran rutas de la original (el historial no se toca).
        if let Some(f) = opts.fork.as_ref().filter(|f| !f.cwd.is_empty() && f.cwd != opts.cwd) {
            s.push_str(&format!(
                " Esta conversación continúa otra que trabajaba en {}: las rutas de esa carpeta que aparecen en los mensajes \
                 anteriores corresponden ahora a {} (copia de los archivos tal como estaban en ese punto). Lee y edita \
                 siempre aquí, no en la carpeta original.",
                f.cwd, opts.cwd
            ));
        }
        if opts.boss {
            s.push_str(&format!(
                " Eres la sesión jefe (id {}). Con las herramientas mcp__orquesta__* creas sesiones en otras cuentas y \
                 motores, les das instrucciones, esperas sus resultados y las detienes. Cuentas disponibles:\n{}\
                 Antes de repartir trabajo llama a list_accounts: da el uso actual de cada cuenta de Claude (5 h y semanal) \
                 e incluye las cuentas añadidas después. Elige el motor según la tarea: modelos gratis o locales para trabajo \
                 simple o mecánico (búsquedas, resúmenes, cambios repetitivos, tests), Claude para lo difícil, y evita las cuentas \
                 de Claude con poco uso disponible. Reparte en tareas independientes con instrucciones completas y \
                 autosuficientes (las sesiones no ven esta conversación). Si varias tareas editan el mismo repositorio a la vez, \
                 usa worktree: true en start_session para que cada una trabaje en su propia rama. Revisa lo que entregan. \
                 Si el usuario pide borrar sesiones que creaste, usa delete_sessions; no borres sus archivos a mano.",
                l.id,
                self.accounts_brief()
            ));
        }
        if self.may_delegate(opts) {
            s.push_str(
                " Si el usuario pide un subagente o una tarea en otro modelo, motor o cuenta (Qwen u otro modelo local, DeepSeek, GPT, \
                 otra cuenta de Claude…), créalo con mcp__orquesta__start_session (los ids de cuenta y modelo salen de \
                 mcp__orquesta__list_accounts): Orquesta le pide permiso y la tarea queda como subconversación, donde el usuario la \
                 ve trabajar. Luego espérala con mcp__orquesta__wait_session. No lances otros agentes por la terminal (opencode, \
                 codex, claude -p) ni llames directamente al servidor del modelo: el usuario no podría seguirlos. Para tus propios \
                 subagentes de Claude sigue usando tu herramienta habitual, y no propongas otros modelos si no te lo piden.",
            );
        }
        if opts.inbox {
            s.push_str(&crate::inbox::prompt(self));
        }
        if let Some(p) = &opts.parent {
            s.push_str(&format!(
                " Esta sesión fue creada por otra sesión (jefe, id {p}) que te dirige: \
                 al terminar cada encargo responde con un resumen claro y breve de lo que hiciste."
            ));
        }
        s
    }

    /// Sesión de Claude que, sin ser jefe, puede crear subagentes en otros modelos si el usuario acepta cada uno.
    /// Las tareas no: no crean otras tareas.
    fn may_delegate(&self, opts: &SessionOpts) -> bool {
        !opts.boss && !opts.inbox && opts.parent.is_none() && self.account(&opts.account).is_ok_and(|a| !a.is_acp())
    }

    /// Servidores MCP del usuario que van en esta sesión.
    pub fn session_mcp(&self, opts: &SessionOpts) -> Vec<config::McpServer> {
        let cfg = self.cfg.read().unwrap();
        cfg.mcp_servers
            .iter()
            .filter(|m| match &opts.mcp {
                Some(list) => list.contains(&m.name),
                None => m.default_on,
            })
            .filter(|m| !m.name.trim().is_empty() && m.name != "orquesta")
            .cloned()
            .collect()
    }

    /// Una línea por cuenta con su motor y modelos (para la instrucción del jefe).
    pub fn accounts_brief(&self) -> String {
        let cfg = self.cfg.read().unwrap();
        let models = self.oc_models.lock().unwrap().clone();
        let mut out = String::new();
        for a in &cfg.accounts {
            let line = if a.is_opencode() {
                let free: Vec<&str> = models.iter().filter(|m| m.ends_with("-free")).map(|m| m.as_str()).collect();
                let on_pc = crate::ops::local_providers();
                let local: Vec<&str> = models.iter().filter(|m| crate::ops::is_local(m, &on_pc)).map(|m| m.as_str()).collect();
                let others = models.len() - free.len() - local.len();
                format!(
                    "OpenCode (otros proveedores; el modelo va como proveedor/modelo). Gratis: {}. Locales: {}. Otros conectados: {others}.",
                    if free.is_empty() { "ninguno".into() } else { free.join(", ") },
                    if local.is_empty() { "ninguno".into() } else { format!("{} (corren en este equipo: encárgales de a una tarea a la vez)", local.join(", ")) },
                )
            } else if a.is_codex() {
                format!("Codex de OpenAI con la cuenta ChatGPT {} (usa su modelo por defecto).", a.email.clone().unwrap_or_default())
            } else {
                format!(
                    "Claude {} plan {} (modelos fable, opus, sonnet, haiku).",
                    a.email.clone().unwrap_or_default(),
                    a.plan.clone().unwrap_or_else(|| "?".into())
                )
            };
            out.push_str(&format!("- {} «{}»: {line}\n", a.id, a.label));
        }
        out
    }

    /// Lanza el proceso `claude` de la sesión (reanudando si ya existe en disco).
    pub fn spawn(self: &Arc<Self>, l: &Arc<Live>) -> Result<()> {
        let opts = {
            let st = l.st.lock().unwrap();
            if st.stdin.is_some() {
                return Ok(());
            }
            let mut o = st.opts.clone();
            if o.inbox {
                crate::inbox::harden(&mut o);
            }
            o
        };
        let acc = self.account(&opts.account)?;
        if acc.is_acp() && opts.inbox {
            bail!("las conversaciones de Mensajes solo usan cuentas de Claude");
        }
        if acc.is_acp() {
            return self.spawn_acp(l, &acc, opts);
        }
        let roots = self.roots();
        let existing = history::find(&roots, &l.id);
        // Si la conversación está en otra carpeta de configuración, se copia a la de esta cuenta.
        let target_root = acc.projects_root();
        let resume = if let Some(p) = &existing {
            if !p.starts_with(&target_root) {
                let dir = target_root.join(history::project_dir_name(&opts.cwd));
                std::fs::create_dir_all(&dir)?;
                std::fs::copy(p, dir.join(format!("{}.jsonl", l.id)))?;
            }
            true
        } else {
            false
        };

        let bin = self.cfg.read().unwrap().bin();
        let mut cmd = Command::new(bin);
        cmd.args(CLI_BASE);
        if resume {
            cmd.args(["--resume", &l.id]);
        } else {
            cmd.args(["--session-id", &l.id]);
        }
        if !opts.model.is_empty() {
            cmd.args(["--model", &opts.model]);
        }
        if !opts.effort.is_empty() {
            cmd.args(["--effort", &opts.effort]);
        }
        if !opts.permission_mode.is_empty() {
            cmd.args(["--permission-mode", &opts.permission_mode]);
        }
        if let Some(a) = &opts.autocompact {
            cmd.args(["--autocompact", a]);
        }
        if let Some(n) = &opts.name {
            cmd.args(["-n", n]);
        }
        for d in &opts.add_dirs {
            cmd.args(["--add-dir", &config::expand(d).to_string_lossy()]);
        }
        let mut servers = serde_json::Map::new();
        for m in self.session_mcp(&opts) {
            let v = if m.url.is_empty() {
                json!({"command": config::expand(&m.command), "args": m.args, "env": m.env})
            } else {
                json!({"type": "http", "url": m.url, "headers": m.headers})
            };
            servers.insert(m.name.clone(), v);
        }
        let tools = opts.boss || self.may_delegate(&opts);
        if tools {
            let port = self.cfg.read().unwrap().port;
            servers.insert("orquesta".into(), json!({
                "command": self.exe,
                "args": ["mcp"],
                "env": {
                    "ORQUESTA_URL": format!("http://127.0.0.1:{port}"),
                    "ORQUESTA_SECRET": l.mcp_token,
                }
            }));
        }
        if opts.inbox {
            let port = self.cfg.read().unwrap().port;
            servers.insert("mensajes".into(), json!({
                "command": self.exe,
                "args": ["mcp", "mensajes"],
                "env": {
                    "ORQUESTA_URL": format!("http://127.0.0.1:{port}"),
                    "ORQUESTA_SECRET": l.mcp_token,
                }
            }));
            cmd.args(crate::inbox::cli_args());
        }
        if !servers.is_empty() {
            // En un archivo privado (no en la línea de comandos, donde `ps` mostraría las claves).
            let path = config::state_dir().join("mcp").join(format!("{}.json", l.id));
            config::write_private(&path, &json!({"mcpServers": servers}).to_string())?;
            cmd.args(["--mcp-config", &path.to_string_lossy()]);
        }
        if tools {
            // sin ser jefe, el permiso para crear un subagente lo pide Orquesta (en cualquier modo de permisos)
            cmd.args(["--allowedTools", "mcp__orquesta"]);
        }
        cmd.args(["--append-system-prompt", &self.system_prompt(l, &opts)]);
        cmd.current_dir(&opts.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        acc.apply_env(&mut cmd)?;
        cmd.envs(crate::extra::desktop_env());
        if opts.sudo {
            self.apply_sudo_env(&mut cmd, l);
        }
        let mut child = cmd.spawn()?;
        let mut stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel::<String>();
        let (ktx, krx) = oneshot::channel::<()>();
        let run_id = self.next_run_id();
        {
            let mut st = l.st.lock().unwrap();
            st.stdin = Some(tx.clone());
            st.kill = Some(ktx);
            st.run_id = run_id;
            st.status = "idle".into();
            st.last_error = None;
            st.stderr.clear();
            st.pending.clear();
            l.asks.lock().unwrap().clear();
        }
        tokio::spawn(async move {
            while let Some(line) = rx.recv().await {
                if stdin.write_all(line.as_bytes()).await.is_err() || stdin.write_all(b"\n").await.is_err() {
                    break;
                }
                let _ = stdin.flush().await;
            }
        });
        let _ = tx.send(json!({"type":"control_request","request_id":"init","request":{"subtype":"initialize"}}).to_string());

        let app = self.clone();
        let lc = l.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if let Ok(v) = serde_json::from_str::<Value>(&line) {
                    app.handle_line(&lc, v);
                }
            }
        });
        let lc = l.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let mut st = lc.st.lock().unwrap();
                st.stderr.push(line);
                if st.stderr.len() > 30 {
                    st.stderr.remove(0);
                }
            }
        });
        self.watch_exit(l, child, krx, run_id);
        self.emit_session(l);
        self.emit(json!({"t": "accounts"}));
        Ok(())
    }

    pub(crate) fn next_run_id(&self) -> u64 {
        let mut c = self.run_counter.lock().unwrap();
        *c += 1;
        *c
    }

    pub(crate) fn apply_sudo_env(&self, cmd: &mut Command, l: &Live) {
        let port = self.cfg.read().unwrap().port;
        let path = std::env::var("PATH").unwrap_or_default();
        cmd.env("SUDO_ASKPASS", self.bin_dir.join("askpass"))
            .env("ORQUESTA_URL", format!("http://127.0.0.1:{port}"))
            .env("ORQUESTA_ASKPASS_TOKEN", &l.askpass_token)
            .env("PATH", format!("{}:{path}", self.bin_dir.join("shim").display()));
    }

    /// Espera a que termine el proceso (o se pida detenerlo) y actualiza el estado.
    pub(crate) fn watch_exit(self: &Arc<Self>, l: &Arc<Live>, mut child: tokio::process::Child, krx: oneshot::Receiver<()>, run_id: u64) {
        let app = self.clone();
        let lc = l.clone();
        tokio::spawn(async move {
            let code = tokio::select! {
                r = child.wait() => r.ok().and_then(|s| s.code()),
                _ = krx => { let _ = child.kill().await; None }
            };
            {
                let mut st = lc.st.lock().unwrap();
                if st.run_id != run_id {
                    return;
                }
                st.stdin = None;
                st.kill = None;
                st.pending.clear();
                lc.asks.lock().unwrap().clear();
                lc.ctl.lock().unwrap().clear(); // quien esperaba una respuesta recibe un error
                if code.unwrap_or(0) != 0 && st.status != "stopping" {
                    let tail = st.stderr.iter().rev().take(6).rev().cloned().collect::<Vec<_>>().join("\n");
                    st.last_error = Some(if tail.is_empty() { format!("el CLI terminó con código {code:?}") } else { tail });
                    st.status = "error".into();
                } else {
                    st.status = "stopped".into();
                }
            }
            app.emit_session(&lc);
            app.emit(json!({"t": "accounts"}));
        });
    }

    fn handle_line(&self, l: &Arc<Live>, mut v: Value) {
        if v.get("tool_use_result").is_some() {
            v["tool_use_result"] = history::tool_result(v.get("tool_use_result"));
        }
        let t = v["type"].as_str().unwrap_or("");
        let account = l.st.lock().unwrap().opts.account.clone();
        match t {
            "control_request" => {
                let req = &v["request"];
                if req["subtype"] == "can_use_tool" {
                    let p = json!({
                        "requestId": v["request_id"],
                        "tool": req["tool_name"],
                        "input": history::slim(req["input"].clone()),
                        "suggestions": req["permission_suggestions"],
                        "reason": req["decision_reason"],
                        "rawInput": req["input"],
                    });
                    {
                        let mut st = l.st.lock().unwrap();
                        st.pending.push(p);
                        st.status = "permission".into();
                    }
                    self.emit_session(l);
                } else {
                    self.write(l, json!({"type":"control_response","response":{
                        "subtype":"error","request_id":v["request_id"],"error":"no soportado por Orquesta"}}));
                }
            }
            "control_response" => {
                if let Some(tx) = v["response"]["request_id"].as_str().and_then(|id| l.ctl.lock().unwrap().remove(id)) {
                    let _ = tx.send(v["response"].clone());
                }
                let r = &v["response"]["response"];
                if let Some(cmds) = r["commands"].as_array() {
                    l.st.lock().unwrap().commands = cmds.clone();
                    self.emit(json!({"t": "commands", "sid": l.id, "commands": cmds}));
                }
                if let Some(m) = r["model"].as_str() {
                    l.st.lock().unwrap().model_actual = Some(m.to_string());
                    self.emit_session(l);
                }
            }
            "system" => {
                let sub = v["subtype"].as_str().unwrap_or("");
                {
                    let mut st = l.st.lock().unwrap();
                    if let Some(m) = v["model"].as_str() {
                        st.model_actual = Some(m.to_string());
                    }
                    if let Some(pm) = v["permissionMode"].as_str() {
                        st.opts.permission_mode = if pm == "default" { "manual".into() } else { pm.to_string() };
                    }
                }
                if sub == "init" || sub == "status" {
                    self.emit_session(l);
                }
                if sub == "compact_boundary" || sub == "api_retry" || sub == "informational" {
                    self.emit(json!({"t": "ev", "sid": l.id, "ev": v}));
                }
            }
            "assistant" | "user" => {
                if t == "assistant" && v["parent_tool_use_id"].is_null() {
                    let mut st = l.st.lock().unwrap();
                    let u = &v["message"]["usage"];
                    let ctx = u["input_tokens"].as_u64().unwrap_or(0)
                        + u["cache_read_input_tokens"].as_u64().unwrap_or(0)
                        + u["cache_creation_input_tokens"].as_u64().unwrap_or(0)
                        + u["output_tokens"].as_u64().unwrap_or(0);
                    if ctx > 0 {
                        st.ctx_tokens = ctx;
                    }
                    for b in v["message"]["content"].as_array().into_iter().flatten() {
                        if b["type"] == "text" {
                            st.last_text = b["text"].as_str().unwrap_or("").to_string();
                        }
                    }
                }
                self.emit(json!({"t": "ev", "sid": l.id, "ev": history::slim(v)}));
            }
            "stream_event" => {
                if v["parent_tool_use_id"].is_null() {
                    self.emit(json!({"t": "ev", "sid": l.id, "ev": v}));
                }
            }
            "rate_limit_event" => self.record_rate(&account, &v["rate_limit_info"]),
            "result" => {
                self.drop_asks(l);
                {
                    let mut st = l.st.lock().unwrap();
                    st.status = "idle".into();
                    st.sudo_waiting = false;
                    st.turns += 1;
                    if let Some(c) = v["total_cost_usd"].as_f64() {
                        st.cost = c;
                    }
                    // tamaño real del contexto según el CLI (depende del modelo y del plan)
                    if let Some(w) = v["modelUsage"].as_object().and_then(|m| m.values().filter_map(|x| x["contextWindow"].as_u64()).max()) {
                        st.ctx_window = Some(w);
                    }
                    if v["is_error"] == true {
                        st.last_error = v["result"].as_str().map(String::from).or_else(|| Some("error".into()));
                    }
                }
                if v["is_error"] == true && auth_error(v["result"].as_str().unwrap_or("")) {
                    self.logged_out.lock().unwrap().insert(account.clone());
                }
                self.emit(json!({"t": "ev", "sid": l.id, "ev": {
                    "type": "result", "subtype": v["subtype"], "is_error": v["is_error"],
                    "result": if v["is_error"] == true { v["result"].clone() } else { Value::Null },
                    "total_cost_usd": v["total_cost_usd"], "duration_ms": v["duration_ms"], "num_turns": v["num_turns"],
                }}));
                self.emit_session(l);
                self.emit(json!({"t": "accounts"}));
            }
            _ => {}
        }
    }

    pub(crate) fn write(&self, l: &Live, v: Value) -> bool {
        let st = l.st.lock().unwrap();
        match &st.stdin {
            Some(tx) => tx.send(v.to_string()).is_ok(),
            None => false,
        }
    }

    /// Petición de control al CLI esperando su respuesta.
    pub async fn control_wait(&self, l: &Live, req: Value, secs: u64) -> Result<Value> {
        let id = uuid::Uuid::new_v4().to_string();
        let (tx, rx) = tokio::sync::oneshot::channel();
        l.ctl.lock().unwrap().insert(id.clone(), tx);
        if !self.write(l, json!({"type":"control_request","request_id": id,"request": req})) {
            l.ctl.lock().unwrap().remove(&id);
            bail!("la sesión no está en marcha");
        }
        let r = tokio::time::timeout(std::time::Duration::from_secs(secs), rx).await;
        l.ctl.lock().unwrap().remove(&id);
        let r = match r {
            Ok(Ok(r)) => r,
            Ok(Err(_)) => bail!("el proceso terminó antes de responder"),
            Err(_) => bail!("el CLI no respondió a tiempo"),
        };
        if r["subtype"] == "error" {
            bail!("{}", r["error"].as_str().unwrap_or("error del CLI"));
        }
        Ok(r["response"].clone())
    }

    fn control(&self, l: &Live, req: Value) -> bool {
        self.write(l, json!({"type":"control_request","request_id": uuid::Uuid::new_v4().to_string(),"request": req}))
    }

    pub fn send_message(self: &Arc<Self>, l: &Arc<Live>, text: &str) -> Result<()> {
        self.send_with_images(l, text, &[])
    }

    /// Envía un mensaje con imágenes adjuntas ({media_type, data base64}).
    pub fn send_with_images(self: &Arc<Self>, l: &Arc<Live>, text: &str, images: &[Value]) -> Result<()> {
        if text.trim().is_empty() && images.is_empty() {
            bail!("mensaje vacío");
        }
        if images.len() > 10 {
            bail!("máximo 10 imágenes por mensaje");
        }
        for i in images {
            let mt = i["media_type"].as_str().unwrap_or("");
            if !["image/png", "image/jpeg", "image/gif", "image/webp"].contains(&mt) || !i["data"].is_string() {
                bail!("imagen no soportada ({mt})");
            }
        }
        // el CLI guarda el mensaje con este mismo uuid: así nadie lo muestra dos veces
        let uuid = uuid::Uuid::new_v4().to_string();
        // Punto de restauración antes de que el agente toque nada (solo en repos git). Lleva el uuid del
        // mensaje para encontrarlo al ramificar desde ese punto.
        let cwd = l.st.lock().unwrap().opts.cwd.clone();
        if crate::extra::checkpoint_for(&l.id, &cwd, if text.trim().is_empty() { "(imagen)" } else { text }, Some(&uuid)).is_some() {
            self.emit(json!({"t": "checkpoints", "sid": l.id}));
        }
        // ¿primer mensaje de una conversación nueva sin nombre? → título automático en segundo plano
        let fresh = {
            let st = l.st.lock().unwrap();
            let acp = self.cfg.read().unwrap().account(&st.opts.account).map(|a| a.is_acp()).unwrap_or(false);
            st.opts.name.is_none()
                && st.turns == 0
                && !text.trim().is_empty()
                && !text.trim_start().starts_with('/')
                && crate::extra::auto_title(&l.id).is_none()
                && if acp { st.opts.created >= crate::extra::started() && !st.events.iter().any(|e| e["type"] == "user") } else { crate::history::find(&self.roots(), &l.id).is_none() }
        };
        if fresh {
            if let Ok(rt) = tokio::runtime::Handle::try_current() {
                let (app, id, prompt, acc) = (self.clone(), l.id.clone(), text.to_string(), l.st.lock().unwrap().opts.account.clone());
                rt.spawn(async move {
                    if let Err(e) = crate::extra::retitle(app, id, Some(prompt), Some(acc)).await {
                        eprintln!("título automático: {e}");
                    }
                });
            }
        }
        if l.st.lock().unwrap().stdin.is_none() {
            self.spawn(l)?;
        }
        l.interrupted.store(false, std::sync::atomic::Ordering::Relaxed);
        if self.is_acp(l) {
            self.acp_prompt(l, text, images, &uuid);
        } else if images.is_empty() {
            self.write(l, json!({"type":"user","uuid":uuid,"message":{"role":"user","content": text}}));
        } else {
            self.write(l, json!({"type":"user","uuid":uuid,"message":{"role":"user","content": user_content(text, images)}}));
        }
        let ev = json!({"type": "user", "local": true, "uuid": uuid, "message": {"role": "user", "content": user_content(text, images)}});
        let acp = self.is_acp(l);
        {
            let mut st = l.st.lock().unwrap();
            st.status = "working".into();
            st.last_error = None;
            if !acp {
                // por si la interfaz abre la sesión antes de que Claude escriba su historial
                st.events.push(ev.clone());
                if st.events.len() > 20 {
                    st.events.remove(0);
                }
            }
        }
        self.emit(json!({"t": "ev", "sid": l.id, "ev": ev}));
        self.emit_session(l);
        Ok(())
    }

    pub fn interrupt(&self, l: &Live) -> bool {
        l.interrupted.store(true, std::sync::atomic::Ordering::Relaxed);
        if self.drop_asks(l) {
            self.emit_session(l);
        }
        if self.is_acp(l) {
            return self.acp_cancel(l);
        }
        self.control(l, json!({"subtype": "interrupt"}))
    }

    pub fn stop(&self, l: &Live) {
        let mut st = l.st.lock().unwrap();
        if let Some(k) = st.kill.take() {
            st.status = "stopping".into();
            let _ = k.send(());
        }
    }

    /// Pregunta algo al usuario en nombre de la sesión, con la misma tarjeta (y la misma API) que los permisos.
    /// `title`: qué quiere hacer («crear un subagente en …»). «Permitir siempre» la convierte en jefe.
    /// None: se interrumpió o terminó antes de responder.
    pub async fn ask_user(&self, l: &Arc<Live>, tool: &str, title: &str, input: Value) -> Option<(bool, String)> {
        let id = format!("orq-{}", uuid::Uuid::new_v4().simple());
        let (tx, rx) = oneshot::channel();
        {
            let mut st = l.st.lock().unwrap();
            st.stdin.as_ref()?; // el proceso ya terminó
            l.asks.lock().unwrap().insert(id.clone(), tx);
            st.pending.push(json!({"requestId": id, "own": true, "tool": tool, "title": title, "input": input, "suggestions": [{"type": "boss"}]}));
            st.status = "permission".into();
        }
        self.emit_session(l);
        rx.await.ok()
    }

    /// Retira las preguntas de Orquesta sin responder. Devuelve si había alguna.
    fn drop_asks(&self, l: &Live) -> bool {
        let mut st = l.st.lock().unwrap();
        let n = st.pending.len();
        st.pending.retain(|p| p["own"] != true);
        l.asks.lock().unwrap().clear();
        let had = st.pending.len() < n;
        if had && st.pending.is_empty() && st.status == "permission" {
            st.status = "working".into();
        }
        had
    }

    pub fn answer_permission(&self, l: &Arc<Live>, request_id: &str, allow: bool, always: bool, message: Option<String>) -> Result<()> {
        self.answer_permission_with(l, request_id, allow, always, message, &Value::Null)
    }

    /// `answers`: respuestas a una pregunta del agente (AskUserQuestion), {"<pregunta>": "<respuesta>"}.
    pub fn answer_permission_with(
        &self, l: &Arc<Live>, request_id: &str, allow: bool, always: bool, message: Option<String>, answers: &Value,
    ) -> Result<()> {
        let p = {
            let mut st = l.st.lock().unwrap();
            let idx = st
                .pending
                .iter()
                .position(|p| p["requestId"].as_str() == Some(request_id))
                .ok_or_else(|| anyhow!("esa solicitud ya no está pendiente"))?;
            let p = st.pending.remove(idx);
            if st.pending.is_empty() {
                st.status = "working".into();
            }
            p
        };
        if p["own"] == true {
            if allow && always {
                l.st.lock().unwrap().opts.boss = true;
                self.persist_opts(l);
            }
            if let Some(tx) = l.asks.lock().unwrap().remove(request_id) {
                let _ = tx.send((allow, message.unwrap_or_default()));
            }
            self.emit_session(l);
            return Ok(());
        }
        if self.is_acp(l) {
            self.acp_answer(l, &p, allow, always);
            self.emit_session(l);
            return Ok(());
        }
        let response = if allow {
            let mut r = json!({"behavior": "allow", "updatedInput": p["rawInput"]});
            if answers.is_object() && r["updatedInput"].is_object() {
                r["updatedInput"]["answers"] = answers.clone();
            }
            if always && p["suggestions"].is_array() {
                r["updatedPermissions"] = p["suggestions"].clone();
            }
            r
        } else {
            json!({"behavior": "deny", "message": message.unwrap_or_else(|| "El usuario rechazó esta acción.".into())})
        };
        self.write(l, json!({"type":"control_response","response":{
            "subtype":"success","request_id": request_id,"response": response}}));
        self.emit_session(l);
        Ok(())
    }

    /// Cambia ajustes. Modelo y modo se aplican en vivo; el resto reinicia el proceso (reanudando).
    pub fn update_settings(self: &Arc<Self>, l: &Arc<Live>, patch: &Value) -> Result<Value> {
        if let Some(a) = patch.get("account").and_then(|x| x.as_str()) {
            let (from, to) = (self.account(&l.st.lock().unwrap().opts.account.clone())?, self.account(a)?);
            if from.kind != to.kind && !(from.kind.is_empty() && to.kind == "claude" || from.kind == "claude" && to.kind.is_empty()) {
                bail!("no se puede pasar una conversación entre motores distintos (Claude, OpenCode, Codex): crea una sesión nueva");
            }
        }
        if self.is_acp(l) {
            if let Some(c) = patch.get("config") {
                self.acp_set_option(l, c["id"].as_str().unwrap_or(""), c["value"].as_str().unwrap_or(""));
                return Ok(json!({"restarted": false}));
            }
            if let Some(m) = patch.get("model").and_then(|x| x.as_str()) {
                self.acp_set_option(l, "model", m);
                return Ok(json!({"restarted": false}));
            }
        }
        let (running, busy, old) = {
            let st = l.st.lock().unwrap();
            (st.stdin.is_some(), st.status == "working" || st.status == "permission", st.opts.clone())
        };
        let mut new = old.clone();
        let s = |k: &str| patch.get(k).and_then(|x| x.as_str()).map(String::from);
        if let Some(m) = s("model") {
            new.model = m;
        }
        if let Some(m) = s("permission_mode") {
            new.permission_mode = m;
        }
        if let Some(m) = s("effort") {
            new.effort = m;
        }
        if let Some(a) = s("account") {
            self.account(&a)?;
            new.account = a;
        }
        if patch.get("autocompact").is_some() {
            new.autocompact = s("autocompact").filter(|x| !x.is_empty() && x != "default");
        }
        if let Some(b) = patch.get("sudo").and_then(|x| x.as_bool()) {
            new.sudo = b;
        }
        if let Some(b) = patch.get("boss").and_then(|x| x.as_bool()) {
            new.boss = b;
        }
        if let Some(n) = s("name") {
            new.name = if n.trim().is_empty() { None } else { Some(n) };
        }
        if let Some(m) = patch.get("mcp") {
            new.mcp = m.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect());
        }
        if let Some(d) = patch.get("add_dirs").and_then(|x| x.as_array()) {
            new.add_dirs = d.iter().filter_map(|x| x.as_str().map(String::from)).collect();
        }
        let needs_restart = new.effort != old.effort
            || new.account != old.account
            || new.autocompact != old.autocompact
            || new.sudo != old.sudo
            || new.boss != old.boss
            || new.add_dirs != old.add_dirs
            || new.mcp != old.mcp;
        if running && needs_restart && busy {
            bail!("espera a que termine el turno (o interrúmpelo) para cambiar eso");
        }
        l.st.lock().unwrap().opts = new.clone();
        self.persist_opts(l);
        let mut restarted = false;
        if running {
            if needs_restart {
                self.stop(l);
                restarted = true;
            } else if self.is_acp(l) {
                if new.permission_mode != old.permission_mode {
                    self.acp_set_option(l, "mode", &new.permission_mode);
                }
            } else {
                if new.model != old.model {
                    self.control(l, json!({"subtype": "set_model", "model": new.model}));
                }
                if new.permission_mode != old.permission_mode {
                    self.control(l, json!({"subtype": "set_permission_mode", "mode": new.permission_mode}));
                }
            }
        }
        self.emit_session(l);
        Ok(json!({"restarted": restarted}))
    }

    /// Espera a que la sesión deje de trabajar (o pida permiso) o venza el plazo.
    pub async fn wait_idle(&self, l: &Arc<Live>, secs: u64) -> String {
        let mut rx = l.changed.subscribe();
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(secs);
        loop {
            let status = l.st.lock().unwrap().status.clone();
            if status != "working" && status != "stopping" {
                return status;
            }
            tokio::select! {
                r = rx.changed() => if r.is_err() { return status },
                _ = tokio::time::sleep_until(deadline) => return "timeout".into(),
            }
        }
    }

    // ------------------------------------------------------------- sudo

    pub async fn sudo_unlock(&self, pw: &str) -> Result<()> {
        let mut child = Command::new("sudo")
            .args(["-S", "-k", "-v", "-p", ""])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?;
        if let Some(mut si) = child.stdin.take() {
            si.write_all(format!("{pw}\n").as_bytes()).await?;
        }
        let out = tokio::time::timeout(std::time::Duration::from_secs(20), child.wait_with_output()).await??;
        let _ = Command::new("sudo").arg("-k").status().await;
        if !out.status.success() {
            bail!("contraseña incorrecta o sin permisos de sudo");
        }
        *self.sudo_pw.lock().unwrap() = Some(pw.to_string());
        self.sudo_set.notify_waiters();
        self.emit(json!({"t": "sudo", "unlocked": true}));
        Ok(())
    }

    pub fn sudo_lock(&self) {
        *self.sudo_pw.lock().unwrap() = None;
        self.emit(json!({"t": "sudo", "unlocked": false}));
    }

    /// Lo llama el helper SUDO_ASKPASS de una sesión con sudo activado.
    pub async fn askpass(&self, token: &str) -> Option<String> {
        let l = {
            let s = self.sessions.lock().unwrap();
            s.values().find(|l| l.askpass_token == token).cloned()
        }?;
        if !l.st.lock().unwrap().opts.sudo {
            return None;
        }
        let notified = self.sudo_set.notified();
        if let Some(pw) = self.sudo_pw.lock().unwrap().clone() {
            return Some(pw);
        }
        l.st.lock().unwrap().sudo_waiting = true;
        self.emit_session(&l);
        self.emit(json!({"t": "sudo_needed", "sid": l.id}));
        let _ = tokio::time::timeout(std::time::Duration::from_secs(120), notified).await;
        l.st.lock().unwrap().sudo_waiting = false;
        self.emit_session(&l);
        self.sudo_pw.lock().unwrap().clone()
    }
}

/// Sin ventana abierta, avisa por el escritorio cuando una sesión pide permiso, sudo o termina.
/// Clic en «Abrir» vuelve a abrir la ventana.
pub async fn notify_when_windowless(app: Arc<App>) {
    let mut rx = app.tx.subscribe();
    let mut last: HashMap<String, String> = HashMap::new();
    loop {
        let msg = match rx.recv().await {
            Ok(m) => m,
            Err(broadcast::error::RecvError::Lagged(_)) => continue,
            Err(_) => return,
        };
        let Ok(v) = serde_json::from_str::<Value>(&msg) else { continue };
        let windowless = app.windows.load(std::sync::atomic::Ordering::Relaxed) == 0;
        let title_of = |s: &Value| -> String {
            s["opts"]["name"].as_str().map(String::from).unwrap_or_else(|| {
                let cwd = s["opts"]["cwd"].as_str().unwrap_or("");
                cwd.rsplit('/').next().unwrap_or(cwd).to_string()
            })
        };
        match v["t"].as_str() {
            Some("session") => {
                let s = &v["s"];
                let id = s["id"].as_str().unwrap_or("").to_string();
                let st = s["status"].as_str().unwrap_or("").to_string();
                let prev = last.insert(id, st.clone()).unwrap_or_default();
                if !windowless || prev == st {
                    continue;
                }
                if st == "permission" {
                    desktop_notify(&app, "Orquesta: pide permiso", &format!("«{}» quiere {}", title_of(s), wants(&s["pending"][0])));
                } else if prev == "working" && st == "idle" && s["opts"]["parent"].is_null() {
                    desktop_notify(&app, "Orquesta", &format!("«{}» terminó", title_of(s)));
                } else if st == "error" {
                    desktop_notify(&app, "Orquesta: error", &format!("«{}» se detuvo con un error", title_of(s)));
                }
            }
            Some("outbox") if windowless && !v["added"].is_null() => {
                desktop_notify(&app, "Orquesta: mensaje por aprobar", &format!("Para {}", v["added"]["title"].as_str().unwrap_or("")))
            }
            Some("diag") if windowless && v["broken"].as_array().is_some_and(|b| !b.is_empty()) => {
                let b: Vec<&str> = v["broken"].as_array().into_iter().flatten().filter_map(|x| x.as_str()).collect();
                desktop_notify(&app, "Orquesta: algo dejó de funcionar", &b.join("\n"))
            }
            Some("pr") if windowless => {
                let title = v["sid"].as_str().map(|id| crate::api::title_of(&app, id)).unwrap_or_default();
                for n in v["news"].as_array().into_iter().flatten().filter_map(|x| x.as_str()) {
                    desktop_notify(&app, "Orquesta", &format!("{n} («{title}»)"));
                }
            }
            Some("sudo_needed") if windowless => desktop_notify(&app, "Orquesta: sudo", "Una sesión necesita la contraseña de sudo"),
            _ => {}
        }
    }
}

fn desktop_notify(app: &App, title: &str, body: &str) {
    let (title, body, exe) = (title.to_string(), body.to_string(), app.exe.clone());
    let icon = config::state_dir().join("electron/icon.png");
    std::thread::spawn(move || {
        let out = std::process::Command::new("notify-send")
            .envs(crate::extra::desktop_env())
            .args(["-a", "Orquesta", "-i"])
            .arg(&icon)
            .args(["--wait", "-A", "open=Abrir", &title, &body])
            .stdin(Stdio::null())
            .output();
        if let Ok(o) = out {
            if String::from_utf8_lossy(&o.stdout).trim() == "open" {
                let _ = std::process::Command::new(exe).envs(crate::extra::desktop_env()).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
            }
        }
    });
}

fn install_helpers(bin_dir: &std::path::Path, exe: &std::path::Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let askpass = bin_dir.join("askpass");
    std::fs::write(&askpass, format!("#!/bin/sh\nexec '{}' askpass \"$@\"\n", exe.display()))?;
    std::fs::set_permissions(&askpass, std::fs::Permissions::from_mode(0o755))?;
    let real = ["/usr/bin/sudo", "/bin/sudo", "/usr/local/bin/sudo"]
        .into_iter()
        .find(|p| std::path::Path::new(p).exists())
        .unwrap_or("/usr/bin/sudo");
    let shim = bin_dir.join("shim/sudo");
    std::fs::write(&shim, format!("#!/bin/sh\nexec {real} -A \"$@\"\n"))?;
    std::fs::set_permissions(&shim, std::fs::Permissions::from_mode(0o755))?;
    Ok(())
}
