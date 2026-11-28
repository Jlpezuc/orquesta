//! Motor OpenCode vía Agent Client Protocol (`opencode acp`, JSON-RPC por stdio).
//! Traduce sus `session/update` al mismo formato de eventos que el stream de Claude,
//! para que la interfaz y el jefe los traten igual.
use crate::app::{App, Live, SessionOpts};
use crate::config::Account;
use crate::platform::NoWindow;
use crate::history::HistItem;
use anyhow::Result;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Instant;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
use tokio::sync::{mpsc, oneshot};

enum Req {
    Init,
    New,
    Load,
    Prompt,
    SetOption,
}

struct ToolSt {
    title: String,
    input: Value,
    emitted: bool,
    done: bool,
}

#[derive(Default)]
pub struct AcpState {
    next_id: u64,
    pending: HashMap<u64, Req>,
    remote: Option<String>,
    ready: bool,
    queue: Vec<(String, Vec<Value>)>,
    replaying: bool,
    acc: Option<(String, String, String)>,
    tools: HashMap<String, ToolSt>,
    turn_start: Option<Instant>,
    cost: f64,
    first_prompt: bool,
}

impl AcpState {
    /// Aún está recibiendo el historial de una conversación reabierta.
    pub fn loading(&self) -> bool {
        self.replaying
    }
}

const EVENTS_CAP: usize = 4000;

