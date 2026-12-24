//! API de la interfaz (Electron): archivos estáticos, RPC JSON y WebSocket de eventos.
//! Todo exige la cookie de esta ejecución (la obtiene la ventana con el token de la URL inicial).
use crate::app::{App, now};
use crate::config::{self, Defaults};
use crate::git;
use crate::ops::{self, AuthMethod, NewAccount};
use anyhow::{Result, anyhow, bail};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;

type S = State<Arc<App>>;

pub const COOKIE: &str = "orq";

/// ¿La petición trae la cookie de esta ejecución?
pub fn authorized(app: &App, headers: &HeaderMap) -> bool {
    let want = format!("{COOKIE}={}", app.ui_token);
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|h| h.to_str().ok())
        .flat_map(|h| h.split(';'))
        .any(|c| c.trim() == want)
}

// ------------------------------------------------------------------ estáticos

const FILES: &[(&str, &str, &str)] = &[
    ("index.html", "text/html; charset=utf-8", include_str!("../web/index.html")),
    ("app.css", "text/css; charset=utf-8", include_str!("../web/app.css")),
    ("app.js", "text/javascript; charset=utf-8", include_str!("../web/app.js")),
    ("md.js", "text/javascript; charset=utf-8", include_str!("../web/md.js")),
    ("rec.js", "text/javascript; charset=utf-8", include_str!("../web/rec.js")),
    ("vendor/xterm.mjs", "text/javascript; charset=utf-8", include_str!("../web/vendor/xterm.mjs")),
    ("vendor/xterm-fit.mjs", "text/javascript; charset=utf-8", include_str!("../web/vendor/xterm-fit.mjs")),
    ("vendor/xterm.css", "text/css; charset=utf-8", include_str!("../web/vendor/xterm.css")),
    ("vendor/highlight.mjs", "text/javascript; charset=utf-8", include_str!("../web/vendor/highlight.mjs")),
];

fn asset(name: &str) -> Response {
    let Some((_, mime, embedded)) = FILES.iter().find(|(n, _, _)| *n == name) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    // En desarrollo (ORQUESTA_WEB=<carpeta>) se leen del disco para recargar sin compilar.
    let body = std::env::var("ORQUESTA_WEB")
        .ok()
        .and_then(|d| std::fs::read_to_string(std::path::Path::new(&d).join(name)).ok())
        .unwrap_or_else(|| embedded.to_string());
    ([(header::CONTENT_TYPE, *mime), (header::CACHE_CONTROL, "no-store")], body).into_response()
}

pub async fn index(State(app): S, Query(q): Query<HashMap<String, String>>, headers: HeaderMap) -> Response {
    if let Some(k) = q.get("k") {
        if *k == app.ui_token {
            let cookie = format!("{COOKIE}={}; HttpOnly; SameSite=Strict; Path=/", app.ui_token);
            return (StatusCode::SEE_OTHER, [(header::SET_COOKIE, cookie), (header::LOCATION, "/".to_string())]).into_response();
        }
        return StatusCode::FORBIDDEN.into_response();
    }
    if !authorized(&app, &headers) {
        return (StatusCode::FORBIDDEN, "Abre Orquesta desde su lanzador.").into_response();
    }
    asset("index.html")
}

pub async fn file(Path(name): Path<String>) -> Response {
    asset(&name)
}

pub async fn vendor(Path(name): Path<String>) -> Response {
    asset(&format!("vendor/{name}"))
}

