//! API local para otras apps del usuario (Puente…). HTTP sobre un socket Unix privado (0600): no hay puerto
//! de red ni se puede llamar desde un navegador. Además exige el token de `<config>/api-token`.
//! El contrato está documentado en API.md; los cambios incompatibles suben `API_VERSION`.
use crate::app::{App, Live, SessionOpts, now};
use crate::{config, history};
use anyhow::{Result, anyhow};
use axum::extract::{DefaultBodyLimit, FromRequest, Path, Query, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use tokio::sync::watch;

pub const API_VERSION: u32 = 1;
/// Imágenes en base64: hasta 10 por mensaje.
pub const MAX_BODY: usize = 64 * 1024 * 1024;

// ================================================================ bus de eventos con memoria

struct Item {
    seq: u64,
    at: u64,
    t: String,
    sid: String,
    json: Arc<str>,
}

#[derive(Default)]
struct BusIn {
    next: u64,
    items: VecDeque<Item>,
    bytes: usize,
    /// Texto que el agente está escribiendo ahora (aún sin mensaje completo), por sesión.
    partial: HashMap<String, String>,
}

/// Guarda los últimos eventos numerados, para que un cliente que se reconecta no pierda nada.
pub struct Bus {
    pub epoch: String,
    inner: Mutex<BusIn>,
    seq: watch::Sender<u64>,
}

const KEEP: usize = 8000;
const KEEP_BYTES: usize = 24 * 1024 * 1024;

impl Bus {
    pub fn new() -> Bus {
        Bus {
            epoch: uuid::Uuid::new_v4().simple().to_string()[..8].to_string(),
            inner: Mutex::new(BusIn { next: 1, ..Default::default() }),
            seq: watch::channel(0).0,
        }
    }

    pub fn push(&self, v: &Value) {
        let t = v["t"].as_str().unwrap_or("").to_string();
        let sid = v["sid"].as_str().or(v["s"]["id"].as_str()).unwrap_or("").to_string();
        let mut body = v.to_string();
        if body.len() > 200_000 {
            body = history::slim(v.clone()).to_string(); // sin los datos de las imágenes
        }
        let seq = {
            let mut b = self.inner.lock().unwrap();
            if t == "ev" {
                let e = &v["ev"];
                match e["type"].as_str() {
                    Some("stream_event") => {
                        let x = &e["event"];
                        if x["type"] == "content_block_start" && x["content_block"]["type"] == "text" {
                            b.partial.insert(sid.clone(), String::new());
                        } else if let Some(d) = x["delta"]["text"].as_str().filter(|_| x["delta"]["type"] == "text_delta") {
                            b.partial.entry(sid.clone()).or_default().push_str(d);
                        }
                    }
                    Some("assistant") if e["parent_tool_use_id"].is_null() => {
                        b.partial.remove(&sid);
                    }
                    Some("result") => {
                        b.partial.remove(&sid);
                    }
                    _ => {}
                }
            } else if t == "closed" {
                b.partial.remove(&sid);
            }
            let seq = b.next;
            b.next += 1;
            b.bytes += body.len();
            b.items.push_back(Item { seq, at: now(), t, sid, json: body.into() });
            while b.items.len() > KEEP || b.bytes > KEEP_BYTES {
                match b.items.pop_front() {
                    Some(i) => b.bytes -= i.json.len(),
                    None => break,
                }
            }
            seq
        };
        self.seq.send_modify(|s| *s = (*s).max(seq));
    }

    fn last(&self) -> u64 {
        self.inner.lock().unwrap().next - 1
    }

    fn cursor(&self, seq: u64) -> String {
        format!("{}:{seq}", self.epoch)
    }

    /// Posición de un cursor; None si es de otra ejecución o ya no están los eventos siguientes.
    fn resume(&self, cursor: &str) -> Option<u64> {
        let (e, n) = cursor.split_once(':')?;
        let n: u64 = n.parse().ok()?;
        let b = self.inner.lock().unwrap();
        let oldest = b.items.front().map(|i| i.seq).unwrap_or(b.next);
        (e == self.epoch && n < b.next && n + 1 >= oldest).then_some(n)
    }

    fn partial(&self, sid: &str) -> String {
        self.inner.lock().unwrap().partial.get(sid).cloned().unwrap_or_default()
    }

    /// Mensajes de una sesión emitidos hace poco (pueden no estar aún en su archivo).
    fn recent(&self, sid: &str, upto: u64, secs: u64) -> Vec<Value> {
        let since = now().saturating_sub(secs);
        let b = self.inner.lock().unwrap();
        b.items
            .iter()
            .filter(|i| i.sid == sid && i.t == "ev" && i.seq <= upto && i.at >= since)
            .filter_map(|i| serde_json::from_str::<Value>(&i.json).ok())
            .map(|v| v["ev"].clone())
            .filter(|e| match e["type"].as_str() {
                Some("user" | "assistant") => e["uuid"].is_string() && e["parent_tool_use_id"].is_null(),
                Some("system") => e["subtype"] == "compact_boundary" && e["uuid"].is_string(),
                _ => false,
            })
            .collect()
    }
}

// ================================================================ avisos

/// Publica eventos «notice» (terminó, pide permiso, sudo, error) listos para mostrar como notificación.
pub async fn notices(app: Arc<App>) {
    let mut rx = app.tx.subscribe();
    let mut last: HashMap<String, (String, HashSet<String>)> = HashMap::new();
    loop {
        let msg = match rx.recv().await {
            Ok(m) => m,
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
            Err(_) => return,
        };
        if !msg.contains("\"session\"") && !msg.contains("\"sudo_needed\"") {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(&msg) else { continue };
        let (id, kind, body, child) = match v["t"].as_str() {
            Some("sudo_needed") => {
                let id = v["sid"].as_str().unwrap_or("").to_string();
                let child = app.live(&id).is_some_and(|l| l.st.lock().unwrap().opts.parent.is_some());
                (id, "sudo", "Necesita la contraseña de sudo".to_string(), child)
            }
            Some("session") => {
                let s = &v["s"];
                let id = s["id"].as_str().unwrap_or("").to_string();
                let st = s["status"].as_str().unwrap_or("").to_string();
                let child = !s["opts"]["parent"].is_null();
                let reqs: HashSet<String> =
                    s["pending"].as_array().into_iter().flatten().filter_map(|p| p["requestId"].as_str().map(String::from)).collect();
                let (prev, old) = last.insert(id.clone(), (st.clone(), reqs.clone())).unwrap_or_default();
                if let Some(p) = s["pending"].as_array().into_iter().flatten().find(|p| !old.contains(p["requestId"].as_str().unwrap_or(""))) {
                    (id, "permission", format!("Quiere usar {}", p["tool"].as_str().unwrap_or("una herramienta")), child)
                } else if matches!(prev.as_str(), "working" | "permission") && (st == "idle" || st == "error") {
                    let live = app.live(&id);
                    if live.as_ref().is_some_and(|l| l.interrupted.swap(false, Ordering::Relaxed)) {
                        continue; // lo detuvo el usuario
                    }
                    match s["lastError"].as_str() {
                        Some(e) => (id, "error", clip(e, 300), child),
                        None if child => continue, // de las tareas avisa su jefe
                        None => {
                            let text = live.map(|l| l.st.lock().unwrap().last_text.clone()).unwrap_or_default();
                            (id, "finished", clip(&text, 300), child)
                        }
                    }
                } else {
                    continue;
                }
            }
            _ => continue,
        };
        let app2 = app.clone();
        let id2 = id.clone();
        let title = tokio::task::spawn_blocking(move || title_of(&app2, &id2)).await.unwrap_or_default();
        app.bus.push(&json!({"t": "notice", "sid": id, "kind": kind, "title": title, "body": body, "child": child, "at": now()}));
    }
}

fn clip(s: &str, n: usize) -> String {
    let one = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > n { format!("{}…", one.chars().take(n).collect::<String>()) } else { one }
}

pub(crate) fn title_of(app: &App, id: &str) -> String {
    let opts = app.live(id).map(|l| l.st.lock().unwrap().opts.clone()).or_else(|| app.meta.lock().unwrap().get(id).cloned());
    if let Some(n) = opts.as_ref().and_then(|o| o.name.clone()) {
        return n;
    }
    let keys = [Some(id.to_string()), opts.as_ref().and_then(|o| o.engine_id.clone())];
    if let Some(it) = app.hist.scan(&app.roots()).into_iter().find(|i| i.id == id) {
        return crate::extra::shown_title(id, it.custom, &it.title);
    }
    for list in app.acp_hist.lock().unwrap().values() {
        if let Some(i) = list.iter().find(|i| keys.iter().flatten().any(|k| *k == i.id)) {
            return crate::extra::shown_title(id, false, &i.title);
        }
    }
    crate::extra::shown_title(id, false, opts.map(|o| o.cwd.rsplit('/').next().unwrap_or("").to_string()).as_deref().unwrap_or("Conversación"))
}

// ================================================================ sesiones abiertas desde fuera

/// Las sesiones usadas solo desde la API no ocupan memoria para siempre: tras una hora sin uso se detiene su
/// proceso (la conversación queda abierta y se reanuda sola con el siguiente mensaje).
pub async fn reaper(app: Arc<App>) {
    let mut tick = tokio::time::interval(std::time::Duration::from_secs(60));
    let mut since: HashMap<String, u64> = HashMap::new();
    loop {
        tick.tick().await;
        let all: Vec<Arc<Live>> = app.sessions.lock().unwrap().values().cloned().collect();
        let mut seen = HashSet::new();
        for l in all {
            let idle = {
                let st = l.st.lock().unwrap();
                st.remote && st.status == "idle" && st.stdin.is_some()
            };
            if !idle {
                continue;
            }
            seen.insert(l.id.clone());
            if now().saturating_sub(*since.entry(l.id.clone()).or_insert_with(now)) >= 3600 {
                app.stop(&l);
            }
        }
        since.retain(|k, _| seen.contains(k));
    }
}

// ================================================================ servidor

pub fn socket_path() -> PathBuf {
    if std::env::var_os("ORQUESTA_STATE_DIR").is_some() {
        return config::state_dir().join("api.sock"); // núcleo aislado (pruebas)
    }
    let run = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| format!("/run/user/{}", unsafe { libc::getuid() }));
    PathBuf::from(run).join("orquesta").join("api.sock")
}

fn token_path() -> PathBuf {
    config::config_dir().join("api-token")
}

fn load_token() -> Result<String> {
    if let Ok(t) = std::fs::read_to_string(token_path()) {
        if t.trim().len() >= 32 {
            return Ok(t.trim().to_string());
        }
    }
    let t = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
    config::write_private(&token_path(), &t)?;
    Ok(t)
}

#[derive(Clone)]
struct Api {
    app: Arc<App>,
    token: Arc<str>,
}

type S = State<Api>;

static SEEN: AtomicU64 = AtomicU64::new(0);

/// Última vez que otra app usó la API (0 = nunca en esta ejecución).
pub fn last_seen() -> u64 {
    SEEN.load(Ordering::Relaxed)
}

pub fn serve(app: Arc<App>) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let path = socket_path();
    let token: Arc<str> = load_token()?.into();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    let _ = std::fs::remove_file(&path); // de una ejecución anterior
    let listener = tokio::net::UnixListener::bind(&path)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    let api = Api { app, token };
    let router = Router::new()
        .route("/v1/info", get(info))
        .route("/v1/state", get(state))
        .route("/v1/events", get(events_all))
        .route("/v1/conversations", get(list).post(create))
        .route("/v1/conversations/{id}", get(read).patch(settings).delete(remove))
        .route("/v1/conversations/{id}/events", get(events_one))
        .route("/v1/conversations/{id}/messages", post(send))
        .route("/v1/conversations/{id}/permissions/{req}", post(permission))
        .route("/v1/conversations/{id}/children", get(children))
        .route("/v1/conversations/{id}/branches", get(branches).post(branch_create))
        .route("/v1/conversations/{id}/marks", get(marks).post(mark_add))
        .route("/v1/conversations/{id}/marks/{mark}", axum::routing::patch(mark_rename).delete(mark_delete))
        .route("/v1/conversations/{id}/context", get(context))
        .route("/v1/conversations/{id}/{action}", post(action))
        .route("/v1/voice", get(voice))
        .route("/v1/voice/{action}", post(voice_action))
        .route("/v1/sudo/{action}", post(sudo))
        .route("/v1/rpc/{method}", post(rpc))
        .fallback(|| async { fail(StatusCode::NOT_FOUND, "ruta desconocida") })
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .layer(middleware::from_fn_with_state(api.clone(), guard))
        .with_state(api);
    tokio::spawn(async move {
        if let Err(e) = axum::serve(listener, router).await {
            eprintln!("API local: {e}");
        }
    });
    Ok(())
}

