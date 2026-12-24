//! Diagnóstico: comprueba de verdad (no solo que existan) las piezas de las que depende Orquesta y recuerda el
//! resultado anterior, para avisar cuando algo que funcionaba se rompe (p. ej. tras una actualización).
//! La revisión normal no gasta uso de ninguna cuenta ni abre programas; la completa sí.
use crate::app::{App, now};
use crate::{config, inbox};
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Resultado de una comprobación. `act`: botón que la interfaz ofrece para arreglarlo.
struct Out {
    status: &'static str,
    detail: String,
    fix: String,
    act: &'static str,
}

fn out(status: &'static str, detail: impl Into<String>) -> Out {
    Out { status, detail: detail.into(), fix: String::new(), act: "" }
}
fn ok(d: impl Into<String>) -> Out {
    out("ok", d)
}
fn off(d: impl Into<String>) -> Out {
    out("off", d)
}

impl Out {
    fn fix(mut self, f: impl Into<String>) -> Out {
        self.fix = f.into();
        self
    }
    fn act(mut self, a: &'static str) -> Out {
        self.act = a;
        self
    }
}

type Job = Box<dyn FnOnce() -> Result<Out> + Send>;

struct Check {
    id: String,
    group: &'static str,
    name: String,
    secs: u64,
    job: Job,
}

fn file() -> PathBuf {
    config::state_dir().join("diagnostico.json")
}

/// Último resultado guardado.
pub fn last() -> Value {
    std::fs::read_to_string(file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null)
}

/// Ejecuta un programa y devuelve su salida; falla si tarda demasiado o termina con error.
fn run(bin: impl AsRef<Path>, args: &[&str], secs: u64) -> Result<String> {
    let o = Command::new("timeout")
        .arg(secs.to_string())
        .arg(bin.as_ref())
        .args(args)
        .envs(crate::extra::desktop_env())
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::null())
        .output()?;
    let text = String::from_utf8_lossy(&o.stdout).trim().to_string();
    if !o.status.success() {
        let e = String::from_utf8_lossy(&o.stderr).trim().to_string();
        let e = if e.is_empty() { text } else { e };
        bail!("{}", if o.status.code() == Some(124) { "no respondió a tiempo".into() } else { e.lines().next().unwrap_or("terminó con error").to_string() });
    }
    Ok(text)
}

/// Lanza un programa que habla JSON por líneas, le manda `ask` y espera la primera línea que cumpla `is`.
fn talk(mut c: Command, ask: &[Value], secs: u64, is: impl Fn(&Value) -> bool + Send + 'static) -> Result<Value> {
    c.envs(crate::extra::desktop_env()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = c.spawn().map_err(|e| anyhow!("no se pudo ejecutar: {e}"))?;
    let mut stdin = child.stdin.take().unwrap();
    let (stdout, mut stderr) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
    for a in ask {
        let _ = writeln!(stdin, "{a}");
    }
    let _ = stdin.flush();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for l in BufReader::new(stdout).lines().map_while(|l| l.ok()) {
            if let Some(v) = serde_json::from_str::<Value>(&l).ok().filter(|v| is(v)) {
                let _ = tx.send(v);
                return;
            }
        }
    });
    let r = rx.recv_timeout(Duration::from_secs(secs));
    drop(stdin);
    let died = child.try_wait().ok().flatten().is_some();
    let _ = child.kill();
    let _ = child.wait();
    match r {
        Ok(v) => Ok(v),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) if !died => bail!("arrancó pero no respondió en {secs} s"),
        Err(_) => {
            let mut e = String::new();
            let _ = stderr.by_ref().take(4000).read_to_string(&mut e);
            bail!("se cerró sin responder{}", e.trim().lines().last().map(|l| format!(": {l}")).unwrap_or_default())
        }
    }
}

fn mcp_hello() -> [Value; 3] {
    [
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "orquesta-diagnostico", "version": "1"}}}),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
    ]
}

