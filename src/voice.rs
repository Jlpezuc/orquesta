//! Dictado: transcribe en este equipo con whisper.cpp (`whisper-server`). El programa se arranca al empezar a dictar,
//! escucha solo en 127.0.0.1 bajo una ruta secreta y se cierra tras un rato sin uso (libera la memoria de la gráfica).
use crate::app::App;
use crate::config;
use anyhow::{Result, anyhow, bail};
use base64::Engine;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const HF: &str = "https://huggingface.co";
/// (archivo, dirección, sha256, tamaño)
const FILES: [(&str, &str, &str, u64); 2] = [
    ("ggml-silero-v6.2.0.bin", "ggml-org/whisper-vad", "2aa269b785eeb53a82983a20501ddf7c1d9c48e33ab63a41391ac6c9f7fb6987", 885_098),
    ("ggml-large-v3-turbo-q5_0.bin", "ggerganov/whisper.cpp", "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2", 574_041_195),
];
const IDLE: Duration = Duration::from_secs(5 * 60);
/// Vocabulario habitual. Solo palabras sueltas: con frases, el modelo se salta o se inventa partes de lo dictado.
const HINT: &str = "Worktree, commit, pull request, GitHub, frontend, backend, endpoint, bug, Claude Code, Supabase.";

struct Server {
    child: Child,
    url: String,
    used: Instant,
}

static SERVER: Mutex<Option<Server>> = Mutex::new(None);
static DOWNLOADING: AtomicBool = AtomicBool::new(false);

fn dir() -> PathBuf {
    config::state_dir().join("voz")
}

fn ready_files() -> bool {
    FILES.iter().all(|f| dir().join(f.0).metadata().is_ok_and(|m| m.len() == f.3))
}

pub fn status() -> Value {
    json!({
        "program": config::which("whisper-server").is_some(),
        "model": ready_files(),
        "downloading": DOWNLOADING.load(Ordering::Relaxed),
        "size": FILES.iter().map(|f| f.3).sum::<u64>(),
        "install": install_hint(),
    })
}

fn install_hint() -> Option<&'static str> {
    [("pacman", "sudo pacman -S whisper-cpp ggml-vulkan"), ("dnf", "sudo dnf install whisper-cpp"), ("brew", "brew install whisper-cpp")]
        .into_iter()
        .find(|(b, _)| config::which(b).is_some())
        .map(|(_, c)| c)
}

/// Descarga lo que falte en segundo plano; el avance llega por el evento «voice».
pub fn download(app: &Arc<App>) {
    if DOWNLOADING.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let r = fetch_all(&app);
        DOWNLOADING.store(false, Ordering::SeqCst);
        app.emit(json!({"t": "voice", "done": r.is_ok(), "error": r.err().map(|e| e.to_string())}));
    });
}

fn fetch_all(app: &App) -> Result<()> {
    std::fs::create_dir_all(dir())?;
    let total: u64 = FILES.iter().map(|f| f.3).sum();
    let mut before = 0;
    for (name, repo, sha, size) in FILES {
        let (path, tmp) = (dir().join(name), dir().join(format!("{name}.part")));
        if path.metadata().is_ok_and(|m| m.len() == size) {
            before += size;
            continue;
        }
        let mut res = ureq::get(&format!("{HF}/{repo}/resolve/main/{name}")).call().map_err(|e| anyhow!("no se pudo descargar: {e}"))?;
        let mut body = res.body_mut().as_reader();
        let mut out = std::fs::File::create(&tmp)?;
        let (mut buf, mut got, mut said) = (vec![0u8; 1 << 16], 0u64, Instant::now());
        loop {
            let n = body.read(&mut buf)?;
            if n == 0 {
                break;
            }
            got += n as u64;
            if got > size {
                break;
            }
            out.write_all(&buf[..n])?;
            if said.elapsed() > Duration::from_millis(400) {
                said = Instant::now();
                app.emit(json!({"t": "voice", "progress": (before + got) as f64 / total as f64}));
            }
        }
        out.sync_all()?;
        let sum = Command::new("sha256sum").arg(&tmp).output()?;
        if !String::from_utf8_lossy(&sum.stdout).trim_start_matches('\\').starts_with(sha) {
            let _ = std::fs::remove_file(&tmp);
            bail!("la descarga llegó incompleta o alterada; inténtalo otra vez");
        }
        std::fs::rename(&tmp, &path)?;
        before += size;
    }
    Ok(())
}

fn launch(gpu: bool) -> Result<Server> {
    let bin = config::which("whisper-server").ok_or_else(|| anyhow!("falta el programa whisper-cpp"))?;
    let port = std::net::TcpListener::bind(("127.0.0.1", 0))?.local_addr()?.port();
    let path = format!("/{}", uuid::Uuid::new_v4().simple());
    let threads = std::thread::available_parallelism().map(|n| (n.get() / 2).clamp(2, 8)).unwrap_or(4);
    let mut cmd = Command::new(bin);
    cmd.args(["--host", "127.0.0.1", "--port", &port.to_string(), "--request-path", &path, "-t", &threads.to_string()])
        .args(["--vad", "-sns", "-nt", "-l", "auto", "-vm"])
        .arg(dir().join(FILES[0].0))
        .arg("-m")
        .arg(dir().join(FILES[1].0))
        .current_dir(dir())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if !gpu {
        cmd.arg("-ng");
    }
    let mut s = Server { child: cmd.spawn()?, url: format!("http://127.0.0.1:{port}{path}"), used: Instant::now() };
    let t0 = Instant::now();
    loop {
        if s.child.try_wait()?.is_some() {
            bail!("whisper-cpp se cerró al arrancar");
        }
        if ureq::get(&format!("{}/health", s.url)).call().is_ok() {
            return Ok(s);
        }
        if t0.elapsed() > Duration::from_secs(40) {
            let _ = s.child.kill();
            let _ = s.child.wait();
            bail!("whisper-cpp no respondió");
        }
        std::thread::sleep(Duration::from_millis(60));
    }
}

