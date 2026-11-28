//! Un `claude` de mentira para las pruebas automáticas: habla el mismo protocolo stream-json que el CLI real,
//! pero no usa red ni modelos (no gasta cuota ni necesita credenciales).
//!
//!   cargo build --example fake_claude
//!   claude_bin = target/debug/examples/fake_claude   (en la config de una instancia aislada de Orquesta)
//!
//! Comportamiento: responde «eco: <texto>». Si el texto contiene «PERMISO», pide permiso para usar Bash antes de
//! responder. Escribe su conversación en `~/.claude/projects/<carpeta>/<id>.jsonl` como el CLI real.
use serde_json::{Value, json};
use std::io::{BufRead, Write};

fn out(v: Value) {
    let mut o = std::io::stdout().lock();
    let _ = writeln!(o, "{v}");
    let _ = o.flush();
}

fn arg_after<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).map(|s| s.as_str())
}

fn project_dir(cwd: &str) -> String {
    cwd.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '-' }).collect()
}

fn append(path: &std::path::Path, v: Value) {
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{v}");
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(|s| s.as_str()) == Some("auth") {
        out(json!({"loggedIn": true, "email": "prueba@example.invalid", "subscriptionType": "max", "orgId": "org-prueba"}));
        return;
    }
    let stream_in = args.iter().any(|a| a == "--input-format");
    if !stream_in {
        // consultas de un solo disparo: títulos (--output-format json) y lectura de uso (stream-json)
        let mut prompt = String::new();
        let _ = std::io::stdin().lock().read_line(&mut prompt);
        if arg_after(&args, "--output-format") == Some("json") {
            out(json!({"type": "result", "is_error": false, "result": "Conversación de prueba"}));
        } else {
            out(json!({"type": "rate_limit_event", "rate_limit_info": {"status": "allowed", "rateLimitType": "five_hour", "utilization": 0.25, "resetsAt": 4102444800u64}}));
            out(json!({"type": "result", "subtype": "success", "is_error": false, "result": "ok"}));
        }
        return;
    }
    // el prompt del sistema lleva saltos de línea: si el sistema los rompe al lanzar, aquí llegaría vacío o cortado
    let sys = arg_after(&args, "--append-system-prompt").unwrap_or("");
    let cwd = std::env::current_dir().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
    let id = arg_after(&args, "--session-id").or_else(|| arg_after(&args, "--resume")).unwrap_or("sin-id").to_string();
    let home = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")).unwrap_or_default();
    let file = std::path::Path::new(&home).join(".claude/projects").join(project_dir(&cwd)).join(format!("{id}.jsonl"));
    let mut n = 0u32;
    let stdin = std::io::stdin();
    let mut lines = stdin.lock().lines().map_while(Result::ok);
    while let Some(line) = lines.next() {
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        match v["type"].as_str() {
            Some("control_request") => {
                out(json!({"type": "control_response", "response": {"subtype": "success", "request_id": v["request_id"],
                    "response": {"commands": [{"name": "compact", "description": "prueba"}], "model": "fake-claude"}}}));
            }
            Some("control_response") => {} // respuesta a nuestro permiso: la lee el bucle de abajo
            Some("user") => {
                let content = &v["message"]["content"];
                let text = content.as_str().map(String::from).unwrap_or_else(|| {
                    content.as_array().into_iter().flatten().filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join(" ")
                });
                n += 1;
                let uid = v["uuid"].as_str().map(String::from).unwrap_or_else(|| format!("u-{n}"));
                append(&file, json!({"type": "user", "uuid": uid, "cwd": cwd, "sessionId": id, "message": {"role": "user", "content": text}}));
                out(json!({"type": "system", "subtype": "init", "session_id": id, "model": "fake-claude", "permissionMode": "acceptEdits"}));
                if text.contains("PERMISO") {
                    out(json!({"type": "control_request", "request_id": format!("perm-{n}"),
                        "request": {"subtype": "can_use_tool", "tool_name": "Bash", "input": {"command": "echo hola"}}}));
                    // espera la respuesta del usuario
                    let mut allowed = false;
                    for l2 in lines.by_ref() {
                        if let Ok(r) = serde_json::from_str::<Value>(&l2) {
                            if r["type"] == "control_response" {
                                allowed = r["response"]["response"]["behavior"] == "allow";
                                break;
                            }
                        }
                    }
                    let reply = if allowed { "permiso concedido" } else { "permiso denegado" };
                    finish(&file, &id, &cwd, n, reply);
                    continue;
                }
                let reply = format!("eco: {text}{}", if sys.len() > 20 { " [prompt ok]" } else { "" });
                finish(&file, &id, &cwd, n, &reply);
            }
            _ => {}
        }
    }
}

fn finish(file: &std::path::Path, id: &str, cwd: &str, n: u32, reply: &str) {
    let aid = format!("a-{n}");
    let msg = json!({"type": "assistant", "uuid": aid, "session_id": id,
        "message": {"role": "assistant", "content": [{"type": "text", "text": reply}], "usage": {"input_tokens": 10, "output_tokens": 5}}});
    append(file, json!({"type": "assistant", "uuid": aid, "cwd": cwd, "sessionId": id, "message": msg["message"]}));
    out(msg);
    out(json!({"type": "result", "subtype": "success", "is_error": false, "result": reply, "session_id": id,
        "total_cost_usd": 0.0, "duration_ms": 5, "num_turns": 1}));
}