/// E/S de una terminal: al conectar se manda lo último que mostró; luego salida en binario.
/// Del cliente: texto JSON {"t":"in","d":"…"} o {"t":"resize","c":80,"r":24}.
pub async fn term_ws(State(app): S, Path(id): Path<String>, headers: HeaderMap, up: WebSocketUpgrade) -> Response {
    let port = app.cfg.read().unwrap().port;
    let origin = headers.get(header::ORIGIN).and_then(|h| h.to_str().ok()).unwrap_or("");
    if origin != format!("http://127.0.0.1:{port}") && origin != format!("http://localhost:{port}") {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(t) = crate::term::get(&id) else { return StatusCode::NOT_FOUND.into_response() };
    up.on_upgrade(move |mut sock| async move {
        let mut rx = t.tx.subscribe();
        let back = t.scrollback();
        if !back.is_empty() && sock.send(Message::Binary(back.into())).await.is_err() {
            return;
        }
        loop {
            tokio::select! {
                m = rx.recv() => match m {
                    Ok(d) => if sock.send(Message::Binary(d.into())).await.is_err() { break },
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break,
                },
                m = sock.recv() => match m {
                    Some(Ok(Message::Text(s))) => {
                        let Ok(v) = serde_json::from_str::<Value>(&s) else { continue };
                        match v["t"].as_str() {
                            Some("in") => { let _ = t.write(v["d"].as_str().unwrap_or("").as_bytes()); }
                            Some("resize") => {
                                let _ = t.resize(v["c"].as_u64().unwrap_or(80) as u16, v["r"].as_u64().unwrap_or(24) as u16);
                            }
                            _ => {}
                        }
                    }
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    _ => {}
                },
            }
        }
    })
}

pub async fn icon() -> Response {
    let mut buf = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut buf, 128, 128);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        if let Ok(mut w) = enc.write_header() {
            let _ = w.write_image_data(&crate::icon::rgba(128));
        }
    }
    ([(header::CONTENT_TYPE, "image/png")], buf).into_response()
}

// ------------------------------------------------------------------ eventos

pub async fn ws(State(app): S, headers: HeaderMap, up: WebSocketUpgrade) -> Response {
    let port = app.cfg.read().unwrap().port;
    let origin = headers.get(header::ORIGIN).and_then(|h| h.to_str().ok()).unwrap_or("");
    if origin != format!("http://127.0.0.1:{port}") && origin != format!("http://localhost:{port}") {
        return StatusCode::FORBIDDEN.into_response();
    }
    up.on_upgrade(move |sock| pump(app, sock))
}

async fn pump(app: Arc<App>, mut sock: WebSocket) {
    use std::sync::atomic::Ordering;
    app.windows.fetch_add(1, Ordering::Relaxed);
    pump_inner(&app, &mut sock).await;
    app.windows.fetch_sub(1, Ordering::Relaxed);
}

async fn pump_inner(app: &Arc<App>, sock: &mut WebSocket) {
    let mut rx = app.tx.subscribe();
    loop {
        tokio::select! {
            m = rx.recv() => match m {
                Ok(s) => if sock.send(Message::Text(s.into())).await.is_err() { break },
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    if sock.send(Message::Text(json!({"t": "resync"}).to_string().into())).await.is_err() { break }
                }
                Err(_) => break,
            },
            m = sock.recv() => match m {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                _ => {}
            },
        }
    }
}

// ------------------------------------------------------------------ RPC

/// «Generar título» pedido por el usuario: reemplaza el nombre que tuviera.
pub async fn retitle(app: &Arc<App>, id: &str) -> Result<Value> {
    let prompt = app.live(id).filter(|l| app.is_acp(l)).and_then(|l| {
        let st = l.st.lock().unwrap();
        st.events.iter().filter(|e| e["type"] == "user").find_map(|e| crate::history::user_text(&e["message"]))
    });
    let t = crate::extra::retitle(app.clone(), id.to_string(), prompt, None).await?;
    app.rename(id, "")?;
    crate::extra::set_user_title(id, &t);
    if let Some(l) = app.live(id) {
        app.emit_session(&l);
    }
    app.emit(json!({"t": "history"}));
    Ok(json!(t))
}

pub async fn rpc(State(app): S, Path(method): Path<String>, Json(b): Json<Value>) -> Json<Value> {
    Json(match dispatch(&app, &method, b).await {
        Ok(v) => json!({"ok": v}),
        Err(e) => json!({"error": e.to_string()}),
    })
}

pub async fn dispatch(app: &Arc<App>, method: &str, b: Value) -> Result<Value> {
    match method {
        "refresh_usage" => refresh_usage(app, &b).await,
        "verify" => {
            let id = s(&b, "id");
            app.verify_account(&id).await.map(|_| json!(true))
        }
        "review" => crate::review::run(app, &s(&b, "sid"), b["scope"] == "branch").await,
        "diag" => crate::diag::check(app, b["deep"] == true).await,
        "retitle" => retitle(app, &app.own_id(&s(&b, "id"))).await,
        "sudo_unlock" => app.sudo_unlock(&s(&b, "pw")).await.map(|_| json!(true)),
        "clone" => ops::git_clone(&s(&b, "url"), &s(&b, "parent")).await.map(|p| json!(p)),
        _ => {
            let (app, method) = (app.clone(), method.to_string());
            tokio::task::spawn_blocking(move || call(&app, &method, &b)).await.unwrap_or_else(|e| Err(anyhow!("{e}")))
        }
    }
}

