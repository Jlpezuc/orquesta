//! Servidor HTTP interno (solo 127.0.0.1): la interfaz, el helper de sudo y el MCP de las sesiones jefe.
use crate::app::App;
use crate::history;
use axum::extract::{Path, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{Value, json};
use std::sync::Arc;

type S = State<Arc<App>>;

pub fn router(app: Arc<App>) -> Router {
    Router::new()
        .route("/api/askpass", get(askpass))
        .route("/api/mcp/{tool}", post(mcp_tool))
        .route("/api/ping", get(|| async { "ok" }))
        .route("/api/quit", post(|State(app): S| async move {
            app.quit.notify_one();
            "ok"
        }))
        .route("/", get(crate::ui::index))
        .route("/icon.png", get(crate::ui::icon))
        .route("/ui/ws", get(crate::ui::ws))
        .route("/ui/rpc/{method}", post(crate::ui::rpc))
        .route("/ui/term/{id}", get(crate::ui::term_ws))
        .route("/vendor/{file}", get(crate::ui::vendor))
        .route("/{file}", get(crate::ui::file))
        .layer(axum::extract::DefaultBodyLimit::max(crate::api::MAX_BODY))
        .layer(middleware::from_fn_with_state(app.clone(), guard))
        .with_state(app)
}

/// Solo localhost (evita DNS rebinding) y, para el MCP, el secreto de esta ejecución.
async fn guard(State(app): S, req: Request, next: Next) -> Response {
    let port = app.cfg.read().unwrap().port;
    let host = req.headers().get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or("");
    if host != format!("127.0.0.1:{port}") && host != format!("localhost:{port}") {
        return (StatusCode::FORBIDDEN, "host no permitido").into_response();
    }
    let path = req.uri().path();
    if path == "/api/ping" || path == "/api/quit" {
        // Otra ejecución de `orquesta` (abrir ventana / salir) se identifica con el token de core.json.
        let ok = req.headers().get("x-orquesta-ui").and_then(|h| h.to_str().ok()) == Some(app.ui_token.as_str());
        if !ok {
            return (StatusCode::UNAUTHORIZED, "sin token").into_response();
        }
    } else if path.starts_with("/api/mcp/") {
        let ok = key(req.headers()) == app.secret || by_token(&app, key(req.headers())).is_some();
        if !ok {
            return (StatusCode::UNAUTHORIZED, "falta el secreto").into_response();
        }
    } else if path != "/" && path != "/api/askpass" && !crate::ui::authorized(&app, req.headers()) {
        // La interfaz (y su API) exige la cookie de esta ejecución; «/» la entrega con ?k=<token>.
        return (StatusCode::FORBIDDEN, "sin autorización").into_response();
    }
    next.run(req).await
}

fn key(h: &HeaderMap) -> &str {
    h.get("x-orquesta").and_then(|h| h.to_str().ok()).unwrap_or("")
}

/// La sesión a la que se entregó ese secreto.
fn by_token(app: &App, token: &str) -> Option<Arc<crate::app::Live>> {
    app.sessions.lock().unwrap().values().find(|l| l.mcp_token == token).cloned()
}

async fn askpass(State(app): S, headers: HeaderMap) -> Response {
    let token = headers.get("x-askpass").and_then(|h| h.to_str().ok()).unwrap_or("");
    match app.askpass(token).await {
        Some(pw) => pw.into_response(),
        None => StatusCode::FORBIDDEN.into_response(),
    }
}

// ------------------------------------------------------------------ MCP (jefe)

fn pct(v: &Value) -> String {
    match v["utilization"].as_f64() {
        Some(u) => format!("{:.0}%", u * 100.0),
        None => "?".into(),
    }
}

/// Una sesión que no es jefe quiere crear un subagente: se comprueba el encargo y se le pregunta al usuario.
async fn approve_task(app: &Arc<App>, caller: &Arc<crate::app::Live>, a: &mut Value) -> anyhow::Result<()> {
    let s = |k: &str| a[k].as_str().unwrap_or("").to_string();
    let (model, cwd, prompt) = (s("model"), s("cwd"), s("prompt"));
    let acc = app.account(&s("account"))?;
    if !crate::config::expand(&cwd).is_dir() || cwd.is_empty() {
        anyhow::bail!("la carpeta no existe: {cwd}");
    }
    if prompt.trim().is_empty() {
        anyhow::bail!("falta la instrucción (prompt)");
    }
    let known = app.oc_models.lock().unwrap().clone();
    if acc.is_opencode() && !model.is_empty() && !known.is_empty() && !known.contains(&model) {
        anyhow::bail!("no existe el modelo {model}. Disponibles: {}", known.join(", "));
    }
    // ni más permisos que quien lo pide ni sudo: eso solo lo decide un jefe
    a["permission_mode"] = Value::Null;
    a["sudo"] = Value::Null;
    let local = crate::ops::is_local(&model, &crate::ops::local_providers());
    let what = match model.rsplit('/').next().filter(|m| !m.is_empty()) {
        Some(m) if local => format!("{m}, en este equipo"),
        Some(m) => format!("{m}, con la cuenta «{}»", acc.label),
        None => format!("la cuenta «{}»", acc.label),
    };
    let input = crate::history::slim(json!({"account": acc.label, "model": model, "local": local, "cwd": cwd, "worktree": a["worktree"] == true, "name": a["name"], "prompt": prompt}));
    match app.ask_user(caller, "mcp__orquesta__start_session", &format!("crear un subagente en {what}"), input).await {
        Some((true, _)) => Ok(()),
        Some((false, why)) => anyhow::bail!(
            "El usuario no permitió crear este subagente. {}No lo lances por otra vía: pregúntale cómo seguir.",
            if why.trim().is_empty() { String::new() } else { format!("Motivo: {}. ", why.trim().trim_end_matches('.')) }
        ),
        None => anyhow::bail!("se interrumpió antes de que el usuario respondiera"),
    }
}

async fn mcp_tool(State(app): S, Path(tool): Path<String>, headers: HeaderMap, Json(b): Json<Value>) -> Json<Value> {
    match mcp_inner(&app, by_token(&app, key(&headers)), &tool, &b["args"]).await {
        Ok(text) => Json(json!({"text": text})),
        Err(e) => Json(json!({"text": e.to_string(), "error": true})),
    }
}

/// `caller` es None solo en el diagnóstico.
async fn mcp_inner(app: &Arc<App>, caller: Option<Arc<crate::app::Live>>, tool: &str, a: &Value) -> anyhow::Result<String> {
    let caller_id = caller.as_ref().map(|l| l.id.as_str()).unwrap_or("");
    // las de Mensajes solo tienen sus herramientas (y nadie más las tiene)
    if caller.as_ref().is_some_and(|l| l.st.lock().unwrap().opts.inbox) {
        let (app, sid, tool, a) = (app.clone(), caller_id.to_string(), tool.to_string(), a.clone());
        return tokio::task::spawn_blocking(move || crate::inbox::tool(&app, &sid, &tool, &a)).await?;
    }
    // quien no es jefe solo maneja las sesiones que creó, y crea cada una con el permiso del usuario
    let guest = caller.as_ref().is_none_or(|l| !l.st.lock().unwrap().opts.boss);
    let mine = |id: &str| -> anyhow::Result<()> {
        if guest && !app.descends_from(&app.own_id(id), caller_id) {
            anyhow::bail!("solo puedes usar las sesiones que creaste tú (ver list_sessions)");
        }
        Ok(())
    };
    let sid = || -> anyhow::Result<Arc<crate::app::Live>> {
        let id = a["session_id"].as_str().unwrap_or("");
        mine(id)?;
        app.live(id).ok_or_else(|| anyhow::anyhow!("no hay una sesión abierta con id {id}"))
    };
    match tool {
        "list_accounts" => {
            let mut out = String::new();
            let on_pc = crate::ops::local_providers();
            let models: Vec<String> = app.oc_models.lock().unwrap().iter()
                .map(|m| if crate::ops::is_local(m, &on_pc) { format!("{m} (local)") } else { m.clone() }).collect();
            for acc in app.accounts_json().as_array().unwrap() {
                if acc["auth"] == "codex" {
                    out.push_str(&format!(
                        "- {} «{}» (Codex de OpenAI con cuenta ChatGPT {}). Modelo por defecto de Codex.\n",
                        acc["id"].as_str().unwrap_or(""), acc["label"].as_str().unwrap_or(""), acc["email"].as_str().unwrap_or("")
                    ));
                    continue;
                }
                if acc["auth"] == "opencode" {
                    out.push_str(&format!(
                        "- {} «{}» (OpenCode: otros proveedores). Pasa el modelo como proveedor/modelo. Disponibles: {}\n",
                        acc["id"].as_str().unwrap_or(""), acc["label"].as_str().unwrap_or(""), models.join(", ")
                    ));
                    continue;
                }
                out.push_str(&format!(
                    "- {} «{}» {} plan={} · uso 5h {} · semanal {} · procesos activos {} (trabajando {})\n",
                    acc["id"].as_str().unwrap_or(""),
                    acc["label"].as_str().unwrap_or(""),
                    acc["email"].as_str().unwrap_or(""),
                    acc["plan"].as_str().unwrap_or("?"),
                    pct(&acc["usage"]["fiveHour"]),
                    pct(&acc["usage"]["sevenDay"]),
                    acc["running"],
                    acc["busy"],
                ));
            }
            Ok(out)
        }
        "start_session" => {
            let caller = caller.as_ref().ok_or_else(|| anyhow::anyhow!("sesión desconocida"))?;
            let mut a = a.clone();
            if guest {
                approve_task(app, caller, &mut a).await?;
            }
            let copts = caller.st.lock().unwrap().opts.clone();
            let mut body = a.clone();
            if body["model"].is_null() {
                body["model"] = json!(copts.model);
            }
            if body["effort"].is_null() {
                body["effort"] = json!(copts.effort);
            }
            if body["permission_mode"].is_null() {
                body["permission_mode"] = json!(copts.permission_mode);
            }
            body["sudo"] = json!(copts.sudo && a["sudo"].as_bool().unwrap_or(false));
            body["boss"] = json!(false);
            body["inbox"] = json!(false);
            body["parent"] = json!(caller_id);
            let opts = app.opts_from(&body);
            let l = app.create_session(opts)?;
            app.send_message(&l, a["prompt"].as_str().unwrap_or(""))?;
            Ok(format!(
                "Sesión creada: session_id={} en la cuenta {}. Está trabajando; usa wait_session para recibir su respuesta.",
                l.id,
                a["account"].as_str().unwrap_or("")
            ))
        }
        "send_message" => {
            let l = sid()?;
            app.send_message(&l, a["message"].as_str().unwrap_or(""))?;
            Ok("Mensaje enviado.".into())
        }
        "wait_session" => {
            let l = sid()?;
            let secs = a["timeout_s"].as_u64().unwrap_or(600).clamp(5, 1800);
            let status = app.wait_idle(&l, secs).await;
            let st = l.st.lock().unwrap();
            let mut out = format!("estado: {status}\n");
            if !st.pending.is_empty() {
                out.push_str("Esperando que el usuario apruebe en Orquesta:\n");
                for p in &st.pending {
                    out.push_str(&format!("- {} {}\n", p["tool"].as_str().unwrap_or(""), p["input"]));
                }
            }
            if let Some(e) = &st.last_error {
                out.push_str(&format!("error: {e}\n"));
            }
            out.push_str(&format!("costo acumulado: ${:.4}\n\nÚltima respuesta:\n{}", st.cost, st.last_text));
            Ok(out)
        }
        "read_session" => {
            let id = a["session_id"].as_str().unwrap_or("").to_string();
            mine(&id)?;
            let n = a["last_n"].as_u64().unwrap_or(6) as usize;
            let msgs = match history::find(&app.roots(), &id) {
                Some(path) => tokio::task::spawn_blocking(move || history::last_texts(&path, n)).await?,
                None => {
                    let l = app.live(&id).ok_or_else(|| anyhow::anyhow!("no encontré esa sesión"))?;
                    app.acp_recent_texts(&l, n)
                }
            };
            Ok(msgs
                .into_iter()
                .map(|(r, t)| format!("[{r}]\n{t}"))
                .collect::<Vec<_>>()
                .join("\n\n"))
        }
        "list_sessions" => {
            let sessions = app.sessions_json();
            let mut lines: Vec<(bool, String)> = vec![];
            for s in sessions.as_array().unwrap() {
                let o = &s["opts"];
                let mine = o["parent"].as_str() == Some(caller_id);
                if s["id"].as_str() == Some(caller_id) || (guest && !mine) {
                    continue;
                }
                lines.push((
                    mine,
                    format!(
                        "- {} {}cuenta={} estado={} carpeta={} nombre={}",
                        s["id"].as_str().unwrap_or(""),
                        if mine { "(tuya) " } else { "" },
                        o["account"].as_str().unwrap_or(""),
                        s["status"].as_str().unwrap_or(""),
                        o["cwd"].as_str().unwrap_or(""),
                        o["name"].as_str().unwrap_or("-"),
                    ),
                ));
            }
            let open: std::collections::HashSet<&str> = sessions.as_array().unwrap().iter().filter_map(|s| s["id"].as_str()).collect();
            for c in app.children_of(caller_id) {
                if !open.contains(c.id.as_str()) {
                    lines.push((true, format!("- {} (tuya) cuenta={} estado=cerrada carpeta={} nombre={}", c.id, c.opts.account, c.opts.cwd, c.title)));
                }
            }
            lines.sort_by_key(|(m, _)| !*m);
            if lines.is_empty() {
                return Ok("No hay otras sesiones abiertas.".into());
            }
            Ok(lines.into_iter().map(|(_, l)| l).collect::<Vec<_>>().join("\n"))
        }
        "interrupt_session" => {
            let l = sid()?;
            app.interrupt(&l);
            Ok("Interrumpida.".into())
        }
        "stop_session" => {
            let l = sid()?;
            app.stop(&l);
            Ok("Detenida (la conversación se conserva).".into())
        }
        "branch_session" => {
            let id = app.own_id(a["session_id"].as_str().unwrap_or(""));
            if !app.descends_from(&id, caller_id) {
                anyhow::bail!("solo puedes ramificar sesiones que creaste tú (ver list_sessions)");
            }
            let (app2, boss, a2) = (app.clone(), caller_id.to_string(), a.clone());
            let (nid, note) = tokio::task::spawn_blocking(move || -> anyhow::Result<(String, String)> {
                let app = app2;
                let uuid = app.prompt_uuid(&id, a2["turn"].as_i64().unwrap_or(-1))?;
                let mode = if a2["mode"] == "edit" { "edit" } else { "continue" };
                let files = if a2["worktree"] == true { "worktree" } else { "keep" };
                let r = app.fork(&id, &uuid, mode, files, a2["name"].as_str())?;
                let nid = r["id"].as_str().unwrap_or("").to_string();
                // creada por el jefe: es también una tarea suya (la ve en su panel y la puede dirigir)
                if let Some(o) = app.meta.lock().unwrap().get_mut(&nid) {
                    o.parent = Some(boss);
                }
                app.save_meta();
                let l = app.open_session(&nid)?;
                if let Some(p) = a2["prompt"].as_str().filter(|p| !p.trim().is_empty()) {
                    app.send_message(&l, p)?;
                }
                Ok((nid, r["note"].as_str().unwrap_or("").to_string()))
            })
            .await??;
            Ok(format!(
                "Rama creada: session_id={nid}. Tiene el historial exactamente igual hasta ese punto; la original no cambia. {note}{}",
                if a["prompt"].as_str().is_some_and(|p| !p.trim().is_empty()) { " Ya le envié la instrucción: usa wait_session." } else { " Mándale la siguiente instrucción con send_message." }
            ))
        }
        "delete_sessions" => {
            let ids: Vec<String> = match &a["session_ids"] {
                Value::Array(v) => v.iter().filter_map(|x| x.as_str().map(String::from)).collect(),
                Value::String(s) => vec![s.clone()],
                _ => vec![],
            };
            if ids.is_empty() {
                anyhow::bail!("indica session_ids");
            }
            let (app, boss) = (app.clone(), caller_id.to_string());
            let (out, failed) = tokio::task::spawn_blocking(move || {
                let (mut out, mut failed) = (vec![], false);
                for id in ids {
                    let key = app.own_id(&id);
                    let busy = app.live(&key).is_some_and(|l| matches!(l.st.lock().unwrap().status.as_str(), "working" | "permission"));
                    let r = if !app.descends_from(&key, &boss) {
                        Err("no es una sesión creada por ti (o ya no existe)".to_string())
                    } else if busy {
                        Err("está trabajando: usa stop_session antes".to_string())
                    } else {
                        app.delete_conversation(&key, true).map_err(|e| e.to_string())
                    };
                    match r {
                        Ok(()) => out.push(format!("- {id}: eliminada")),
                        Err(e) => {
                            failed = true;
                            out.push(format!("- {id}: NO eliminada, {e}"));
                        }
                    }
                }
                (out.join("\n"), failed)
            })
            .await?;
            if failed {
                anyhow::bail!("{out}");
            }
            Ok(out)
        }
        _ => anyhow::bail!("herramienta desconocida: {tool}"),
    }
}