fn tools_count(v: &Value) -> Result<usize> {
    if let Some(e) = v["error"]["message"].as_str() {
        bail!("{e}");
    }
    Ok(v["result"]["tools"].as_array().map(|a| a.len()).unwrap_or(0))
}

fn ago(t: u64) -> String {
    let s = now().saturating_sub(t);
    match s {
        0..=119 => "hace un momento".into(),
        120..=7199 => format!("hace {} min", s / 60),
        7200..=172_799 => format!("hace {} h", s / 3600),
        _ => format!("hace {} días", s / 86400),
    }
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn mtime(p: &Path) -> u64 {
    std::fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0)
}

/// Petición HTTP mínima a la API local por su socket.
fn api_get(path: &str) -> Result<Value> {
    let token = std::fs::read_to_string(config::config_dir().join("api-token"))?;
    let mut s = std::os::unix::net::UnixStream::connect(crate::api::socket_path()).map_err(|e| anyhow!("no se puede conectar al socket: {e}"))?;
    s.set_read_timeout(Some(Duration::from_secs(10)))?;
    write!(s, "GET {path} HTTP/1.1\r\nHost: orquesta\r\nAuthorization: Bearer {}\r\nConnection: close\r\n\r\n", token.trim())?;
    let mut raw = String::new();
    s.read_to_string(&mut raw)?;
    let (head, body) = raw.split_once("\r\n\r\n").ok_or_else(|| anyhow!("respuesta vacía"))?;
    let v: Value = serde_json::from_str(body.trim()).unwrap_or(Value::Null);
    if !head.starts_with("HTTP/1.1 200") {
        bail!("{}", v["error"].as_str().unwrap_or(head.lines().next().unwrap_or("error")));
    }
    Ok(v)
}