fn s(b: &Value, k: &str) -> String {
    b[k].as_str().unwrap_or("").to_string()
}

async fn refresh_usage(app: &Arc<App>, b: &Value) -> Result<Value> {
    let ids: Vec<String> = match b["account"].as_str() {
        Some(a) => vec![a.to_string()],
        None => app.cfg.read().unwrap().accounts.iter().filter(|a| !a.is_acp()).map(|a| a.id.clone()).collect(),
    };
    let futs = ids.into_iter().map(|id| {
        let app = app.clone();
        async move { (id.clone(), app.refresh_usage(&id).await) }
    });
    let errors: Vec<String> = futures_util::future::join_all(futs)
        .await
        .into_iter()
        .filter_map(|(id, r)| r.err().map(|e| format!("{id}: {e}")))
        .collect();
    Ok(json!(errors))
}

pub fn accounts(app: &App) -> Value {
    let mut list = app.accounts_json();
    let cfg = app.cfg.read().unwrap();
    for a in list.as_array_mut().into_iter().flatten() {
        if a["auth"] == "codex" {
            let logged = cfg.account(a["id"].as_str().unwrap_or("")).map(|x| x.codex_home().join("auth.json").exists());
            a["logged"] = json!(logged.unwrap_or(false));
        }
    }
    list
}

fn state(app: &App) -> Value {
    let cfg = app.cfg.read().unwrap().clone();
    json!({
        "accounts": accounts(app),
        "sessions": app.sessions_json(),
        "sudo": app.sudo_pw.lock().unwrap().is_some(),
        "defaults": cfg.defaults,
        "favorites": cfg.favorites,
        "defaultAccount": cfg.default_account,
        "ocModels": *app.oc_models.lock().unwrap(),
        "ocLocal": ops::local_providers().into_iter().map(|(id, _)| id).collect::<Vec<_>>(),
        "hasCodex": cfg.codex().is_some(),
        "hasAdapter": cfg.codex_acp().is_some(),
        "mcpServers": cfg.mcp_servers,
        "prompts": cfg.prompts,
        "schedules": cfg.schedules,
        "remote": cfg.remote,
        "remoteSeen": crate::api::last_seen(),
        "service": app.service,
        "outbox": crate::inbox::pending(),
        "diag": crate::diag::last(),
        "home": config::home(),
        "now": now(),
    })
}

fn session_payload(app: &Arc<App>, id: &str) -> Result<Value> {
    let l = app.open_session(id)?;
    let summary = app.summary(&l);
    let commands = l.st.lock().unwrap().commands.clone();
    Ok(json!({"s": summary, "events": app.transcript(&l.id), "commands": commands}))
}