async fn guard(State(api): S, req: Request, next: Next) -> Response {
    let sent = req.headers().get(header::AUTHORIZATION).and_then(|h| h.to_str().ok()).and_then(|h| h.strip_prefix("Bearer ")).unwrap_or("");
    let same = sent.len() == api.token.len() && sent.bytes().zip(api.token.bytes()).fold(0u8, |a, (x, y)| a | (x ^ y)) == 0;
    if !same {
        return fail(StatusCode::UNAUTHORIZED, "token inválido (está en ~/.config/orquesta/api-token)");
    }
    if !api.app.cfg.read().unwrap().remote.enabled {
        return fail(StatusCode::FORBIDDEN, "el acceso desde otras apps está desactivado en Orquesta (Ajustes)");
    }
    SEEN.store(now(), Ordering::Relaxed);
    next.run(req).await
}

fn fail(code: StatusCode, msg: &str) -> Response {
    (code, Json(json!({"error": msg}))).into_response()
}

/// Error con su código HTTP.
struct Fail(StatusCode, String);

impl From<anyhow::Error> for Fail {
    fn from(e: anyhow::Error) -> Self {
        let m = e.to_string();
        let code = if m.contains("no está abierta") || m.contains("ya no está pendiente") || m.contains("espera a que termine") || m.contains("interrumpe la sesión") {
            StatusCode::CONFLICT
        } else {
            StatusCode::BAD_REQUEST
        };
        Fail(code, m)
    }
}