fn text_of(content: &Value) -> String {
    match content {
        Value::Array(a) => a
            .iter()
            .map(|c| {
                let inner = if c["type"] == "content" { &c["content"] } else { c };
                match inner["type"].as_str() {
                    Some("text") => inner["text"].as_str().unwrap_or("").to_string(),
                    Some("diff") => format!(
                        "{}\n--- antes\n{}\n+++ después\n{}",
                        inner["path"].as_str().unwrap_or(""),
                        inner["oldText"].as_str().unwrap_or(""),
                        inner["newText"].as_str().unwrap_or("")
                    ),
                    _ => String::new(),
                }
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Value::String(s) => s.clone(),
        _ => String::new(),
    }
}

impl App {
    fn acp_write(&self, l: &Live, v: Value) {
        self.write(l, v);
    }

    fn acp_request(&self, l: &Live, method: &str, params: Value, req: Req) {
        let id = {
            let mut st = l.st.lock().unwrap();
            let Some(a) = st.acp.as_mut() else { return };
            a.next_id += 1;
            a.pending.insert(a.next_id, req);
            a.next_id
        };
        self.acp_write(l, json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
    }

    fn acp_remote(&self, l: &Live) -> Option<String> {
        l.st.lock().unwrap().acp.as_ref().and_then(|a| a.remote.clone())
    }

    /// Registra el evento (para volver a mostrarlo) y lo envía a la interfaz.
    fn acp_emit(&self, l: &Live, ev: Value) {
        {
            let mut st = l.st.lock().unwrap();
            st.events.push(ev.clone());
            if st.events.len() > EVENTS_CAP {
                st.events.drain(0..1000);
            }
        }
        self.emit(json!({"t": "ev", "sid": l.id, "ev": ev}));
    }

    fn mcp_servers(&self, l: &Live, opts: &SessionOpts) -> Value {
        let kv = |m: &std::collections::BTreeMap<String, String>| -> Vec<Value> {
            m.iter().map(|(k, v)| json!({"name": k, "value": v})).collect()
        };
        let mut out: Vec<Value> = self
            .session_mcp(opts)
            .into_iter()
            .map(|m| {
                if m.url.is_empty() {
                    json!({"name": m.name, "command": crate::config::expand(&m.command), "args": m.args, "env": kv(&m.env)})
                } else {
                    json!({"type": "http", "name": m.name, "url": m.url, "headers": kv(&m.headers)})
                }
            })
            .collect();
        if opts.boss {
            let port = self.cfg.read().unwrap().port;
            out.push(json!({
                "name": "orquesta",
                "command": self.exe,
                "args": ["mcp"],
                "env": [
                    {"name": "ORQUESTA_URL", "value": format!("http://127.0.0.1:{port}")},
                    {"name": "ORQUESTA_SECRET", "value": self.secret},
                    {"name": "ORQUESTA_SESSION", "value": l.id},
                ]
            }));
        }
        Value::Array(out)
    }

    pub fn spawn_acp(self: &Arc<Self>, l: &Arc<Live>, acc: &Account, opts: SessionOpts) -> Result<()> {
        let mut cmd = if acc.is_codex() {
            let bin = self.cfg.read().unwrap().codex_acp().ok_or_else(|| {
                anyhow::anyhow!(if cfg!(windows) {
                    "falta el adaptador codex-acp (npm install -g @zed-industries/codex-acp)"
                } else {
                    "falta el adaptador codex-acp (npm install -g --prefix ~/.local @zed-industries/codex-acp)"
                })
            })?;
            let mut c = tokio::process::Command::new(bin);
            c.env("CODEX_HOME", acc.codex_home());
            c
        } else {
            let mut c = tokio::process::Command::new(self.cfg.read().unwrap().opencode());
            c.arg("acp");
            c
        };
        cmd.current_dir(&opts.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .no_window();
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
            let loading = opts.engine_id.is_some();
            if loading {
                st.events.clear();
            }
            st.acp = Some(AcpState {
                remote: opts.engine_id.clone(),
                replaying: loading,
                first_prompt: !loading,
                ..Default::default()
            });
        }
        tokio::spawn(async move {
            while let Some(line) = rx.recv().await {
                if stdin.write_all(line.as_bytes()).await.is_err() || stdin.write_all(b"\n").await.is_err() {
                    break;
                }
                let _ = stdin.flush().await;
            }
        });
        let app = self.clone();
        let lc = l.clone();
        tokio::spawn(async move {
            let mut lines = tokio::io::BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if let Ok(v) = serde_json::from_str::<Value>(&line) {
                    app.acp_line(&lc, v);
                }
            }
        });
        let lc = l.clone();
        tokio::spawn(async move {
            let mut lines = tokio::io::BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let mut st = lc.st.lock().unwrap();
                st.stderr.push(line);
                if st.stderr.len() > 30 {
                    st.stderr.remove(0);
                }
            }
        });
        self.watch_exit(l, child, krx, run_id);
        self.acp_request(
            l,
            "initialize",
            json!({"protocolVersion": 1, "clientCapabilities": {"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false},
                   "clientInfo": {"name": "orquesta", "version": env!("CARGO_PKG_VERSION")}}),
            Req::Init,
        );
        self.emit_session(l);
        self.emit(json!({"t": "accounts"}));
        Ok(())
    }

    fn acp_line(self: &Arc<Self>, l: &Arc<Live>, v: Value) {
        let method = v["method"].as_str().map(String::from);
        match (method, v.get("id").cloned()) {
            (Some(m), Some(id)) => self.acp_agent_request(l, &m, id, &v["params"]),
            (Some(m), None) => {
                if m == "session/update" {
                    self.acp_update(l, &v["params"]["update"]);
                }
            }
            (None, Some(id)) => {
                let req = {
                    let mut st = l.st.lock().unwrap();
                    st.acp.as_mut().and_then(|a| a.pending.remove(&id.as_u64().unwrap_or(0)))
                };
                if let Some(req) = req {
                    self.acp_response(l, req, &v);
                }
            }
            _ => {}
        }
    }

    fn acp_agent_request(&self, l: &Arc<Live>, method: &str, id: Value, params: &Value) {
        if method == "session/request_permission" {
            let tc = &params["toolCall"];
            let options = params["options"].clone();
            let always = options.as_array().map(|o| o.iter().any(|x| x["kind"] == "allow_always")).unwrap_or(false);
            let p = json!({
                "requestId": id.to_string(),
                "rpcId": id,
                "tool": tc["title"].as_str().or(tc["kind"].as_str()).unwrap_or("herramienta"),
                "input": crate::history::slim(tc["rawInput"].clone()),
                "options": options,
                "suggestions": if always { json!([1]) } else { json!([]) },
            });
            {
                let mut st = l.st.lock().unwrap();
                st.pending.push(p);
                st.status = "permission".into();
            }
            self.emit_session(l);
        } else {
            self.acp_write(l, json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "no soportado por Orquesta"}}));
        }
    }

    fn acp_response(self: &Arc<Self>, l: &Arc<Live>, req: Req, v: &Value) {
        let err = v["error"]["message"].as_str().map(String::from);
        let r = &v["result"];
        match req {
            Req::Init => {
                if let Some(e) = err {
                    return self.acp_fail(l, &format!("opencode no inició: {e}"));
                }
                let opts = l.st.lock().unwrap().opts.clone();
                let mcp = self.mcp_servers(l, &opts);
                match self.acp_remote(l) {
                    Some(sid) => self.acp_request(l, "session/load", json!({"sessionId": sid, "cwd": opts.cwd, "mcpServers": mcp}), Req::Load),
                    None => self.acp_request(l, "session/new", json!({"cwd": opts.cwd, "mcpServers": mcp}), Req::New),
                }
            }
            Req::New | Req::Load => {
                if let Some(e) = err {
                    return self.acp_fail(l, &format!("no se pudo abrir la sesión de opencode: {e}"));
                }
                self.acp_flush(l);
                let (want_model, want_mode) = {
                    let mut st = l.st.lock().unwrap();
                    if let Some(sid) = r["sessionId"].as_str() {
                        st.opts.engine_id = Some(sid.to_string());
                        if let Some(a) = st.acp.as_mut() {
                            a.remote = Some(sid.to_string());
                        }
                    }
                    if let Some(c) = r["configOptions"].as_array() {
                        st.config_options = c.clone();
                    }
                    let cur = |id: &str| {
                        st.config_options.iter().find(|o| o["id"] == id).and_then(|o| o["currentValue"].as_str()).map(String::from)
                    };
                    let (cm, cmode) = (cur("model"), cur("mode"));
                    let want_model = (!st.opts.model.is_empty() && cm.as_deref() != Some(st.opts.model.as_str())).then(|| st.opts.model.clone());
                    let want_mode = (matches!(st.opts.permission_mode.as_str(), "build" | "plan")
                        && cmode.as_deref() != Some(st.opts.permission_mode.as_str()))
                    .then(|| st.opts.permission_mode.clone());
                    if want_model.is_none() {
                        if let Some(m) = cm {
                            st.opts.model = m;
                        }
                    }
                    if want_mode.is_none() {
                        if let Some(m) = cmode {
                            st.opts.permission_mode = m;
                        }
                    }
                    st.model_actual = Some(st.opts.model.clone());
                    if let Some(a) = st.acp.as_mut() {
                        a.ready = true;
                        a.replaying = false;
                    }
                    (want_model, want_mode)
                };
                self.persist_opts(l);
                if let Some(m) = want_model {
                    self.acp_set_option(l, "model", &m);
                }
                if let Some(m) = want_mode {
                    self.acp_set_option(l, "mode", &m);
                }
                let queue = l.st.lock().unwrap().acp.as_mut().map(|a| std::mem::take(&mut a.queue)).unwrap_or_default();
                for (q, imgs) in queue {
                    self.acp_send_prompt(l, &q, &imgs);
                }
                self.emit_session(l);
            }
            Req::Prompt => {
                self.acp_flush(l);
                let (dur, cost) = {
                    let mut st = l.st.lock().unwrap();
                    st.status = "idle".into();
                    st.turns += 1;
                    st.sudo_waiting = false;
                    let a = st.acp.as_mut();
                    let dur = a.as_ref().and_then(|a| a.turn_start).map(|t| t.elapsed().as_millis() as u64).unwrap_or(0);
                    let cost = a.map(|a| a.cost).unwrap_or(0.0);
                    st.cost = cost;
                    if let Some(e) = &err {
                        st.last_error = Some(e.clone());
                    }
                    (dur, cost)
                };
                let ev = match &err {
                    Some(e) => json!({"type": "result", "is_error": true, "result": e}),
                    None => json!({"type": "result", "is_error": false, "duration_ms": dur, "total_cost_usd": cost,
                                    "stop_reason": r["stopReason"]}),
                };
                self.acp_emit(l, ev);
                self.emit_session(l);
                self.emit(json!({"t": "accounts"}));
            }
            Req::SetOption => {
                if let Some(e) = err {
                    l.st.lock().unwrap().last_error = Some(e);
                } else if let Some(c) = r["configOptions"].as_array() {
                    let mut st = l.st.lock().unwrap();
                    st.config_options = c.clone();
                    for o in c {
                        let cur = o["currentValue"].as_str().unwrap_or("").to_string();
                        match o["id"].as_str() {
                            Some("model") => {
                                st.opts.model = cur.clone();
                                st.model_actual = Some(cur);
                            }
                            Some("mode") => st.opts.permission_mode = cur,
                            _ => {}
                        }
                    }
                }
                self.persist_opts(l);
                self.emit_session(l);
            }
        }
    }

    fn acp_fail(&self, l: &Arc<Live>, msg: &str) {
        {
            let mut st = l.st.lock().unwrap();
            st.last_error = Some(msg.to_string());
            st.status = "error".into();
        }
        self.acp_emit(l, json!({"type": "result", "is_error": true, "result": msg}));
        self.emit_session(l);
    }

    fn acp_accum(&self, l: &Arc<Live>, kind: &str, msg_id: &str, text: &str) {
        let flush = {
            let st = l.st.lock().unwrap();
            match st.acp.as_ref().and_then(|a| a.acc.as_ref()) {
                Some((k, m, _)) => k != kind || m != msg_id,
                None => false,
            }
        };
        if flush {
            self.acp_flush(l);
        }
        let mut st = l.st.lock().unwrap();
        if let Some(a) = st.acp.as_mut() {
            let e = a.acc.get_or_insert_with(|| (kind.to_string(), msg_id.to_string(), String::new()));
            e.2.push_str(text);
        }
    }

    fn acp_flush(&self, l: &Arc<Live>) {
        let acc = l.st.lock().unwrap().acp.as_mut().and_then(|a| a.acc.take());
        let Some((kind, mid, text)) = acc else { return };
        if text.trim().is_empty() {
            return;
        }
        let uuid = format!("oc-{mid}");
        let ev = match kind.as_str() {
            "user" => json!({"type": "user", "uuid": uuid, "message": {"role": "user", "content": text}}),
            "thought" => json!({"type": "assistant", "uuid": uuid, "message": {"content": [{"type": "thinking", "thinking": text}]}}),
            _ => {
                l.st.lock().unwrap().last_text = text.clone();
                json!({"type": "assistant", "uuid": uuid, "message": {"content": [{"type": "text", "text": text}]}})
            }
        };
        self.acp_emit(l, ev);
    }

    fn acp_update(self: &Arc<Self>, l: &Arc<Live>, u: &Value) {
        let kind = u["sessionUpdate"].as_str().unwrap_or("");
        let replaying = l.st.lock().unwrap().acp.as_ref().map(|a| a.replaying).unwrap_or(false);
        let mid = u["messageId"].as_str().unwrap_or("");
        let text = u["content"]["text"].as_str().unwrap_or("");
        match kind {
            "user_message_chunk" => {
                // En vivo ya mostramos el mensaje al enviarlo.
                if replaying {
                    self.acp_accum(l, "user", mid, text);
                }
            }
            "agent_message_chunk" => {
                self.acp_accum(l, "text", mid, text);
                if !replaying && !text.is_empty() {
                    self.emit(json!({"t": "ev", "sid": l.id, "ev": {"type": "stream_event",
                        "event": {"type": "content_block_delta", "delta": {"type": "text_delta", "text": text}}}}));
                }
            }
            "agent_thought_chunk" => self.acp_accum(l, "thought", mid, text),
            "tool_call" | "tool_call_update" => {
                self.acp_flush(l);
                let id = u["toolCallId"].as_str().unwrap_or("").to_string();
                let status = u["status"].as_str().unwrap_or("");
                let (emit_use, emit_res) = {
                    let mut st = l.st.lock().unwrap();
                    let Some(a) = st.acp.as_mut() else { return };
                    let t = a.tools.entry(id.clone()).or_insert(ToolSt {
                        title: String::new(),
                        input: json!({}),
                        emitted: false,
                        done: false,
                    });
                    if let Some(ti) = u["title"].as_str().filter(|s| !s.is_empty()) {
                        t.title = ti.to_string();
                    } else if t.title.is_empty() {
                        t.title = u["name"].as_str().or(u["kind"].as_str()).unwrap_or("herramienta").to_string();
                    }
                    if u["rawInput"].as_object().map(|o| !o.is_empty()).unwrap_or(false) {
                        t.input = u["rawInput"].clone();
                    }
                    let started = matches!(status, "in_progress" | "completed" | "failed");
                    let emit_use = (started && !t.emitted).then(|| (t.title.clone(), t.input.clone()));
                    if emit_use.is_some() {
                        t.emitted = true;
                    }
                    let finished = matches!(status, "completed" | "failed") && !t.done;
                    if finished {
                        t.done = true;
                    }
                    let res = finished.then(|| {
                        let mut out = text_of(&u["content"]);
                        if out.is_empty() {
                            out = u["rawOutput"]["output"].as_str().unwrap_or("").to_string();
                        }
                        (out, status == "failed")
                    });
                    (emit_use, res)
                };
                if let Some((title, input)) = emit_use {
                    let name = title.split_whitespace().next().unwrap_or("herramienta").to_string();
                    let input = if input.as_object().map(|o| o.is_empty()).unwrap_or(true) { json!({"description": title}) } else { input };
                    self.acp_emit(l, crate::history::slim(json!({"type": "assistant", "uuid": format!("oc-tool-{id}"),
                        "message": {"content": [{"type": "tool_use", "id": id, "name": name, "input": input}]}})));
                }
                if let Some((out, is_err)) = emit_res {
                    self.acp_emit(l, crate::history::slim(json!({"type": "user", "uuid": format!("oc-res-{id}"),
                        "message": {"content": [{"type": "tool_result", "tool_use_id": id, "content": out, "is_error": is_err}]}})));
                }
            }
            "usage_update" => {
                {
                    let mut st = l.st.lock().unwrap();
                    if let Some(x) = u["used"].as_u64() {
                        st.ctx_tokens = x;
                    }
                    if let Some(x) = u["size"].as_u64() {
                        st.ctx_window = Some(x);
                    }
                    if let Some(c) = u["cost"]["amount"].as_f64() {
                        st.cost = c;
                        if let Some(a) = st.acp.as_mut() {
                            a.cost = c;
                        }
                    }
                }
                if !replaying {
                    self.emit_session(l);
                }
            }
            "available_commands_update" => {
                let cmds: Vec<Value> = u["availableCommands"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|c| json!({"name": c["name"], "description": c["description"]}))
                    .collect();
                l.st.lock().unwrap().commands = cmds.clone();
                self.emit(json!({"t": "commands", "sid": l.id, "commands": cmds}));
            }
            "current_mode_update" => {
                if let Some(m) = u["currentModeId"].as_str() {
                    l.st.lock().unwrap().opts.permission_mode = m.to_string();
                    self.emit_session(l);
                }
            }
            "plan" => {
                self.acp_flush(l);
                let mut t = String::from("**Plan**\n");
                for e in u["entries"].as_array().into_iter().flatten() {
                    let mark = match e["status"].as_str() {
                        Some("completed") => "✅",
                        Some("in_progress") => "⏳",
                        _ => "⬜",
                    };
                    t.push_str(&format!("- {mark} {}\n", e["content"].as_str().unwrap_or("")));
                }
                self.acp_emit(l, json!({"type": "assistant", "message": {"content": [{"type": "text", "text": t}]}}));
            }
            _ => {
                if let Some(c) = u["configOptions"].as_array() {
                    l.st.lock().unwrap().config_options = c.clone();
                    self.emit_session(l);
                }
            }
        }
    }

    fn acp_send_prompt(&self, l: &Arc<Live>, text: &str, images: &[Value]) {
        let Some(sid) = self.acp_remote(l) else { return };
        let mut full = text.to_string();
        {
            let mut st = l.st.lock().unwrap();
            let first = st.acp.as_ref().map(|a| a.first_prompt).unwrap_or(false);
            if let Some(a) = st.acp.as_mut() {
                a.turn_start = Some(Instant::now());
                a.first_prompt = false;
            }
            let opts = st.opts.clone();
            drop(st);
            if first && (opts.boss || opts.sudo || opts.parent.is_some()) {
                full.push_str(&format!("\n\n---\n(Contexto de Orquesta: {})", self.system_prompt(l, &opts)));
            }
        }
        self.acp_request(
            l,
            "session/prompt",
            {
                // Imágenes como bloques ACP («image» con data base64 y mimeType), antes del texto.
                let mut prompt: Vec<Value> = images
                    .iter()
                    .map(|i| json!({"type": "image", "data": i["data"], "mimeType": i["media_type"]}))
                    .collect();
                prompt.push(json!({"type": "text", "text": full}));
                json!({"sessionId": sid, "prompt": prompt})
            },
            Req::Prompt,
        );
    }

    /// Llamado desde send_message (el proceso ya está lanzado).
    pub fn acp_prompt(&self, l: &Arc<Live>, text: &str, images: &[Value], uuid: &str) {
        {
            let mut st = l.st.lock().unwrap();
            let content = crate::app::user_content(text, images);
            st.events.push(json!({"type": "user", "local": true, "uuid": uuid, "message": {"role": "user", "content": content}}));
        }
        let ready = l.st.lock().unwrap().acp.as_ref().map(|a| a.ready).unwrap_or(false);
        if ready {
            self.acp_send_prompt(l, text, images);
        } else if let Some(a) = l.st.lock().unwrap().acp.as_mut() {
            a.queue.push((text.to_string(), images.to_vec()));
        }
    }

    pub fn acp_cancel(&self, l: &Live) -> bool {
        let Some(sid) = self.acp_remote(l) else { return false };
        self.acp_write(l, json!({"jsonrpc": "2.0", "method": "session/cancel", "params": {"sessionId": sid}}));
        true
    }

    pub fn acp_answer(&self, l: &Live, p: &Value, allow: bool, always: bool) {
        let want = match (allow, always) {
            (true, true) => "allow_always",
            (true, false) => "allow_once",
            _ => "reject_once",
        };
        let opts = p["options"].as_array().cloned().unwrap_or_default();
        let pick = opts
            .iter()
            .find(|o| o["kind"] == want)
            .or_else(|| opts.iter().find(|o| o["kind"].as_str().map(|k| k.starts_with(if allow { "allow" } else { "reject" })).unwrap_or(false)));
        let outcome = match pick {
            Some(o) => json!({"outcome": "selected", "optionId": o["optionId"]}),
            None => json!({"outcome": "cancelled"}),
        };
        self.acp_write(l, json!({"jsonrpc": "2.0", "id": p["rpcId"], "result": {"outcome": outcome}}));
    }

    pub fn acp_set_option(&self, l: &Live, id: &str, value: &str) {
        let (ready, sid) = {
            let mut st = l.st.lock().unwrap();
            match id {
                "model" => st.opts.model = value.to_string(),
                "mode" => st.opts.permission_mode = value.to_string(),
                _ => {}
            }
            let ready = st.acp.as_ref().map(|a| a.ready).unwrap_or(false);
            (ready && st.stdin.is_some(), st.acp.as_ref().and_then(|a| a.remote.clone()))
        };
        self.persist_opts(l);
        if let (true, Some(sid)) = (ready, sid) {
            self.acp_request(l, "session/set_config_option", json!({"sessionId": sid, "configId": id, "value": value}), Req::SetOption);
        } else {
            self.emit_session(l);
        }
    }

    pub fn acp_recent_texts(&self, l: &Live, n: usize) -> Vec<(String, String)> {
        let st = l.st.lock().unwrap();
        let mut out = vec![];
        for e in &st.events {
            let role = e["type"].as_str().unwrap_or("");
            let msg = &e["message"];
            let text = match role {
                "user" => crate::history::user_text(msg),
                "assistant" => msg["content"][0]["text"].as_str().map(String::from),
                _ => None,
            };
            if let Some(t) = text {
                out.push((role.to_string(), t));
            }
        }
        let len = out.len();
        out.into_iter().skip(len.saturating_sub(n)).collect()
    }
}