fn checks(app: &Arc<App>, deep: bool) -> Vec<Check> {
    let cfg = app.cfg.read().unwrap().clone();
    let mut v: Vec<Check> = vec![];
    let mut add = |id: &str, group: &'static str, name: &str, secs: u64, job: Job| v.push(Check { id: id.into(), group, name: name.into(), secs, job });

    // ---------------------------------------------------------------- núcleo
    let g = "Orquesta";
    add("binario", g, "Versión en marcha", 5, {
        let inst = config::home().join(".local/bin/orquesta");
        Box::new(move || {
            let me = std::fs::read_link("/proc/self/exe")?;
            let same = |a: &Path, b: &Path| std::fs::read(a).ok().zip(std::fs::read(b).ok()).is_some_and(|(x, y)| x == y);
            let v = env!("CARGO_PKG_VERSION");
            // si se reinstaló, /proc/self/exe apunta al archivo borrado pero aún se puede leer
            if inst.exists() && !same(Path::new("/proc/self/exe"), &inst) && (me.starts_with(config::home().join(".local/bin")) || me.to_string_lossy().ends_with("(deleted)")) {
                return Ok(out("warn", format!("{v}: hay otra versión instalada que aún no está en marcha")).fix("Sal de Orquesta del todo y vuelve a abrirla cuando no haya sesiones trabajando"));
            }
            Ok(ok(v))
        })
    });
    add("datos", g, "Datos y configuración", 10, Box::new(|| {
        let dir = config::state_dir();
        let probe = dir.join(".diagnostico");
        std::fs::write(&probe, "x").map_err(|e| anyhow!("no se puede escribir en {}: {e}", dir.display()))?;
        let _ = std::fs::remove_file(probe);
        for f in [config::config_dir().join("config.json"), dir.join("sessions.json"), dir.join("bandeja.json")] {
            if let Ok(t) = std::fs::read_to_string(&f) {
                serde_json::from_str::<Value>(&t).map_err(|e| anyhow!("{} está dañado: {e}", f.display()))?;
            }
        }
        let c = std::ffi::CString::new(dir.to_string_lossy().as_bytes())?;
        let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
        unsafe { libc::statvfs(c.as_ptr(), &mut s) };
        let gb = s.f_bavail as f64 * s.f_frsize as f64 / 1e9;
        Ok(if gb < 2.0 { out("warn", format!("quedan {gb:.1} GB libres")).fix("Libera espacio en el disco") } else { ok(format!("{gb:.0} GB libres")) })
    }));
    let service = app.service;
    add("servicio", g, "Servicio en segundo plano", 15, Box::new(move || {
        if !config::home().join(".config/systemd/user/orquesta.service").exists() {
            return Ok(off("no instalado (Orquesta vive solo con su ventana)"));
        }
        let en = run("systemctl", &["--user", "is-enabled", "orquesta.service"], 10).unwrap_or_else(|e| e.to_string());
        if en != "enabled" {
            return Ok(out("warn", format!("no arranca con la sesión ({en})")).fix("systemctl --user enable orquesta.service"));
        }
        Ok(if service { ok("activo y arranca al iniciar sesión") } else { out("warn", "instalado, pero este núcleo no corre como servicio").fix("Cierra Orquesta del todo y vuelve a abrirla") })
    }));
    let remote = cfg.remote.enabled;
    add("api", g, "API local", 12, Box::new(move || {
        if !remote {
            return Ok(off("desactivada en Ajustes"));
        }
        let i = api_get("/v1/info")?;
        Ok(ok(format!("responde (v{})", i["api"].as_u64().unwrap_or(crate::api::API_VERSION as u64))))
    }));
    add("ventana", g, "Ventana (Electron)", 15, Box::new(|| {
        let e = crate::find_electron().ok_or_else(|| anyhow!("no encontré Electron"))?;
        // --version abre el binario entero: detecta bibliotecas que falten tras actualizar
        Ok(ok(format!("Electron {}", run(e, &["--version"], 12)?.trim_start_matches('v'))))
    }));
    {
        let (exe, port, secret) = (app.exe.clone(), cfg.port, app.secret.clone());
        add("jefe", g, "Herramientas de la sesión jefe", 15, Box::new(move || {
            let mut c = Command::new(exe);
            c.arg("mcp").env("ORQUESTA_URL", format!("http://127.0.0.1:{port}")).env("ORQUESTA_SECRET", secret).env("ORQUESTA_SESSION", "diagnostico");
            let ask = [json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}),
                json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "list_accounts", "arguments": {}}})];
            let r = talk(c, &ask, 12, |v| v["id"] == 2)?;
            if r["result"]["isError"] == true {
                bail!("{}", r["result"]["content"][0]["text"].as_str().unwrap_or("error"));
            }
            Ok(ok("responden"))
        }));
    }
    {
        let app = app.clone();
        add("historial", g, "Lectura de conversaciones", 25, Box::new(move || {
            let items = app.hist.scan(&app.roots());
            let Some(n) = items.iter().max_by_key(|i| i.mtime) else { return Ok(off("aún no hay conversaciones")) };
            let p = crate::history::find(&app.roots(), &n.id).ok_or_else(|| anyhow!("no encuentro el archivo de la última conversación"))?;
            if crate::history::transcript(&p, 200).is_empty() && std::fs::metadata(&p).map(|m| m.len() > 20_000).unwrap_or(false) {
                return Ok(out("fail", "Claude Code cambió el formato de sus conversaciones").fix("Hay que actualizar Orquesta"));
            }
            Ok(ok(format!("{}; la última, {}", count(items.len(), "conversación", "conversaciones"), ago(n.mtime))))
        }));
    }

    // ---------------------------------------------------------------- Claude
    let g = "Claude";
    let bin = cfg.bin();
    {
        let bin = bin.clone();
        add("claude", g, "Claude Code", 40, Box::new(move || {
            let ver = run(&bin, &["--version"], 15).map_err(|e| anyhow!("no funciona {}: {e}", bin.display()))?;
            // mismas opciones con que se abren las sesiones; «initialize» no gasta uso
            let mut c = Command::new(&bin);
            c.args(crate::app::CLI_BASE).args(crate::inbox::cli_args()).args(["--no-session-persistence", "--autocompact", "auto", "--effort", "low"]);
            c.current_dir(std::env::temp_dir());
            let ask = [json!({"type": "control_request", "request_id": "d1", "request": {"subtype": "initialize"}})];
            let r = talk(c, &ask, 30, |v| v["type"] == "control_response").map_err(|e| anyhow!("{ver}: {e}"))?;
            if r["response"]["subtype"] == "error" {
                bail!("{ver}: {}", r["response"]["error"].as_str().unwrap_or("rechazó la conexión"));
            }
            let m = r["response"]["response"]["models"].as_array().map(|a| a.len()).unwrap_or(0);
            Ok(ok(format!("{ver} · se entiende con Orquesta · {m} modelos")))
        }));
    }
    for a in cfg.accounts.iter().filter(|a| !a.is_acp()) {
        let (app, id) = (app.clone(), a.id.clone());
        let rt = tokio::runtime::Handle::current();
        add(&format!("cuenta:{}", a.id), g, &format!("Cuenta {}", a.label), 100, Box::new(move || {
            let r = if deep { rt.block_on(app.refresh_usage(&id)) } else { rt.block_on(app.verify_account(&id)).map(|_| ()) };
            if let Err(e) = r {
                let m = e.to_string();
                let login = crate::app::auth_error(&m) || m.contains("sesión iniciada") || m.contains("expired");
                let limit = m.to_lowercase().contains("limit");
                let o = out(if limit { "warn" } else { "fail" }, m);
                return Ok(if login { o.fix("Vuelve a iniciar sesión en esta cuenta").act("login") } else { o });
            }
            if app.logged_out.lock().unwrap().contains(&id) {
                return Ok(out("fail", "la sesión caducó").fix("Vuelve a iniciar sesión en esta cuenta").act("login"));
            }
            Ok(ok(if deep { "respondió a un mensaje de prueba" } else { "sesión iniciada (la prueba completa le manda un mensaje)" }))
        }));
    }

    // ---------------------------------------------------------------- otros motores
    let g = "Otros motores";
    if cfg.accounts.iter().any(|a| a.is_opencode()) {
        let bin = cfg.opencode();
        add("opencode", g, "OpenCode", 60, Box::new(move || {
            let ver = run(&bin, &["--version"], 15)?;
            crate::acp::list_sessions(&bin, &["acp"], &[]).map_err(|e| anyhow!("{ver}: no responde al protocolo: {e}"))?;
            let n = crate::acp::list_models(&bin).len();
            Ok(if n == 0 { out("warn", format!("{ver}: sin modelos disponibles")) } else { ok(format!("{ver} · {n} modelos")) })
        }));
    }
    for a in cfg.accounts.iter().filter(|a| a.is_codex()) {
        let (home, bin) = (a.codex_home(), cfg.codex_acp());
        add(&format!("codex:{}", a.id), g, &format!("Codex ({})", a.label), 40, Box::new(move || {
            let bin = bin.ok_or_else(|| anyhow!("falta codex-acp"))?;
            if !home.join("auth.json").exists() {
                return Ok(out("fail", "la cuenta no tiene sesión iniciada"));
            }
            crate::acp::list_sessions(&bin, &[], &[("CODEX_HOME", home)])?;
            Ok(ok("responde"))
        }));
    }
    for (id, url) in crate::ops::local_providers().into_iter().filter(|(id, _)| id == "llamacpp") {
        add(&format!("local:{id}"), g, "llama.cpp (modelos locales)", 10, Box::new(move || {
            let r = ureq::get(&format!("{url}/models")).config().timeout_global(Some(Duration::from_secs(5))).build().call();
            match r {
                Ok(mut r) => Ok(ok(count(r.body_mut().read_json::<Value>()?["data"].as_array().map(|a| a.len()).unwrap_or(0), "modelo", "modelos"))),
                Err(_) => Ok(out("warn", "configurado en opencode, pero no responde").fix("Arranca llama-server (systemctl --user start llama)")),
            }
        }));
    }
    if config::which("ollama").is_some() {
        add("ollama", g, "Ollama (modelos locales)", 10, Box::new(|| {
            let r = ureq::get("http://127.0.0.1:11434/api/tags").config().timeout_global(Some(Duration::from_secs(5))).build().call();
            match r {
                Ok(mut r) => Ok(ok(count(r.body_mut().read_json::<Value>()?["models"].as_array().map(|a| a.len()).unwrap_or(0), "modelo", "modelos"))),
                Err(_) => Ok(off("instalado, pero no está en marcha")),
            }
        }));
    }

    // ---------------------------------------------------------------- MCP
    for m in cfg.mcp_servers.clone() {
        add(&format!("mcp:{}", m.name), "Servidores MCP", &m.name.clone(), 45, Box::new(move || {
            if m.url.is_empty() {
                let mut c = Command::new(config::expand(&m.command));
                c.args(&m.args).envs(&m.env).current_dir(config::home());
                let n = tools_count(&talk(c, &mcp_hello(), 35, |v| v["id"] == 2)?)?;
                return Ok(ok(count(n, "herramienta", "herramientas")));
            }
            let mut r = ureq::post(&m.url).config().timeout_global(Some(Duration::from_secs(20))).http_status_as_error(false).build()
                .header("accept", "application/json, text/event-stream");
            for (k, v) in &m.headers {
                r = r.header(k, v);
            }
            let s = r.send_json(&mcp_hello()[0])?.status().as_u16();
            Ok(match s {
                200..=299 => ok("responde"),
                401 | 403 => out("warn", format!("pide autorización ({s})")).fix("Revisa la clave en Servidores MCP"),
                _ => out("fail", format!("respondió con el error {s}")),
            })
        }));
    }

    // ---------------------------------------------------------------- conexiones
    let g = "Conexiones";
    for (ch, name, on) in [(inbox::MAIL, "Correo (Thunderbird)", cfg.inbox.mail), (inbox::WA, "WhatsApp (ZapZap)", cfg.inbox.whatsapp)] {
        let app = app.clone();
        add(ch, g, name, 140, Box::new(move || {
            if !on {
                return Ok(off("sin conectar").act("inbox"));
            }
            if deep {
                return Ok(match inbox::deep_check(ch) {
                    Ok(d) => ok(d),
                    Err(e) => out("fail", e.to_string()).act("inbox"),
                });
            }
            let s = inbox::channel(&app, ch);
            let d = s["detail"].as_str().unwrap_or("").to_string();
            Ok(match s["state"].as_str() {
                Some("ok") => ok(d),
                Some("sleep") | Some("loading") => ok(d),
                Some("restart") | Some("login") => out("warn", d).act("inbox"),
                _ => out("fail", d).act("inbox"),
            })
        }));
    }
    if config::home().join(".config/systemd/user/puente.service").exists() {
        add("puente", g, "Puente (teléfono)", 12, Box::new(|| {
            let s = run("systemctl", &["--user", "is-active", "puente.service"], 8).unwrap_or_else(|e| e.to_string());
            if s != "active" {
                return Ok(out("fail", format!("su servicio está detenido ({s})")).fix("systemctl --user restart puente.service"));
            }
            let t = crate::api::last_seen();
            Ok(ok(if t == 0 { "en marcha; aún no ha usado Orquesta desde que arrancó".into() } else { format!("en marcha; usó Orquesta {}", ago(t)) }))
        }));
    }

    // ---------------------------------------------------------------- herramientas del sistema
    let g = "Sistema";
    add("git", g, "Git", 10, Box::new(|| Ok(ok(run("git", &["--version"], 8)?.replace("git version ", "")))));
    add("gh", g, "GitHub (pull requests)", 20, Box::new(|| {
        if config::which("gh").is_none() {
            return Ok(off("gh no está instalado"));
        }
        Ok(match run("gh", &["auth", "status"], 15) {
            Ok(_) => ok("sesión iniciada"),
            Err(e) => out("warn", e.to_string()).fix("gh auth login"),
        })
    }));
    add("terminal", g, "Terminal integrada", 10, Box::new(|| {
        use portable_pty::{CommandBuilder, PtySize, native_pty_system};
        let p = native_pty_system().openpty(PtySize { rows: 24, cols: 80, pixel_width: 0, pixel_height: 0 })?;
        let mut c = p.slave.spawn_command(CommandBuilder::new("true"))?;
        if c.wait()?.success() { Ok(ok("funciona")) } else { bail!("no pudo ejecutar un comando") }
    }));
    add("avisos", g, "Avisos del escritorio", 5, Box::new(|| {
        Ok(if config::which("notify-send").is_some() { ok("notify-send disponible") } else { out("warn", "falta notify-send").fix("Instala libnotify") })
    }));
    add("capturas", g, "Capturas de pantalla", 5, Box::new(|| {
        let t = ["spectacle", "grim", "gnome-screenshot"].into_iter().find(|t| config::which(t).is_some());
        Ok(match t {
            Some(t) => ok(t),
            None => out("warn", "no hay una herramienta de capturas").fix("Instala spectacle"),
        })
    }));
    add("voz", g, "Dictado por voz", if deep { 60 } else { 5 }, Box::new(move || {
        Ok(match crate::voice::available() {
            (false, _) => off("whisper-cpp no está instalado"),
            (_, false) => off("sin descargar; se ofrece al pulsar el micrófono"),
            _ if deep => {
                crate::voice::test()?;
                ok("transcribe")
            }
            _ => ok("instalado"),
        })
    }));
    let dir = app.bin_dir.clone();
    add("sudo", g, "Sudo para las sesiones", 5, Box::new(move || {
        let t = std::fs::read_to_string(dir.join("askpass")).map_err(|_| anyhow!("falta el asistente de contraseña"))?;
        let exe = t.split('\'').nth(1).unwrap_or("").to_string();
        Ok(if Path::new(&exe).exists() { ok("listo") } else { out("fail", format!("apunta a un programa que ya no existe: {exe}")).fix("Reinicia Orquesta") })
    }));
    v
}