impl IntoResponse for Fail {
    fn into_response(self) -> Response {
        fail(self.0, &self.1)
    }
}

type R = std::result::Result<Json<Value>, Fail>;

/// Cuerpo JSON; vacío equivale a `{}` y los errores salen en el formato de la API.
struct Body(Value);

impl<T: Send + Sync> FromRequest<T> for Body {
    type Rejection = Fail;
    async fn from_request(req: Request, st: &T) -> std::result::Result<Self, Fail> {
        let raw = axum::body::Bytes::from_request(req, st).await.map_err(|e| Fail(e.status(), e.body_text()))?;
        if raw.iter().all(u8::is_ascii_whitespace) {
            return Ok(Body(json!({})));
        }
        match serde_json::from_slice::<Value>(&raw) {
            Ok(v) if v.is_object() => Ok(Body(v)),
            _ => Err(Fail(StatusCode::BAD_REQUEST, "el cuerpo debe ser un objeto JSON".into())),
        }
    }
}

/// Ejecuta algo bloqueante (leer historial, git…) fuera del hilo asíncrono.
async fn run<F>(f: F) -> R
where
    F: FnOnce() -> std::result::Result<Value, Fail> + Send + 'static,
{
    match tokio::task::spawn_blocking(f).await {
        Ok(r) => r.map(Json),
        Err(e) => Err(Fail(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())),
    }
}

fn forbidden(msg: &str) -> Fail {
    Fail(StatusCode::FORBIDDEN, msg.into())
}

/// Id propio de Orquesta para una conversación que existe.
fn known(app: &App, id: &str) -> std::result::Result<String, Fail> {
    let ok = !id.is_empty() && id.len() <= 100 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    let own = if ok { app.own_id(id) } else { String::new() };
    let exists = ok
        && (app.live(&own).is_some()
            || app.meta.lock().unwrap().contains_key(&own)
            || app.acp_hist.lock().unwrap().values().flatten().any(|i| i.id == id)
            || history::find(&app.roots(), &own).is_some());
    if exists { Ok(own) } else { Err(Fail(StatusCode::NOT_FOUND, "no existe esa conversación".into())) }
}