fn call(app: &Arc<App>, method: &str, b: &Value) -> Result<Value> {
    let live = || app.live(&s(b, "sid")).ok_or_else(|| anyhow!("la sesión ya no está abierta"));
    Ok(match method {
        "state" => state(app),
        "accounts" => accounts(app),
        "history" => {
            if b["full"] == true {
                app.refresh_acp();
            }
            let rows = app.history(&s(b, "q"), b["limit"].as_u64().unwrap_or(500) as usize);
            json!(rows
                .into_iter()
                .map(|r| json!({
                    "id": r.item.id, "title": r.item.title, "cwd": r.item.cwd, "mtime": r.item.mtime,
                    "account": r.account, "name": r.name, "children": r.children, "fork": r.fork, "forks": r.forks,
                }))
                .collect::<Vec<_>>())
        }
        "open" => {
            let mut id = s(b, "id");
            // conversación de opencode/codex ya abierta con otro id (creada aquí)
            if let Some(found) = app
                .sessions
                .lock()
                .unwrap()
                .values()
                .find(|l| l.st.lock().unwrap().opts.engine_id.as_deref() == Some(id.as_str()))
            {
                id = found.id.clone();
            }
            session_payload(app, &id)?
        }
        "children" => json!(app
            .children_of(&s(b, "id"))
            .into_iter()
            .map(|c| json!({"id": c.id, "title": c.title, "status": c.status, "opts": c.opts, "children": c.children}))
            .collect::<Vec<_>>()),
        "create" => {
            let opts = app.opts_from(b);
            let l = app.create_session(opts)?;
            app.spawn(&l)?;
            json!(l.id)
        }
        "clear" => {
            let l = live()?;
            let mut o = serde_json::to_value(&l.st.lock().unwrap().opts)?;
            o["name"] = Value::Null;
            o["parent"] = Value::Null;
            let n = app.create_session(app.opts_from(&o))?;
            app.spawn(&n)?;
            json!(n.id)
        }
        "send" => {
            let images = b["images"].as_array().cloned().unwrap_or_default();
            let l = live()?;
            l.st.lock().unwrap().remote = false;
            app.send_with_images(&l, &s(b, "text"), &images)?;
            json!(true)
        }
        "quit" => {
            app.quit.notify_one();
            json!(true)
        }
        "git_status" => {
            let mut v = git::status(&s(b, "cwd"));
            v["now"] = json!(now());
            v
        }
        "git_diff" => json!(git::diff(&s(b, "cwd"), b["path"].as_str(), b["scope"] == "branch")?),
        "git_commit" => json!(git::commit(&s(b, "cwd"), &s(b, "message"))?),
        "git_push" => json!(git::push(&s(b, "cwd"))?),
        "git_pr" => json!(crate::pr::create(app, b["sid"].as_str(), &s(b, "cwd"), &s(b, "title"), &s(b, "body"))?),
        "pr_status" => crate::pr::status(app, &s(b, "sid"), b["refresh"] == true)?,
        "pr_set" => crate::pr::set(app, &s(b, "sid"), b)?,
        "pr_fix" => {
            crate::pr::fix(app, &s(b, "sid"))?;
            json!(true)
        }
        "pr_merge" => {
            crate::pr::merge(app, &s(b, "sid"), &s(b, "method"), &s(b, "head"))?;
            json!(true)
        }
        "voice_status" => crate::voice::status(),
        "voice_download" => {
            crate::voice::download(app);
            json!(true)
        }
        "voice_start" => {
            crate::voice::start()?;
            json!(true)
        }
        "voice" => {
            let audio = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, b["wav"].as_str().unwrap_or(""))?;
            json!(crate::voice::transcribe(&audio, &s(b, "lang"))?.0)
        }
        "setup_get" => crate::setup::get(app, &s(b, "cwd"))?,
        "setup_save" => {
            crate::setup::save(app, &s(b, "cwd"), b["copy"].as_str().map(String::from), &s(b, "setup"))?;
            json!(true)
        }
        "setup_log" => json!(crate::setup::log(&live()?.st.lock().unwrap().opts.worktree.clone().unwrap_or_default())),
        "setup_run" => {
            let l = live()?;
            let o = l.st.lock().unwrap().opts.clone();
            let (Some(repo), Some(dir)) = (o.repo, o.worktree) else { bail!("esta sesión no usa un worktree") };
            crate::setup::again(app, &repo, &dir)?;
            app.emit_session(&l);
            json!(true)
        }
        "worktree_merge" => {
            let o = live()?.st.lock().unwrap().opts.clone();
            let (Some(repo), Some(branch)) = (o.repo, o.branch) else { bail!("esta sesión no usa un worktree") };
            json!(git::merge_into(&repo, &branch)?)
        }
        "worktree_remove" => {
            let l = live()?;
            let o = l.st.lock().unwrap().opts.clone();
            let (Some(repo), Some(branch), Some(dir)) = (o.repo, o.branch, o.worktree) else { bail!("esta sesión no usa un worktree") };
            if app.worktree_shared(&l.id, &dir) {
                bail!("otra conversación (una rama de esta) trabaja en este mismo worktree: elimínala antes o fusiona desde ahí");
            }
            app.close_session(&l.id);
            git::remove_worktree(&repo, &dir, &branch)?;
            json!(true)
        }
        "branch_preview" => app.fork_preview(&s(b, "id"), &s(b, "uuid"), &s(b, "mode"))?,
        "branch_create" => app.fork(&s(b, "id"), &s(b, "uuid"), &s(b, "mode"), &s(b, "files"), b["name"].as_str())?,
        "branch_tree" => app.branch_tree(&s(b, "id")),
        "marks" => json!(app.marks_view(&s(b, "id"))),
        "mark_add" => json!(app.add_mark(&s(b, "id"), b["uuid"].as_str(), &s(b, "name"))?),
        "mark_rename" => {
            app.rename_mark(&s(b, "id"), &s(b, "mark"), &s(b, "name"))?;
            json!(true)
        }
        "mark_delete" => {
            app.delete_mark(&s(b, "id"), &s(b, "mark"))?;
            json!(true)
        }
        "files" => json!(git::files(&s(b, "cwd"))),
        "ckpt_list" => json!(crate::extra::checkpoints(&s(b, "sid"))),
        "ckpt_restore" => {
            let l = live()?;
            let (busy, cwd) = {
                let st = l.st.lock().unwrap();
                (st.status == "working" || st.status == "permission", st.opts.cwd.clone())
            };
            if busy {
                bail!("interrumpe la sesión antes de restaurar");
            }
            let undo = crate::extra::restore(&l.id, &cwd, &s(b, "commit"))?;
            app.emit(json!({"t": "checkpoints", "sid": l.id}));
            json!(undo)
        }
        "search" => json!(crate::extra::search(app, &s(b, "q"))),
        "usage_history" => json!(crate::extra::usage_history(&s(b, "account"), b["days"].as_u64().unwrap_or(7))),
        "read_file" => crate::extra::read_file(&s(b, "cwd"), &s(b, "path"))?,
        "mcp_save" => {
            let list: Vec<crate::config::McpServer> = serde_json::from_value(b["servers"].clone())?;
            let mut names = std::collections::HashSet::new();
            for m in &list {
                if m.name.trim().is_empty() || !names.insert(m.name.clone()) {
                    bail!("cada servidor MCP necesita un nombre único");
                }
                if m.command.trim().is_empty() && m.url.trim().is_empty() {
                    bail!("«{}»: indica un comando o una URL", m.name);
                }
            }
            let mut cfg = app.cfg.write().unwrap();
            cfg.mcp_servers = list;
            cfg.save()?;
            json!(true)
        }
        "mcp_import" => json!(crate::extra::import_claude_mcp(app)?),
        "prompts_save" => {
            let list: Vec<crate::config::SavedPrompt> = serde_json::from_value(b["prompts"].clone())?;
            let mut cfg = app.cfg.write().unwrap();
            cfg.prompts = list;
            cfg.save()?;
            json!(true)
        }
        "schedule_save" => {
            let mut sc: crate::config::Schedule = serde_json::from_value(b["schedule"].clone())?;
            if sc.name.trim().is_empty() || sc.prompt.trim().is_empty() {
                bail!("la tarea necesita nombre e instrucción");
            }
            app.account(&sc.account)?;
            let mut cfg = app.cfg.write().unwrap();
            match cfg.schedules.iter_mut().find(|x| x.id == sc.id && !sc.id.is_empty()) {
                Some(x) => {
                    sc.last_run = x.last_run;
                    *x = sc;
                }
                None => {
                    sc.id = uuid::Uuid::new_v4().simple().to_string();
                    sc.last_run = if sc.when == "interval" { now() } else { 0 };
                    cfg.schedules.push(sc);
                }
            }
            cfg.save()?;
            json!(cfg.schedules)
        }
        "schedule_delete" => {
            let mut cfg = app.cfg.write().unwrap();
            cfg.schedules.retain(|x| x.id != s(b, "id"));
            cfg.save()?;
            json!(cfg.schedules)
        }
        "diag_last" => crate::diag::last(),
        "inbox_state" => crate::inbox::state(app),
        "inbox_save" => {
            let mut n: crate::inbox::Settings = serde_json::from_value(b["settings"].clone())?;
            let mut cfg = app.cfg.write().unwrap();
            // conectar un canal pasa por «inbox_connect», que instala lo necesario
            n.mail &= cfg.inbox.mail;
            n.whatsapp &= cfg.inbox.whatsapp;
            cfg.inbox = n;
            cfg.save()?;
            json!(cfg.inbox)
        }
        "inbox_connect" => {
            crate::inbox::connect(app, &s(b, "channel"))?;
            json!(true)
        }
        "inbox_open" => {
            crate::inbox::ensure(&s(b, "channel"))?;
            json!(true)
        }
        "inbox_start" => json!(crate::inbox::start(app, &s(b, "prompt"))?),
        "inbox_send" => {
            let list: Vec<(String, Option<String>)> =
                b["items"].as_array().into_iter().flatten().map(|i| (s(i, "id"), i["text"].as_str().map(String::from))).collect();
            crate::inbox::approve(app, &list)?;
            json!(true)
        }
        "inbox_discard" => {
            crate::inbox::discard(app, &s(b, "id"))?;
            json!(true)
        }
        "schedule_run" => json!(crate::extra::run_schedule(app, &s(b, "id"))?),
        "term_list" => json!(crate::term::list(&s(b, "owner"))),
        "term_new" => {
            let cols = b["cols"].as_u64().unwrap_or(100) as u16;
            let rows = b["rows"].as_u64().unwrap_or(24) as u16;
            let t = crate::term::create(app.clone(), &s(b, "owner"), &s(b, "cwd"), cols, rows)?;
            t.json()
        }
        "account_login" => account_login(app, b)?,
        "account_token" => {
            let tok: String = s(b, "token").split_whitespace().collect();
            app.replace_token(&s(b, "id"), &tok)?;
            json!(true)
        }
        "term_kill" => {
            crate::term::kill(&s(b, "id"));
            json!(true)
        }
        "screenshot" => crate::extra::screenshot()?,
        "open_file" => {
            crate::extra::open_file(&s(b, "cwd"), &s(b, "path"), &s(b, "how"))?;
            json!(true)
        }
        "open_in" => {
            open_in(&s(b, "what"), &s(b, "cwd"))?;
            json!(true)
        }
        "interrupt" => json!(app.interrupt(&*live()?)),
        "stop" => {
            app.stop(&*live()?);
            json!(true)
        }
        "close" => {
            app.close_session(&s(b, "sid"));
            json!(true)
        }
        "permission" => {
            let msg = b["message"].as_str().filter(|m| !m.trim().is_empty()).map(String::from);
            app.answer_permission(&live()?, &s(b, "req"), b["allow"] == true, b["always"] == true, msg)?;
            json!(true)
        }
        "rename" => {
            app.rename(&s(b, "id"), s(b, "name").trim())?;
            app.emit(json!({"t": "history"}));
            json!(true)
        }
        "settings" => app.update_settings(&live()?, &b["patch"])?,
        "delete_conv" => {
            app.delete_conversation_full(&s(b, "id"), b["withChildren"] != false, b["withBranches"] == true)?;
            json!(true)
        }
        "account_add" => {
            let method = match s(b, "method").as_str() {
                "folder" => AuthMethod::Folder,
                "login" => AuthMethod::Login,
                _ => AuthMethod::Token,
            };
            let kind = s(b, "kind");
            let id = app.add_account(NewAccount {
                kind: if kind == "claude" { String::new() } else { kind.clone() },
                label: s(b, "label"),
                color: s(b, "color"),
                email: s(b, "email"),
                method,
                token: s(b, "token"),
                config_dir: s(b, "configDir"),
            })?;
            json!(id)
        }
        "account_edit" => json!(app.edit_account(&s(b, "id"), &s(b, "label"), &s(b, "color"), &s(b, "email"), &s(b, "token"))?),
        "account_delete" => {
            app.delete_account(&s(b, "id"))?;
            json!(true)
        }
        "account_default" => {
            app.set_default_account(&s(b, "id"))?;
            json!(true)
        }
        "remote_save" => {
            let mut cfg = app.cfg.write().unwrap();
            cfg.remote = serde_json::from_value(b["remote"].clone())?;
            cfg.save()?;
            json!(cfg.remote)
        }
        "defaults" => {
            let d: Defaults = serde_json::from_value(b.clone())?;
            app.save_defaults(d)?;
            json!(true)
        }
        "favorite" => {
            app.toggle_favorite(&s(b, "path"))?;
            json!(app.cfg.read().unwrap().favorites)
        }
        "ls" => {
            let l = ops::list_dir(&s(b, "path"), b["hidden"] == true)?;
            let in_repo = git::root(&l.path).is_some();
            json!({
                "path": l.path, "parent": l.parent, "git": l.git, "inRepo": in_repo,
                "dirs": l.dirs.into_iter().map(|(n, p, g)| json!({"name": n, "path": p, "git": g})).collect::<Vec<_>>(),
            })
        }
        "mkdir" => json!(ops::mkdir(&s(b, "parent"), &s(b, "name"))?),
        "sudo_lock" => {
            app.sudo_lock();
            json!(true)
        }
        "ollama" => json!(ops::sync_local()?),
        "terminal" => {
            terminal(app, b)?;
            json!(true)
        }
        _ => bail!("método desconocido: {method}"),
    })
}

