//! Dictado: transcribe en este equipo con whisper.cpp (`whisper-server`). El programa se arranca al empezar a dictar,
//! escucha solo en 127.0.0.1 bajo una ruta secreta y se cierra tras un rato sin uso (libera la memoria de la gráfica).
//! Lo usan la propia interfaz y otras apps (API local, `/v1/voice`).
use crate::app::App;
use crate::config;
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const HF: &str = "https://huggingface.co";
/// (archivo, dirección, sha256, tamaño)
const FILES: [(&str, &str, &str, u64); 2] = [
    ("ggml-silero-v6.2.0.bin", "ggml-org/whisper-vad", "2aa269b785eeb53a82983a20501ddf7c1d9c48e33ab63a41391ac6c9f7fb6987", 885_098),
    ("ggml-large-v3-turbo-q5_0.bin", "ggerganov/whisper.cpp", "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2", 574_041_195),
];
/// Duración máxima de una grabación.
const MAX_SECS: usize = 15 * 60;
const RATE: usize = 16_000;
/// Contenedores que se aceptan. Es una lista cerrada: otros (listas de reproducción…) podrían hacer que ffmpeg abra más archivos.
const DEMUXERS: &str = "matroska,webm,mov,mp4,m4a,3gp,3g2,mj2,ogg,wav,mp3,aac,flac,caf";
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
/// Transcripciones en curso: mientras haya alguna no se cierra el transcriptor.
static BUSY: AtomicUsize = AtomicUsize::new(0);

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