fn sudo_allowed(app: &App, body: &Value) -> std::result::Result<(), Fail> {
    if body["sudo"] == true && !app.cfg.read().unwrap().remote.sudo {
        return Err(forbidden("sudo desde otras apps está desactivado en Orquesta (Ajustes)"));
    }
    Ok(())
}

/// Con sudo apagado para otras apps tampoco se puede manejar una conversación que ya lo tiene.
fn sudo_conv(app: &App, id: &str) -> std::result::Result<(), Fail> {
    let opts = app.live(id).map(|l| l.st.lock().unwrap().opts.clone()).or_else(|| app.meta.lock().unwrap().get(id).cloned());
    if opts.is_some_and(|o| o.sudo) && !app.cfg.read().unwrap().remote.sudo {
        return Err(forbidden("esta conversación tiene sudo y el sudo desde otras apps está desactivado en Orquesta (manda settings.sudo=false para quitárselo)"));
    }
    Ok(())
}

// ---------------------------------------------------------------- estado

fn info_json(app: &App) -> Value {
    let cfg = app.cfg.read().unwrap();
    json!({
        "app": "orquesta", "api": API_VERSION, "version": env!("CARGO_PKG_VERSION"), "pid": std::process::id(),
        "started": crate::extra::started(), "service": app.service, "window": app.windows.load(Ordering::Relaxed) > 0,
        "sudo": {"allowed": cfg.remote.sudo, "unlocked": app.sudo_pw.lock().unwrap().is_some()},
        "cursor": app.bus.cursor(app.bus.last()),
    })
}

async fn info(State(api): S) -> Json<Value> {
    Json(info_json(&api.app))
}

async fn state(State(api): S) -> R {
    run(move || {
        let app = &api.app;
        let mut v = info_json(app);
        let cfg = app.cfg.read().unwrap().clone();
        v["accounts"] = crate::ui::accounts(app);
        v["defaultAccount"] = json!(cfg.default_account);
        v["defaults"] = json!(cfg.defaults);
        v["favorites"] = json!(cfg.favorites);
        v["prompts"] = json!(cfg.prompts);
        v["schedules"] = json!(cfg.schedules);
        // nunca se entregan comandos ni claves de los MCP
        v["mcpServers"] = json!(cfg.mcp_servers.iter().map(|m| json!({"name": m.name, "default_on": m.default_on})).collect::<Vec<_>>());
        v["home"] = json!(config::home());
        v["options"] = json!({
            "models": [["fable", "Fable"], ["opus", "Opus"], ["sonnet", "Sonnet"], ["haiku", "Haiku"]],
            "efforts": [["low", "Bajo"], ["medium", "Medio"], ["high", "Alto"], ["xhigh", "Muy alto"], ["max", "Máximo"]],
            "permissionModes": [["manual", "Preguntar"], ["acceptEdits", "Aceptar ediciones"], ["auto", "Automático"], ["plan", "Planificar"], ["dontAsk", "Sin preguntar"], ["bypassPermissions", "Sin restricciones"]],
            "opencodeModels": *app.oc_models.lock().unwrap(),
        });
        v["open"] = json!(open_rows(app));
        Ok(v)
    })
    .await
}

/// Resumen de una conversación (abierta o no).
fn row(app: &App, id: &str, title: String, cwd: Option<String>, account: Option<String>, mtime: u64, children: usize) -> Value {
    let l = app.live(id);
    let o: Option<SessionOpts> = l.as_ref().map(|l| l.st.lock().unwrap().opts.clone()).or_else(|| app.meta.lock().unwrap().get(id).cloned());
    let mut v = json!({
        "id": id, "title": title, "cwd": o.as_ref().map(|o| o.cwd.clone()).or(cwd), "mtime": mtime, "children": children,
        "account": o.as_ref().map(|o| o.account.clone()).filter(|a| !a.is_empty()).or(account),
        "open": l.is_some(), "status": "closed", "pending": 0,
        "parent": o.as_ref().and_then(|o| o.parent.clone()), "branch": o.as_ref().and_then(|o| o.branch.clone()),
        "fork": o.as_ref().and_then(|o| o.fork.clone()),
        "model": o.as_ref().map(|o| o.model.clone()), "effort": o.as_ref().map(|o| o.effort.clone()),
        "permission_mode": o.as_ref().map(|o| o.permission_mode.clone()), "boss": o.as_ref().is_some_and(|o| o.boss),
        "sudo": o.as_ref().is_some_and(|o| o.sudo),
    });
    if let Some(l) = l {
        let st = l.st.lock().unwrap();
        v["status"] = json!(st.status);
        v["pending"] = json!(st.pending.len());
        v["sudoWaiting"] = json!(st.sudo_waiting);
        v["lastError"] = json!(st.last_error);
    }
    v
}

fn open_rows(app: &App) -> Vec<Value> {
    let ids: Vec<(String, SessionOpts)> =
        app.sessions.lock().unwrap().values().map(|l| (l.id.clone(), l.st.lock().unwrap().opts.clone())).collect();
    let mut v: Vec<Value> = ids
        .into_iter()
        .map(|(id, o)| {
            let t = title_of(app, &id);
            row(app, &id, t, None, None, o.created, app.children_count(&id))
        })
        .collect();
    v.sort_by(|a, b| b["mtime"].as_u64().cmp(&a["mtime"].as_u64()));
    v
}