/// Vuelve a iniciar sesión en una cuenta de Claude dentro de una terminal integrada (la interfaz la muestra
/// en un diálogo). Con login de ~/.claude o carpeta propia: `claude auth login`. Con token: `claude setup-token`
/// y, al terminar, se guarda el token que aparezca. Después se verifica la cuenta.
fn account_login(app: &Arc<App>, b: &Value) -> Result<Value> {
    let id = s(b, "id");
    let acc = app.account(&id)?;
    if acc.is_acp() {
        bail!("esta cuenta no es de Claude");
    }
    let owner = format!("login:{id}");
    for t in crate::term::list(&owner) {
        crate::term::kill(t["id"].as_str().unwrap_or(""));
    }
    let token = acc.token_file.is_some();
    let mut cmd = portable_pty::CommandBuilder::new(app.cfg.read().unwrap().bin());
    cmd.cwd(config::home());
    for k in config::Account::CLEAR_ENV {
        cmd.env_remove(k);
    }
    for (k, v) in crate::extra::desktop_env() {
        cmd.env(k, v); // para que `claude` abra el navegador aunque el núcleo corra como servicio
    }
    if token {
        cmd.arg("setup-token");
    } else {
        for (k, v) in acc.env_vars()? {
            cmd.env(k, v);
        }
        cmd.args(["auth", "login"]);
        if let Some(e) = acc.email.as_deref().filter(|e| e.contains('@')) {
            cmd.args(["--email", e]);
        }
    }
    let rt = tokio::runtime::Handle::current();
    let (app2, id2) = (app.clone(), id.clone());
    let on_exit: crate::term::OnExit = Box::new(move |out| {
        let tok = if token { find_token(&crate::term::plain(&out)) } else { None };
        rt.spawn(async move {
            let saved = match &tok {
                Some(t) => app2.replace_token(&id2, t).map(|_| true),
                None => Ok(false),
            };
            let r = match saved {
                Err(e) => Err(e),
                Ok(_) if token && tok.is_none() => Err(anyhow!("no encontré el token en la salida; pégalo a mano")),
                Ok(_) => app2.verify_account(&id2).await.map(|_| ()),
            };
            let _ = app2.refresh_usage(&id2).await;
            app2.emit(json!({"t": "login", "account": id2, "ok": r.is_ok(), "error": r.err().map(|e| e.to_string())}));
        });
    });
    let cols = b["cols"].as_u64().unwrap_or(100) as u16;
    let rows = b["rows"].as_u64().unwrap_or(24) as u16;
    let t = crate::term::spawn(app.clone(), &owner, cmd, if token { "setup-token" } else { "login" }, cols, rows, Some(on_exit))?;
    Ok(t.json())
}

