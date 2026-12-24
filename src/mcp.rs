//! Servidor MCP (stdio) que se le da a la sesión jefe, y el helper SUDO_ASKPASS.
//! Ambos reenvían al servidor HTTP local de Orquesta.
use serde_json::{Value, json};
use std::io::{BufRead, Write};

fn tools() -> Value {
    json!([
        {
            "name": "list_accounts",
            "description": "Lista las cuentas configuradas en Orquesta (Claude con su uso de 5 h y semanal, OpenCode con sus modelos gratis/locales, Codex) y cuántas sesiones tienen activas. Úsala para elegir a qué cuenta y modelo encargar trabajo.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "start_session",
            "description": "Crea una nueva sesión en la cuenta indicada (Claude, OpenCode u otro motor; ver list_accounts), en una carpeta, y le envía la primera instrucción. Devuelve su session_id. La sesión trabaja en paralelo; usa wait_session para esperar su respuesta.",
            "inputSchema": {"type": "object", "required": ["account", "cwd", "prompt"], "properties": {
                "account": {"type": "string", "description": "id de la cuenta (ver list_accounts)"},
                "cwd": {"type": "string", "description": "Carpeta de trabajo absoluta (o con ~)"},
                "prompt": {"type": "string", "description": "Instrucción completa y autosuficiente"},
                "name": {"type": "string", "description": "Nombre corto para mostrar"},
                "model": {"type": "string", "description": "Claude: fable | opus | sonnet | haiku (todos con 1M de contexto). OpenCode: proveedor/modelo (p. ej. opencode/…-free u ollama/…). Codex: omítelo"},
                "worktree": {"type": "boolean", "description": "Trabajar en un worktree git aislado (rama propia). Úsalo cuando varias sesiones editen el mismo repositorio a la vez"},
                "effort": {"type": "string", "enum": ["low", "medium", "high", "xhigh", "max"]},
                "permission_mode": {"type": "string", "enum": ["manual", "acceptEdits", "auto", "plan", "dontAsk", "bypassPermissions"], "description": "Por defecto el mismo modo que la sesión jefe"},
                "sudo": {"type": "boolean", "description": "Permitir sudo (solo si la sesión jefe lo tiene)"}
            }}
        },
        {
            "name": "send_message",
            "description": "Envía otra instrucción a una sesión existente (creada por ti o cualquier otra listada). Si está trabajando, el mensaje queda en cola.",
            "inputSchema": {"type": "object", "required": ["session_id", "message"], "properties": {
                "session_id": {"type": "string"}, "message": {"type": "string"}
            }}
        },
        {
            "name": "wait_session",
            "description": "Espera a que la sesión termine su turno (o quede esperando un permiso del usuario) y devuelve su estado y su última respuesta.",
            "inputSchema": {"type": "object", "required": ["session_id"], "properties": {
                "session_id": {"type": "string"},
                "timeout_s": {"type": "integer", "description": "Máximo de segundos a esperar (por defecto 600, máximo 1800)"}
            }}
        },
        {
            "name": "read_session",
            "description": "Lee los últimos mensajes (usuario y asistente) de una sesión.",
            "inputSchema": {"type": "object", "required": ["session_id"], "properties": {
                "session_id": {"type": "string"}, "last_n": {"type": "integer", "description": "Cuántos mensajes (por defecto 6)"}
            }}
        },
        {
            "name": "list_sessions",
            "description": "Lista las sesiones abiertas en Orquesta y todas las que creaste tú, aunque estén cerradas (las tuyas primero), con id, cuenta, carpeta y estado.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "interrupt_session",
            "description": "Interrumpe el turno en curso de una sesión.",
            "inputSchema": {"type": "object", "required": ["session_id"], "properties": {"session_id": {"type": "string"}}}
        },
        {
            "name": "stop_session",
            "description": "Detiene el proceso de una sesión (la conversación se conserva y puede retomarse).",
            "inputSchema": {"type": "object", "required": ["session_id"], "properties": {"session_id": {"type": "string"}}}
        },
        {
            "name": "branch_session",
            "description": "Crea una rama de una sesión que tú creaste: una sesión nueva con el historial exactamente igual hasta un turno (la original no cambia). Sirve para probar otro camino desde un punto anterior sin arrastrar lo que vino después. Devuelve el session_id de la rama.",
            "inputSchema": {"type": "object", "required": ["session_id"], "properties": {
                "session_id": {"type": "string"},
                "turn": {"type": "integer", "description": "Turno (instrucción enviada a la sesión) desde el que ramificar: 1 = el primero, -1 = el último (por defecto), -2 = el penúltimo…"},
                "mode": {"type": "string", "enum": ["continue", "edit"], "description": "continue (por defecto): conserva ese turno con su respuesta. edit: corta justo antes de esa instrucción, para mandar otra en su lugar"},
                "prompt": {"type": "string", "description": "Instrucción que se envía a la rama al crearla (en edit, la que reemplaza a la de ese turno)"},
                "worktree": {"type": "boolean", "description": "La rama trabaja en un worktree aislado con los archivos de ese punto (para que no pise a la original)"},
                "name": {"type": "string", "description": "Nombre corto para mostrar"}
            }}
        },
        {
            "name": "delete_sessions",
            "description": "Elimina sesiones que tú creaste (y las que ellas crearon): quita la conversación y su registro en Orquesta. Las de Claude van a la papelera; las de OpenCode/Codex se borran definitivamente. Úsala solo si el usuario pide borrarlas o limpiar; no borres los archivos a mano. No elimina las que están trabajando (antes stop_session). Los ids salen de list_sessions.",
            "inputSchema": {"type": "object", "required": ["session_ids"], "properties": {
                "session_ids": {"type": "array", "items": {"type": "string"}, "description": "ids de las sesiones a eliminar"}
            }}
        }
    ])
}