async fn list(State(api): S, Query(q): Query<HashMap<String, String>>) -> R {
    run(move || {
        let app = &api.app;
        let text = q.get("q").cloned().unwrap_or_default();
        let limit: usize = q.get("limit").and_then(|x| x.parse().ok()).unwrap_or(100).clamp(1, 2000);
        let cwd = q.get("cwd").map(|c| config::expand(c).to_string_lossy().to_string());
        let account = q.get("account").cloned();
        let only_open = q.get("open").is_some_and(|x| x == "1");
        let mut out: Vec<Value> = vec![];
        let mut ids = HashSet::new();
        for r in app.history(&text, usize::MAX) {
            let id = app.own_id(&r.item.id);
            ids.insert(id.clone());
            let title = r.name.clone().unwrap_or(r.item.title);
            out.push(row(app, &id, title, r.item.cwd, r.account, r.item.mtime, r.children));
        }
        // recién creadas: aún no están en el historial
        let low = text.to_lowercase();
        for v in open_rows(app) {
            let id = v["id"].as_str().unwrap_or("").to_string();
            if v["parent"].is_null() && !ids.contains(&id) && v["title"].as_str().unwrap_or("").to_lowercase().contains(&low) {
                out.push(v);
            }
        }
        out.retain(|v| {
            cwd.as_deref().is_none_or(|c| v["cwd"].as_str() == Some(c))
                && account.as_deref().is_none_or(|a| v["account"].as_str() == Some(a))
                && (!only_open || v["open"] == true)
        });
        out.sort_by(|a, b| b["mtime"].as_u64().cmp(&a["mtime"].as_u64()));
        let total = out.len();
        out.truncate(limit);
        Ok(json!({"conversations": out, "total": total}))
    })
    .await
}

// ---------------------------------------------------------------- una conversación