/// Estado para otras apps: `ready` dice si ya se puede transcribir.
pub fn info() -> Value {
    let mut v = status();
    v["ready"] = json!(v["program"] == true && v["model"] == true);
    v["maxSeconds"] = json!(MAX_SECS);
    v["formats"] = if config::which("ffmpeg").is_some() { json!(["webm", "mp4", "ogg", "wav", "mp3", "aac", "flac"]) } else { json!(["wav"]) };
    v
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

/// WAV mono de 16 bits y 16 kHz.
fn wav(pcm: &[u8]) -> Vec<u8> {
    let n = pcm.len() as u32;
    let mut w = Vec::with_capacity(44 + pcm.len());
    w.extend(b"RIFF");
    w.extend((36 + n).to_le_bytes());
    w.extend(b"WAVEfmt ");
    w.extend(16u32.to_le_bytes());
    for x in [1u16, 1] {
        w.extend(x.to_le_bytes());
    }
    for x in [RATE as u32, RATE as u32 * 2] {
        w.extend(x.to_le_bytes());
    }
    for x in [2u16, 16] {
        w.extend(x.to_le_bytes());
    }
    w.extend(b"data");
    w.extend(n.to_le_bytes());
    w.extend(pcm);
    w
}

fn silence(secs: usize) -> Vec<u8> {
    wav(&vec![0; RATE * 2 * secs])
}

/// ¿Es ya un WAV como los que produce `wav`? (el de la interfaz de Orquesta)
fn plain_wav(a: &[u8]) -> bool {
    a.len() >= 44 && a[..4] == *b"RIFF" && a[8..36] == silence(0)[8..36] && a[36..40] == *b"data"
}

/// Pasa a WAV lo que graba un navegador (webm/opus, mp4/aac…). El audio solo está en memoria (tmpfs), nunca en el disco.
fn convert(audio: &[u8]) -> Result<Vec<u8>> {
    struct Tmp(PathBuf);
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let bin = config::which("ffmpeg").ok_or_else(|| anyhow!("falta ffmpeg para leer este formato de audio"))?;
    // el mp4 de Safari puede llevar el índice al final: ffmpeg necesita un archivo, no una tubería
    let tmp = Tmp(crate::api::socket_path().with_file_name(format!("voz-{}", uuid::Uuid::new_v4().simple())));
    {
        use std::os::unix::fs::OpenOptionsExt;
        std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp.0)?.write_all(audio)?;
    }
    let out = Command::new("timeout")
        .args(["-k", "2", "60"])
        .arg(bin)
        .args(["-nostdin", "-v", "error", "-protocol_whitelist", "file,pipe", "-format_whitelist", DEMUXERS, "-i"])
        .arg(format!("file:{}", tmp.0.display()))
        .args(["-map", "0:a:0", "-t", &(MAX_SECS + 1).to_string(), "-ac", "1", "-ar", &RATE.to_string(), "-f", "s16le", "pipe:1"])
        .stdin(Stdio::null())
        .output()?;
    // una grabación cortada a medias da error al final, pero lo anterior sirve
    if out.stdout.is_empty() {
        bail!("audio no válido o en un formato que no se reconoce");
    }
    Ok(wav(&out.stdout))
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

/// Parte el audio (PCM) en tramos de 12 a 28 s por los momentos más silenciosos. Con audios de más de 30 s seguidos, el
/// modelo se salta frases o entra en bucle: un 20 % de palabras mal frente a un 1 % por tramos (2 min de voz sintética).
fn pieces(pcm: &[u8]) -> Vec<&[u8]> {
    const STEP: usize = RATE / 10; // muestras en 0,1 s
    let level: Vec<f64> = pcm
        .chunks(STEP * 2)
        .map(|c| c.as_chunks::<2>().0.iter().map(|s| (i16::from_le_bytes(*s) as f64).powi(2)).sum::<f64>() / STEP as f64)
        .collect();
    let (mut out, mut from) = (vec![], 0);
    while level.len() - from > 280 {
        let near = |i: usize| level[i - 2..i + 3].iter().sum::<f64>(); // medio segundo alrededor: pausas entre frases
        let cut = (from + 120..from + 278).rev().min_by(|a, b| near(*a).total_cmp(&near(*b))).unwrap_or(from + 200);
        out.push(&pcm[from * STEP * 2..cut * STEP * 2]);
        from = cut;
    }
    out.push(&pcm[from * STEP * 2..]);
    out
}

fn by_pieces(audio: &[u8], lang: &str) -> Result<String> {
    let url = ensure()?;
    let mut out: Vec<String> = vec![];
    for p in pieces(&audio[44..]) {
        out.push(request(&url, &wav(p), lang, true)?);
    }
    out.retain(|t| !t.is_empty());
    Ok(out.join(" "))
}

/// Transcribe una grabación en cualquiera de los formatos aceptados. Devuelve el texto y los segundos de audio.
pub fn transcribe(audio: &[u8], lang: &str) -> Result<(String, f64)> {
    let converted = if plain_wav(audio) { None } else { Some(convert(audio)?) };
    let audio = converted.as_deref().unwrap_or(audio);
    let secs = (audio.len() - 44) as f64 / (RATE * 2) as f64;
    if secs > MAX_SECS as f64 {
        bail!("la grabación dura más de {} minutos", MAX_SECS / 60);
    }
    let lang = if lang.len() == 2 && lang.bytes().all(|c| c.is_ascii_lowercase()) { lang } else { "auto" };
    BUSY.fetch_add(1, Ordering::SeqCst);
    let r = by_pieces(audio, lang);
    BUSY.fetch_sub(1, Ordering::SeqCst);
    if let Some(s) = SERVER.lock().unwrap().as_mut() {
        s.used = Instant::now();
    }
    Ok((r?, secs))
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
        let old = BUSY.load(Ordering::SeqCst) == 0 && SERVER.try_lock().is_ok_and(|g| g.as_ref().is_some_and(|s| s.used.elapsed() > IDLE));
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

    #[test]
    fn corta_en_las_pausas() {
        // 60 s de ruido con pausas en 20-20,6 s y 41-41,6 s
        let pcm: Vec<u8> = (0..60 * super::RATE)
            .flat_map(|i| {
                let t = i as f64 / super::RATE as f64;
                let quiet = (20.0..20.6).contains(&t) || (41.0..41.6).contains(&t);
                (if quiet { 0i16 } else if i % 2 == 0 { 5000 } else { -5000 }).to_le_bytes()
            })
            .collect();
        let p = super::pieces(&pcm);
        let ends: Vec<f64> = p.iter().scan(0, |a, x| { *a += x.len(); Some(*a as f64 / 32000.0) }).collect();
        assert!(ends.len() == 3 && (20.0..20.7).contains(&ends[0]) && (41.0..41.7).contains(&ends[1]), "{ends:?}");
        assert_eq!(p.concat(), pcm);
        assert_eq!(super::pieces(&pcm[..32000 * 25]).len(), 1);
        assert_eq!(super::pieces(&[]).len(), 1);
    }

    #[test]
    fn distingue_el_wav_propio() {
        let w = super::silence(1);
        assert!(super::plain_wav(&w));
        let mut stereo = w.clone();
        stereo[22] = 2;
        assert!(!super::plain_wav(&stereo) && !super::plain_wav(b"RIFF") && !super::plain_wav(&[0x1a, 0x45, 0xdf, 0xa3]));
    }
}