// ------------------------------------------------------------------ utilidades (bloqueantes)

fn parse_time(s: &str) -> u64 {
    // "YYYY-MM-DDTHH:MM:SS(.sss)Z"
    let num = |a: usize, b: usize| s.get(a..b).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
    let (y, m, d, hh, mm, ss) = (num(0, 4), num(5, 7), num(8, 10), num(11, 13), num(14, 16), num(17, 19));
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = if y2 >= 0 { y2 } else { y2 - 399 } / 400;
    let yoe = y2 - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    (days * 86400 + hh * 3600 + mm * 60 + ss).max(0) as u64
}

/// Lista las sesiones de un agente ACP (lo lanza un momento).
pub fn list_sessions(bin: &std::path::Path, args: &[&str], env: &[(&str, std::path::PathBuf)]) -> Result<Vec<HistItem>> {
    let mut child = std::process::Command::new(bin)
        .no_window()
        .args(args)
        .envs(env.iter().map(|(k, v)| (*k, v.as_os_str())))
        .current_dir(crate::config::home())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let pid = child.id();
    let watchdog = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(20));
        crate::platform::kill_pid(pid);
    });
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut send = |id: u64, method: &str, params: Value| -> Result<()> {
        writeln!(stdin, "{}", json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        stdin.flush()?;
        Ok(())
    };
    let mut wait = |id: u64| -> Option<Value> {
        for line in lines.by_ref().map_while(Result::ok) {
            if let Ok(v) = serde_json::from_str::<Value>(&line) {
                if v["id"] == id && v.get("method").is_none() {
                    return Some(v);
                }
            }
        }
        None
    };
    send(1, "initialize", json!({"protocolVersion": 1, "clientCapabilities": {"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false}}))?;
    wait(1);
    let mut out = vec![];
    let mut cursor: Option<String> = None;
    for page in 0..10u64 {
        let mut params = json!({});
        if let Some(c) = &cursor {
            params["cursor"] = json!(c);
        }
        send(2 + page, "session/list", params)?;
        let Some(r) = wait(2 + page) else { break };
        for s in r["result"]["sessions"].as_array().into_iter().flatten() {
            out.push(HistItem {
                id: s["sessionId"].as_str().unwrap_or("").to_string(),
                path: Default::default(),
                cwd: s["cwd"].as_str().map(String::from),
                title: s["title"].as_str().unwrap_or("(sin título)").to_string(),
                mtime: parse_time(s["updatedAt"].as_str().unwrap_or("")),
                size: 0,
                custom: false,
                org: None,
            });
        }
        cursor = r["result"]["nextCursor"].as_str().map(String::from);
        if cursor.is_none() {
            break;
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    drop(watchdog);
    Ok(out)
}

/// Modelos disponibles en opencode (`opencode models`).
pub fn list_models(bin: &std::path::Path) -> Vec<String> {
    std::process::Command::new(bin)
        .no_window()
        .arg("models")
        .current_dir(crate::config::home())
        .stderr(Stdio::null())
        .output()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| l.contains('/') && !l.contains(' '))
                .collect()
        })
        .unwrap_or_default()
}