/// Deja el transcriptor listo y devuelve su dirección.
fn ensure() -> Result<String> {
    let mut g = SERVER.lock().unwrap();
    if let Some(s) = g.as_mut() {
        if s.child.try_wait()?.is_none() {
            s.used = Instant::now();
            return Ok(s.url.clone());
        }
        *g = None;
    }
    if !ready_files() {
        bail!("falta descargar el modelo de voz");
    }
    // sin gráfica utilizable (o con su memoria llena) se usa el procesador
    let s = launch(true).or_else(|_| launch(false))?;
    let url = s.url.clone();
    *g = Some(s);
    drop(g);
    // la primera transcripción prepara la gráfica y tarda más: que no la note el usuario
    let _ = request(&url, &silence(1), "es", false);
    Ok(url)
}

/// Al pulsar el micrófono: va cargando mientras el usuario habla.
pub fn start() -> Result<()> {
    ensure().map(|_| ())
}

fn silence(secs: usize) -> Vec<u8> {
    let n = (16000 * 2 * secs) as u32;
    let mut w = Vec::with_capacity(44 + n as usize);
    w.extend(b"RIFF");
    w.extend((36 + n).to_le_bytes());
    w.extend(b"WAVEfmt ");
    w.extend(16u32.to_le_bytes());
    for x in [1u16, 1] {
        w.extend(x.to_le_bytes());
    }
    for x in [16000u32, 32000] {
        w.extend(x.to_le_bytes());
    }
    for x in [2u16, 16] {
        w.extend(x.to_le_bytes());
    }
    w.extend(b"data");
    w.extend(n.to_le_bytes());
    w.resize(44 + n as usize, 0);
    w
}

/// `vad`: descarta los silencios antes de transcribir (sin eso el modelo se inventa frases).
fn request(url: &str, wav: &[u8], lang: &str, vad: bool) -> Result<String> {
    let b = format!("orq{}", uuid::Uuid::new_v4().simple());
    let mut body = Vec::with_capacity(wav.len() + 1024);
    for (k, v) in [("response_format", "json"), ("temperature", "0.0"), ("language", lang), ("prompt", HINT), ("vad", if vad { "true" } else { "false" })] {
        body.extend(format!("--{b}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n").into_bytes());
    }
    body.extend(format!("--{b}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.wav\"\r\nContent-Type: audio/wav\r\n\r\n").into_bytes());
    body.extend(wav);
    body.extend(format!("\r\n--{b}--\r\n").into_bytes());
    let mut r = ureq::post(&format!("{url}/inference"))
        .config()
        .timeout_global(Some(Duration::from_secs(180)))
        .build()
        .content_type(format!("multipart/form-data; boundary={b}"))
        .send(&body[..])
        .map_err(|e| anyhow!("no se pudo transcribir: {e}"))?;
    let v: Value = r.body_mut().read_json()?;
    if let Some(e) = v["error"].as_str() {
        bail!("no se pudo transcribir: {e}");
    }
    Ok(tidy(v["text"].as_str().unwrap_or("")))
}

/// Une las líneas de los segmentos y quita lo que no es habla («[Música]»).
fn tidy(t: &str) -> String {
    let mut out: Vec<&str> = vec![];
    for l in t.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if (l.starts_with('[') && l.ends_with(']')) || (l.starts_with('(') && l.ends_with(')')) || l.contains("Amara.org") {
            continue;
        }
        out.push(l);
    }
    out.join(" ")
}

pub fn transcribe(b: &Value) -> Result<String> {
    let wav = base64::engine::general_purpose::STANDARD.decode(b["wav"].as_str().unwrap_or(""))?;
    if wav.len() < 44 || !wav.starts_with(b"RIFF") {
        bail!("audio no válido");
    }
    let lang = b["lang"].as_str().filter(|l| l.len() == 2 && l.bytes().all(|c| c.is_ascii_lowercase())).unwrap_or("auto");
    let url = ensure()?;
    let r = request(&url, &wav, lang, true);
    if let Some(s) = SERVER.lock().unwrap().as_mut() {
        s.used = Instant::now();
    }
    r
}

pub fn stop() {
    // si está arrancando no se espera: al salir, el proceso acaba con el servicio
    let Ok(mut g) = SERVER.try_lock() else { return };
    if let Some(mut s) = g.take() {
        let _ = s.child.kill();
        let _ = s.child.wait();
    }
}

/// Cierra el transcriptor tras un rato sin dictar.
pub async fn idle() {
    loop {
        tokio::time::sleep(Duration::from_secs(30)).await;
        let old = SERVER.try_lock().is_ok_and(|g| g.as_ref().is_some_and(|s| s.used.elapsed() > IDLE));
        if old {
            let _ = tokio::task::spawn_blocking(stop).await;
        }
    }
}

/// Para el diagnóstico completo.
pub fn test() -> Result<()> {
    request(&ensure()?, &silence(1), "es", false).map(|_| ())
}

pub fn available() -> (bool, bool) {
    (config::which("whisper-server").is_some(), ready_files())
}

#[cfg(test)]
mod tests {
    #[test]
    fn limpia_el_texto() {
        assert_eq!(super::tidy(" Hola, quiero\n que revises esto.\n [Música]\n"), "Hola, quiero que revises esto.");
        assert_eq!(super::tidy("Subtítulos realizados por la comunidad de Amara.org"), "");
        assert_eq!(super::silence(1).len(), 32044);
    }
}