/// El token de `claude setup-token` en el texto de la terminal (puede venir partido en varias líneas).
fn find_token(text: &str) -> Option<String> {
    const PRE: &str = "sk-ant-oat01-";
    let i = text.rfind(PRE)?;
    let ok = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    let mut tok = String::new();
    let mut it = text[i..].chars().peekable();
    loop {
        while let Some(&c) = it.peek().filter(|c| ok(**c)) {
            tok.push(c);
            it.next();
        }
        // si quedó corto, la terminal lo partió: seguir tras el salto de línea y los bordes
        if tok.len() >= 100 || it.peek().is_none_or(|c| !c.is_whitespace()) {
            break;
        }
        while it.peek().is_some_and(|c| c.is_whitespace() || *c == '│') {
            it.next();
        }
        if !it.peek().is_some_and(|c| ok(*c)) {
            break;
        }
    }
    (tok.len() >= 80).then_some(tok)
}

/// Abre una terminal para un paso interactivo (iniciar sesión, instalar). Solo acciones conocidas.
fn terminal(app: &App, b: &Value) -> Result<()> {
    let cfg = app.cfg.read().unwrap().clone();
    let q = |p: &std::path::Path| format!("'{}'", p.display().to_string().replace('\'', "'\\''"));
    let cmd = match s(b, "what").as_str() {
        "setup_token" => format!("{} setup-token", q(&cfg.bin())),
        "install_codex" => "npm install -g --prefix ~/.local @openai/codex @zed-industries/codex-acp".into(),
        "codex_login" => {
            let acc = app.account(&s(b, "id"))?;
            let home = acc.codex_home();
            std::fs::create_dir_all(&home)?;
            let codex = cfg.codex().unwrap_or_else(|| "codex".into());
            format!("CODEX_HOME={} {} login", q(&home), q(&codex))
        }
        "provider" => {
            let p = s(b, "provider");
            if !["openai", "deepseek", "openrouter", "groq", "google", "mistral", "xai", "anthropic"].contains(&p.as_str()) {
                bail!("proveedor desconocido");
            }
            format!("{} auth login {p}", q(&cfg.opencode()))
        }
        _ => bail!("acción desconocida"),
    };
    open_terminal(&cmd)
}