/// OpenCode/Codex reenvían el historial al reabrir: se espera para no mezclarlo con lo nuevo.
fn wait_loaded(l: &Live) {
    for _ in 0..100 {
        let loading = {
            let st = l.st.lock().unwrap();
            st.stdin.is_some() && st.acp.as_ref().is_some_and(|a| a.loading())
        };
        if !loading {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

async fn read(State(api): S, Path(id): Path<String>, Query(q): Query<HashMap<String, String>>) -> R {
    run(move || {
        let app = &api.app;
        let own = known(app, &id)?;
        // OpenCode/Codex solo entregan su historial con la sesión abierta
        let acp = app.conv_is_acp(&own);
        if acp {
            let l = app.open_session(&own)?;
            wait_loaded(&l);
        }
        let limit: usize = q.get("limit").and_then(|x| x.parse().ok()).unwrap_or(200).clamp(1, 5000);
        let seq = app.bus.last();
        let mut events = app.transcript_n(&own, limit + 1);
        let truncated = events.len() > limit;
        if truncated {
            events.drain(0..events.len() - limit);
        }
        if !acp {
            let have: HashSet<String> = events.iter().filter_map(|e| e["uuid"].as_str().map(String::from)).collect();
            events.extend(app.bus.recent(&own, seq, 15).into_iter().filter(|e| !have.contains(e["uuid"].as_str().unwrap_or(""))));
        }
        let live = app.live(&own);
        let title = title_of(app, &own);
        let it = app.hist.scan(&app.roots()).into_iter().find(|i| i.id == own);
        let mtime = it.as_ref().map(|i| i.mtime).unwrap_or(0);
        let account = app.guess_account(&own, it.as_ref().and_then(|i| i.org.as_deref()));
        let conv = row(app, &own, title, it.and_then(|i| i.cwd), account, mtime, app.children_count(&own));
        Ok(json!({
            "conversation": conv,
            "session": live.as_ref().map(|l| app.summary(l)),
            "commands": live.as_ref().map(|l| l.st.lock().unwrap().commands.clone()),
            "events": events, "truncated": truncated,
            "partial": app.bus.partial(&own),
            "cursor": app.bus.cursor(seq),
        }))
    })
    .await
}

async fn create(State(api): S, Body(b): Body) -> R {
    run(move || {
        let app = &api.app;
        sudo_allowed(app, &b)?;
        once(b["client_id"].as_str(), || {
            let mut opts = app.opts_from(&b);
            opts.parent = None;
            app.account(&opts.account)?;
            let l = app.create_session(opts)?;
            l.st.lock().unwrap().remote = true;
            let cursor = app.bus.cursor(app.bus.last());
            match b["text"].as_str().filter(|t| !t.trim().is_empty()) {
                Some(t) => app.send_with_images(&l, t, &images(&b))?,
                None => app.spawn(&l)?,
            }
            let status = l.st.lock().unwrap().status.clone();
            Ok(json!({"id": l.id, "status": status, "cursor": cursor}))
        })
    })
    .await
}

fn images(b: &Value) -> Vec<Value> {
    b["images"].as_array().cloned().unwrap_or_default()
}

async fn send(State(api): S, Path(id): Path<String>, Body(b): Body) -> R {
    run(move || {
        let app = &api.app;
        let own = known(app, &id)?;
        sudo_allowed(app, &b["settings"])?;
        if b["settings"]["sudo"] != false {
            sudo_conv(app, &own)?;
        }
        once(b["client_id"].as_str(), || {
            let l = app.open_session(&own)?;
            wait_loaded(&l);
            if b["settings"].as_object().is_some_and(|o| !o.is_empty()) {
                apply(app, &l, &b["settings"])?;
            }
            let cursor = app.bus.cursor(app.bus.last());
            let queued = matches!(l.st.lock().unwrap().status.as_str(), "working" | "permission");
            l.st.lock().unwrap().remote = true;
            app.send_with_images(&l, b["text"].as_str().unwrap_or(""), &images(&b))?;
            Ok(json!({"id": l.id, "queued": queued, "cursor": cursor}))
        })
    })
    .await
}

/// Aplica solo lo que cambia de verdad (así un cliente puede mandar siempre todos sus ajustes).
fn apply(app: &Arc<App>, l: &Arc<Live>, patch: &Value) -> Result<Value> {
    let cur = serde_json::to_value(&l.st.lock().unwrap().opts)?;
    let mut p = patch.as_object().cloned().unwrap_or_default();
    p.retain(|k, v| cur.get(k) != Some(v));
    if p.is_empty() {
        return Ok(json!({"restarted": false}));
    }
    app.update_settings(l, &Value::Object(p))
}

async fn settings(State(api): S, Path(id): Path<String>, Body(b): Body) -> R {
    run(move || {
        let app = &api.app;
        let own = known(app, &id)?;
        sudo_allowed(app, &b)?;
        let l = app.open_session(&own)?;
        let r = apply(app, &l, &b)?;
        Ok(json!({"restarted": r["restarted"], "session": app.summary(&l)}))
    })
    .await
}

async fn permission(State(api): S, Path((id, req)): Path<(String, String)>, Body(b): Body) -> R {
    run(move || {
        let app = &api.app;
        let own = known(app, &id)?;
        if b["allow"] == true {
            sudo_conv(app, &own)?;
        }
        let l = app.live(&own).ok_or_else(|| anyhow!("la sesión ya no está abierta"))?;
        let msg = b["message"].as_str().filter(|m| !m.trim().is_empty()).map(String::from);
        app.answer_permission_with(&l, &req, b["allow"] == true, b["always"] == true, msg, &b["answers"])?;
        Ok(json!({"ok": true}))
    })
    .await
}

/// Desglose de la ventana de contexto por categorías (lo mismo que /context). Solo Claude.
async fn context(State(api): S, Path(id): Path<String>, Query(q): Query<HashMap<String, String>>) -> R {
    let app = api.app.clone();
    let (l, was_open) = tokio::task::spawn_blocking(move || -> std::result::Result<(Arc<Live>, bool), Fail> {
        let own = known(&app, &id)?;
        if app.conv_is_acp(&own) {
            return Err(Fail(StatusCode::CONFLICT, "solo disponible en conversaciones de Claude".into()));
        }
        let was_open = app.live(&own).is_some();
        let l = app.open_session(&own)?;
        if l.st.lock().unwrap().stdin.is_none() {
            l.st.lock().unwrap().remote = true; // si nadie la usa, se detiene sola
            app.spawn(&l)?;
        }
        Ok((l, was_open))
    })
    .await
    .map_err(|e| Fail(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))??;
    let detail = if q.get("detail").is_some_and(|d| d == "full") { "full" } else { "summary" };
    let r = api.app.control_wait(&l, json!({"subtype": "get_context_usage", "detail": detail}), 60).await;
    if !was_open {
        // se abrió solo para medir: no debe aparecer como abierta en la ventana
        let (app, id) = (api.app.clone(), l.id.clone());
        let _ = tokio::task::spawn_blocking(move || app.close_session(&id)).await;
    }
    Ok(Json(r?))
}

async fn children(State(api): S, Path(id): Path<String>) -> R {
    run(move || {
        let app = &api.app;
        let own = known(app, &id)?;
        let kids: Vec<Value> = app
            .children_of(&own)
            .into_iter()
            .map(|c| row(app, &c.id, c.title, None, None, c.opts.created, c.children))
            .collect();
        Ok(json!({"children": kids}))
    })
    .await
}

// ---------------------------------------------------------------- ramas y marcadores

async fn branches(State(api): S, Path(id): Path<String>) -> R {
    run(move || {
        let app = &api.app;
        let own = known(app, &id)?;
        if app.conv_is_acp(&own) {
            return Err(Fail(StatusCode::CONFLICT, crate::branch::ACP_MSG.into()));
        }
        let mut v = app.branch_tree(&own);
        v["marks"] = json!(app.marks_view(&own));
        Ok(v)
    })
    .await
}

async fn branch_create(State(api): S, Path(id): Path<String>, Body(b): Body) -> R {
    run(move || {
        let app = &api.app;
        let own = known(app, &id)?;
        sudo_conv(app, &own)?;
        if app.conv_is_acp(&own) {
            return Err(Fail(StatusCode::CONFLICT, crate::branch::ACP_MSG.into()));
        }
        let uuid = b["uuid"].as_str().unwrap_or("");
        if uuid.is_empty() {
            return Err(Fail(StatusCode::BAD_REQUEST, "falta uuid (el del mensaje desde el que ramificar)".into()));
        }
        let mode = b["mode"].as_str().unwrap_or("continue");
        let files = b["files"].as_str().unwrap_or("keep");
        let mut v = app.fork(&own, uuid, mode, files, b["name"].as_str())?;
        let nid = v["id"].as_str().unwrap_or("").to_string();
        v["conversation"] = row(app, &nid, title_of(app, &nid), None, None, now(), 0);
        Ok(v)
    })
    .await
}

async fn marks(State(api): S, Path(id): Path<String>) -> R {
    run(move || {
        let own = known(&api.app, &id)?;
        Ok(json!({"marks": api.app.marks_view(&own)}))
    })
    .await
}

async fn mark_add(State(api): S, Path(id): Path<String>, Body(b): Body) -> R {
    run(move || {
        let own = known(&api.app, &id)?;
        if api.app.conv_is_acp(&own) {
            return Err(Fail(StatusCode::CONFLICT, crate::branch::ACP_MSG.into()));
        }
        Ok(json!({"mark": api.app.add_mark(&own, b["uuid"].as_str(), b["name"].as_str().unwrap_or(""))?}))
    })
    .await
}

async fn mark_rename(State(api): S, Path((id, mark)): Path<(String, String)>, Body(b): Body) -> R {
    run(move || {
        let own = known(&api.app, &id)?;
        api.app.rename_mark(&own, &mark, b["name"].as_str().unwrap_or(""))?;
        Ok(json!({"ok": true}))
    })
    .await
}

async fn mark_delete(State(api): S, Path((id, mark)): Path<(String, String)>) -> R {
    run(move || {
        let own = known(&api.app, &id)?;
        api.app.delete_mark(&own, &mark)?;
        Ok(json!({"ok": true}))
    })
    .await
}

async fn action(State(api): S, Path((id, what)): Path<(String, String)>, Body(b): Body) -> R {
    if what == "retitle" {
        let own = known(&api.app, &id)?;
        return Ok(Json(json!({"title": crate::ui::retitle(&api.app, &own).await?})));
    }
    run(move || {
        let app = &api.app;
        let own = known(app, &id)?;
        let live = || app.live(&own).ok_or_else(|| anyhow!("la sesión no está abierta"));
        Ok(match what.as_str() {
            "open" => {
                let l = app.open_session(&own)?;
                json!({"session": app.summary(&l)})
            }
            "interrupt" => json!({"ok": app.interrupt(&*live()?)}),
            "stop" => {
                let l = live()?;
                l.interrupted.store(true, Ordering::Relaxed);
                app.stop(&l);
                json!({"ok": true})
            }
            "close" => {
                app.close_session(&own);
                json!({"ok": true})
            }
            "rename" => {
                app.rename(&own, b["name"].as_str().unwrap_or("").trim())?;
                app.emit(json!({"t": "history"}));
                json!({"ok": true, "title": title_of(app, &own)})
            }
            _ => return Err(Fail(StatusCode::NOT_FOUND, "acción desconocida".into())),
        })
    })
    .await
}

async fn remove(State(api): S, Path(id): Path<String>, Query(q): Query<HashMap<String, String>>) -> R {
    run(move || {
        let own = known(&api.app, &id)?;
        api.app.delete_conversation_full(&own, q.get("children").is_none_or(|x| x != "0"), q.get("branches").is_some_and(|x| x == "1"))?;
        Ok(json!({"ok": true}))
    })
    .await
}

async fn sudo(State(api): S, Path(what): Path<String>, Body(b): Body) -> R {
    let app = &api.app;
    match what.as_str() {
        "lock" => app.sudo_lock(),
        "unlock" => {
            if !app.cfg.read().unwrap().remote.sudo {
                return Err(forbidden("sudo desde otras apps está desactivado en Orquesta (Ajustes)"));
            }
                    app.sudo_unlock(b["password"].as_str().unwrap_or("")).await?;
        }
        _ => return Err(Fail(StatusCode::NOT_FOUND, "acción desconocida".into())),
    }
    Ok(Json(json!({"unlocked": app.sudo_pw.lock().unwrap().is_some()})))
}

// ---------------------------------------------------------------- dictado

async fn voice() -> R {
    run(|| Ok(crate::voice::info())).await
}

/// `transcribe` recibe el audio tal cual en el cuerpo (no JSON).
async fn voice_action(State(api): S, Path(what): Path<String>, Query(q): Query<HashMap<String, String>>, req: Request) -> R {
    let audio = match what.as_str() {
        "transcribe" => axum::body::Bytes::from_request(req, &()).await.map_err(|e| Fail(e.status(), "la grabación es demasiado grande o llegó cortada".into()))?,
        "start" | "download" => Default::default(),
        _ => return Err(Fail(StatusCode::NOT_FOUND, "acción desconocida".into())),
    };
    run(move || {
        let v = crate::voice::info();
        if v["program"] != true {
            return Err(Fail(StatusCode::CONFLICT, "el dictado necesita whisper-cpp, que no está instalado en el computador".into()));
        }
        if what == "download" {
            crate::voice::download(&api.app);
            return Ok(json!({"ok": true}));
        }
        if v["ready"] != true {
            return Err(Fail(StatusCode::CONFLICT, "falta descargar el modelo de voz".into()));
        }
        Ok(match what.as_str() {
            "start" => {
                crate::voice::start()?;
                json!({"ok": true})
            }
            _ => {
                let (text, secs) = crate::voice::transcribe(&audio, q.get("lang").map_or("auto", String::as_str))?;
                json!({"text": text, "seconds": (secs * 10.0).round() / 10.0})
            }
        })
    })
    .await
}

/// Resto de funciones de la interfaz que tienen sentido a distancia. Fuera quedan las que abren ventanas en
/// el PC, gestionan cuentas o permiten definir comandos (servidores MCP).
const RPC: &[&str] = &[
    "accounts", "refresh_usage", "usage_history", "search", "files", "read_file", "ls", "mkdir", "favorite", "git_status", "git_diff",
    "git_commit", "git_push", "git_pr", "pr_status", "pr_set", "pr_fix", "pr_merge", "review", "setup_log", "worktree_merge", "worktree_remove", "ckpt_list", "ckpt_restore", "branch_preview", "prompts_save", "schedule_save",
    "schedule_delete", "schedule_run", "inbox_state", "inbox_start", "inbox_send", "inbox_discard", "diag", "diag_last",
];

async fn rpc(State(api): S, Path(method): Path<String>, Body(b): Body) -> R {
    if !RPC.contains(&method.as_str()) {
        return Err(forbidden("método no disponible desde la API"));
    }
    if let Some(sid) = b["sid"].as_str() {
        known(&api.app, sid)?;
    }
    Ok(Json(json!({"ok": crate::ui::dispatch(&api.app, &method, b).await?})))
}

// ---------------------------------------------------------------- no repetir envíos

/// Con `client_id`, repetir la misma petición (red móvil) devuelve la primera respuesta en vez de enviar otra vez.
fn once(key: Option<&str>, f: impl FnOnce() -> Result<Value>) -> std::result::Result<Value, Fail> {
    static DONE: OnceLock<Mutex<VecDeque<(String, Option<Value>)>>> = OnceLock::new();
    let Some(key) = key.filter(|k| !k.is_empty() && k.len() <= 100) else { return Ok(f()?) };
    let store = DONE.get_or_init(Default::default);
    {
        let mut d = store.lock().unwrap();
        if let Some((_, v)) = d.iter().find(|(k, _)| k == key) {
            return match v {
                Some(v) => {
                    let mut v = v.clone();
                    v["duplicate"] = json!(true);
                    Ok(v)
                }
                None => Err(Fail(StatusCode::CONFLICT, "ese envío ya está en curso".into())),
            };
        }
        d.push_back((key.to_string(), None));
        if d.len() > 500 {
            d.pop_front();
        }
    }
    let r = f();
    let mut d = store.lock().unwrap();
    match &r {
        Ok(v) => {
            if let Some(x) = d.iter_mut().find(|(k, _)| k == key) {
                x.1 = Some(v.clone());
            }
        }
        Err(_) => d.retain(|(k, _)| k != key), // falló: se puede reintentar
    }
    drop(d);
    Ok(r?)
}

// ---------------------------------------------------------------- eventos (SSE)

const GLOBAL: &[&str] = &["session", "notice", "closed", "history", "accounts", "usage", "sudo", "sudo_needed", "schedules", "branches", "outbox", "diag", "pr", "voice"];

async fn events_all(State(api): S, Query(q): Query<HashMap<String, String>>, headers: HeaderMap) -> Response {
    stream(api.app, None, &q, &headers)
}

async fn events_one(State(api): S, Path(id): Path<String>, Query(q): Query<HashMap<String, String>>, headers: HeaderMap) -> Response {
    let app = api.app.clone();
    match tokio::task::spawn_blocking(move || known(&app, &id)).await {
        Ok(Ok(own)) => stream(api.app, Some(own), &q, &headers),
        Ok(Err(f)) => f.into_response(),
        Err(e) => fail(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

fn stream(app: Arc<App>, sid: Option<String>, q: &HashMap<String, String>, headers: &HeaderMap) -> Response {
    let from = headers.get("last-event-id").and_then(|h| h.to_str().ok()).map(String::from).or_else(|| q.get("after").cloned());
    let (pos, resync) = match from.as_deref().filter(|c| !c.is_empty()) {
        Some(c) => match app.bus.resume(c) {
            Some(n) => (n, false),
            None => (app.bus.last(), true),
        },
        None => (app.bus.last(), false),
    };
    let mk = |seq: u64, data: &str, app: &App| Event::default().id(app.bus.cursor(seq)).data(data);
    let mut first = vec![mk(pos, &json!({"t": "hello", "cursor": app.bus.cursor(pos), "api": API_VERSION}).to_string(), &app)];
    if resync {
        first.push(mk(pos, &json!({"t": "resync"}).to_string(), &app));
    }
    let rx = app.bus.seq.subscribe();
    let init = (app, sid, pos, rx, VecDeque::from(first));
    let st = futures_util::stream::unfold(init, move |(app, sid, mut pos, mut rx, mut out)| async move {
        loop {
            if let Some(e) = out.pop_front() {
                return Some((Ok::<Event, std::convert::Infallible>(e), (app, sid, pos, rx, out)));
            }
            rx.borrow_and_update();
            let lost = {
                let b = app.bus.inner.lock().unwrap();
                let lost = b.items.front().is_some_and(|i| i.seq > pos + 1);
                let skip = b.items.partition_point(|i| i.seq <= pos);
                for i in b.items.iter().skip(skip).take(500) {
                    pos = i.seq;
                    let pass = match &sid {
                        Some(s) => *s == i.sid,
                        None => GLOBAL.contains(&i.t.as_str()),
                    };
                    if pass {
                        out.push_back(Event::default().id(format!("{}:{}", app.bus.epoch, i.seq)).data(&*i.json));
                    }
                }
                lost
            };
            if lost {
                out.push_front(Event::default().data(json!({"t": "resync"}).to_string()));
            }
            if out.is_empty() && pos >= app.bus.last() && rx.changed().await.is_err() {
                return None;
            }
        }
    });
    Sse::new(st).keep_alive(KeepAlive::new().interval(std::time::Duration::from_secs(15)).text("ping")).into_response()
}