static RUNNING: AtomicBool = AtomicBool::new(false);

/// Ejecuta todas las comprobaciones en paralelo; cada resultado se anuncia al llegar.
pub async fn check(app: &Arc<App>, deep: bool) -> Result<Value> {
    if RUNNING.swap(true, Ordering::SeqCst) {
        bail!("ya hay una revisión en marcha");
    }
    struct Free;
    impl Drop for Free {
        fn drop(&mut self) {
            RUNNING.store(false, Ordering::SeqCst);
        }
    }
    let _free = Free;
    let prev = last();
    let was = |id: &str| prev["checks"].as_array().into_iter().flatten().find(|c| c["id"] == id).cloned();
    let print = fingerprint(app);
    let all = checks(app, deep);
    app.emit(json!({"t": "diag", "state": "start", "total": all.len()}));
    let tasks = all.into_iter().map(|c| {
        let app = app.clone();
        async move {
            let (t0, id, group, name) = (Instant::now(), c.id, c.group, c.name);
            let r = tokio::time::timeout(Duration::from_secs(c.secs), tokio::task::spawn_blocking(c.job)).await;
            let o = match r {
                Ok(Ok(Ok(o))) => o,
                Ok(Ok(Err(e))) => out("fail", e.to_string()),
                Ok(Err(_)) => out("fail", "la comprobación falló por dentro"),
                Err(_) => out("fail", format!("no terminó en {} s", c.secs)),
            };
            let v = json!({"id": id, "group": group, "name": name, "status": o.status, "detail": o.detail, "fix": o.fix, "act": o.act, "ms": t0.elapsed().as_millis() as u64});
            app.emit(json!({"t": "diag", "state": "one", "check": v}));
            v
        }
    });
    let mut list: Vec<Value> = futures_util::future::join_all(tasks).await;
    let mut broken = vec![];
    for c in &mut list {
        let before = was(c["id"].as_str().unwrap_or(""));
        let status = c["status"].as_str().unwrap_or("").to_string();
        let same = before.as_ref().is_some_and(|b| b["status"] == c["status"]);
        c["since"] = if same { before.as_ref().unwrap()["since"].clone() } else { json!(now()) };
        if status == "fail" && before.as_ref().is_some_and(|b| b["status"] == "ok") {
            c["broke"] = json!(true);
            broken.push(format!("{}: {}", c["name"].as_str().unwrap_or(""), c["detail"].as_str().unwrap_or("")));
        } else if same && before.is_some_and(|b| b["broke"] == true) {
            c["broke"] = json!(true);
        }
    }
    let v = json!({"at": now(), "deep": deep, "print": print, "checks": list});
    config::write_private(&file(), &v.to_string())?;
    app.emit(json!({"t": "diag", "state": "done", "result": v, "broken": broken}));
    if !broken.is_empty() {
        app.bus.push(&json!({"t": "notice", "sid": "", "kind": "diag", "title": "Algo dejó de funcionar", "body": broken.join(" · "), "child": false, "at": now()}));
    }
    Ok(v)
}