/// Abre la carpeta de una sesión en una terminal, el editor o el gestor de archivos.
fn open_in(what: &str, cwd: &str) -> Result<()> {
    let dir = config::expand(cwd);
    if !dir.is_dir() {
        bail!("la carpeta no existe");
    }
    let spawn = |bin: &str, args: &[&str]| -> Result<()> {
        std::process::Command::new(bin)
            .envs(crate::extra::desktop_env())
            .args(args)
            .current_dir(&dir)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()?;
        Ok(())
    };
    let d = dir.to_string_lossy().to_string();
    match what {
        "terminal" => {
            for (bin, args) in [
                ("konsole", vec!["--workdir", d.as_str()]),
                ("kitty", vec!["--directory", d.as_str()]),
                ("alacritty", vec!["--working-directory", d.as_str()]),
                ("gnome-terminal", vec!["--working-directory", d.as_str()]),
                ("xterm", vec![]),
            ] {
                if config::which(bin).is_some() {
                    return spawn(bin, &args);
                }
            }
            bail!("no encontré una terminal")
        }
        "editor" => {
            for bin in ["code", "codium", "cursor", "zed", "kate", "gnome-text-editor"] {
                if config::which(bin).is_some() {
                    return spawn(bin, &[d.as_str()]);
                }
            }
            bail!("no encontré un editor (code, zed, kate…)")
        }
        "files" => spawn("xdg-open", &[d.as_str()]),
        _ => bail!("destino desconocido"),
    }
}