pub fn run_mcp() -> anyhow::Result<()> {
    let url = std::env::var("ORQUESTA_URL")?;
    let secret = std::env::var("ORQUESTA_SECRET")?;
    let session = std::env::var("ORQUESTA_SESSION")?;
    let inbox = std::env::args().nth(2).as_deref() == Some("mensajes");
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let line = line?;
        let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
        let Some(id) = msg.get("id").cloned() else { continue }; // notificaciones
        let method = msg["method"].as_str().unwrap_or("");
        let result: Result<Value, (i64, String)> = match method {
            "initialize" => Ok(json!({
                "protocolVersion": msg["params"]["protocolVersion"].as_str().unwrap_or("2025-06-18"),
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "orquesta", "version": env!("CARGO_PKG_VERSION")}
            })),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({"tools": if inbox { crate::inbox::tools() } else { tools() }})),
            "tools/call" => {
                let name = msg["params"]["name"].as_str().unwrap_or("");
                let args = msg["params"]["arguments"].clone();
                let r = ureq::post(&format!("{url}/api/mcp/{name}"))
                    .header("x-orquesta", &secret)
                    .send_json(json!({"caller": session, "args": args}));
                let (text, is_error) = match r {
                    Ok(mut resp) => match resp.body_mut().read_json::<Value>() {
                        Ok(v) => (
                            v["text"].as_str().map(String::from).unwrap_or_else(|| v.to_string()),
                            v["error"].as_bool().unwrap_or(false),
                        ),
                        Err(e) => (format!("respuesta inválida: {e}"), true),
                    },
                    Err(e) => (format!("Orquesta no respondió: {e}"), true),
                };
                Ok(json!({"content": [{"type": "text", "text": text}], "isError": is_error}))
            }
            _ => Err((-32601, format!("método no soportado: {method}"))),
        };
        let out = match result {
            Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
            Err((code, m)) => json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": m}}),
        };
        writeln!(stdout, "{out}")?;
        stdout.flush()?;
    }
    Ok(())
}

pub fn run_askpass() -> i32 {
    let (Ok(url), Ok(token)) = (std::env::var("ORQUESTA_URL"), std::env::var("ORQUESTA_ASKPASS_TOKEN")) else {
        eprintln!("orquesta askpass: falta el entorno de Orquesta");
        return 1;
    };
    match ureq::get(&format!("{url}/api/askpass")).header("x-askpass", &token).call() {
        Ok(mut r) => match r.body_mut().read_to_string() {
            Ok(pw) if !pw.is_empty() => {
                println!("{pw}");
                0
            }
            _ => 1,
        },
        Err(_) => {
            eprintln!("orquesta askpass: sudo no está desbloqueado en Orquesta");
            1
        }
    }
}