/// Cambia cuando se actualiza algún programa del que depende Orquesta.
fn fingerprint(app: &App) -> Value {
    let cfg = app.cfg.read().unwrap().clone();
    let real = |p: Option<PathBuf>| p.and_then(|p| p.canonicalize().ok()).map(|p| format!("{}@{}", p.display(), mtime(&p))).unwrap_or_default();
    json!([
        real(Some(cfg.bin())), real(Some(cfg.opencode())), real(cfg.codex_acp()), real(crate::find_electron()),
        real(config::which("thunderbird")), real(config::which("zapzap")), real(config::which("git")), env!("CARGO_PKG_VERSION"),
    ])
}

/// Revisión automática: al día siguiente de la última o cuando se actualiza algún programa.
pub async fn watch(app: Arc<App>) {
    tokio::time::sleep(Duration::from_secs(180)).await;
    let mut tick = tokio::time::interval(Duration::from_secs(1800));
    loop {
        tick.tick().await;
        let l = last();
        let stale = now().saturating_sub(l["at"].as_u64().unwrap_or(0)) > 86_400;
        if stale || l["print"] != fingerprint(&app) {
            let _ = check(&app, false).await;
        }
    }
}

/// `orquesta diagnostico [--completo]`: lo mismo desde la terminal.
pub fn cli(deep: bool) -> Result<i32> {
    let token = std::fs::read_to_string(config::config_dir().join("api-token"))?;
    let body = json!({"deep": deep}).to_string();
    let mut s = std::os::unix::net::UnixStream::connect(crate::api::socket_path()).map_err(|_| anyhow!("Orquesta no está en marcha"))?;
    write!(s, "POST /v1/rpc/diag HTTP/1.1\r\nHost: orquesta\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", token.trim(), body.len())?;
    let mut raw = String::new();
    s.read_to_string(&mut raw)?;
    // la respuesta puede venir en trozos: basta con lo que hay entre la primera y la última llave
    let b = raw.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or("");
    let v: Value = serde_json::from_str(b.get(b.find('{').unwrap_or(0)..b.rfind('}').map(|i| i + 1).unwrap_or(0)).unwrap_or(""))?;
    if let Some(e) = v["error"].as_str() {
        bail!("{e}");
    }
    let (mut group, mut bad) = (String::new(), 0);
    for c in v["ok"]["checks"].as_array().into_iter().flatten() {
        let t = |k: &str| c[k].as_str().unwrap_or("");
        if t("group") != group {
            group = t("group").into();
            println!("\n{group}");
        }
        let mark = match t("status") { "ok" => "✓", "warn" => "!", "off" => "·", _ => "✗" };
        bad += (t("status") == "fail") as i32;
        println!("  {mark} {}: {}{}", t("name"), t("detail"), if t("fix").is_empty() { String::new() } else { format!("\n      → {}", t("fix")) });
    }
    println!("\n{}", if bad == 0 { "Todo en orden.".into() } else { format!("{bad} con problemas.") });
    Ok((bad > 0) as i32)
}