fn open_terminal(cmd: &str) -> Result<()> {
    let line = format!("{cmd}; echo; read -p 'Listo. Pulsa Enter para cerrar…' _");
    for (bin, args) in [
        ("konsole", vec!["-e", "bash", "-c"]),
        ("alacritty", vec!["-e", "bash", "-c"]),
        ("kitty", vec!["bash", "-c"]),
        ("gnome-terminal", vec!["--", "bash", "-c"]),
        ("xterm", vec!["-e", "bash", "-c"]),
    ] {
        if config::which(bin).is_some() {
            std::process::Command::new(bin).envs(crate::extra::desktop_env()).args(args).arg(&line).spawn()?;
            return Ok(());
        }
    }
    bail!("no encontré una terminal (konsole, alacritty, kitty…)")
}

#[cfg(test)]
mod tests {
    #[test]
    fn token_partido() {
        let tok = format!("sk-ant-oat01-{}AA", "a1B2_-".repeat(16));
        let raw = format!("\x1b[2mYour token:\x1b[0m\r\n\x1b[2G{}\r\r\n\x1b[2G{}\r\r\n\r\nStore this token securely", &tok[..70], &tok[70..]);
        assert_eq!(super::find_token(&crate::term::plain(raw.as_bytes())), Some(tok.clone()));
        let one = format!("token:\r\n{tok}\r\n\r\nUse it with CLAUDE_CODE_OAUTH_TOKEN");
        assert_eq!(super::find_token(&one), Some(tok));
        assert_eq!(super::find_token("nada"), None);
    }
}
