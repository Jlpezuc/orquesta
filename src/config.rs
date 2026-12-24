use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

#[derive(Clone, Serialize, Deserialize, Default, Debug)]
#[serde(default)]
pub struct Account {
    pub id: String,
    /// "claude" (por defecto), "opencode" (ChatGPT, DeepSeek, modelos gratis, locales… vía opencode)
    /// o "codex" (Codex de OpenAI con una cuenta ChatGPT; `config_dir` es su CODEX_HOME).
    pub kind: String,
    pub label: String,
    pub color: String,
    /// Archivo con un token de `claude setup-token` (CLAUDE_CODE_OAUTH_TOKEN).
    pub token_file: Option<String>,
    /// Carpeta de configuración propia (CLAUDE_CONFIG_DIR). Sin token ni carpeta = login de ~/.claude.
    pub config_dir: Option<String>,
    pub email: Option<String>,
    pub plan: Option<String>,
    pub org_id: Option<String>,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Defaults {
    pub model: String,
    pub effort: String,
    pub permission_mode: String,
}

impl Default for Defaults {
    fn default() -> Self {
        Defaults { model: "opus".into(), effort: "high".into(), permission_mode: "acceptEdits".into() }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Config {
    pub port: u16,
    pub claude_bin: String,
    pub opencode_bin: String,
    pub codex_bin: String,
    pub codex_acp_bin: String,
    pub default_account: Option<String>,
    pub accounts: Vec<Account>,
    pub favorites: Vec<String>,
    pub defaults: Defaults,
    /// Servidores MCP que Orquesta da a las sesiones (de cualquier cuenta y motor).
    pub mcp_servers: Vec<McpServer>,
    /// Prompts guardados para reutilizar.
    pub prompts: Vec<SavedPrompt>,
    /// Tareas programadas: crean una sesión y le dan una instrucción a la hora indicada.
    pub schedules: Vec<Schedule>,
    /// Acceso desde otras apps del usuario (Puente…) por la API local.
    pub remote: Remote,
    /// Correo y WhatsApp (panel Mensajes).
    pub inbox: crate::inbox::Settings,
    /// Cómo preparar los worktrees de cada repositorio (por ruta). Ver `setup.rs`.
    pub projects: std::collections::BTreeMap<String, Project>,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
#[serde(default)]
pub struct Project {
    /// Patrones (como en .gitignore) de los archivos ignorados que se copian. None = los habituales.
    pub copy: Option<String>,
    /// Comando que se ejecuta en el worktree recién creado.
    pub setup: String,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Remote {
    pub enabled: bool,
    /// Permitir activar y desbloquear sudo desde ahí.
    pub sudo: bool,
}

impl Default for Remote {
    fn default() -> Self {
        Remote { enabled: true, sudo: false }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
#[serde(default)]
pub struct McpServer {
    pub name: String,
    /// stdio: comando y argumentos. http: url (y cabeceras).
    pub command: String,
    pub args: Vec<String>,
    pub env: std::collections::BTreeMap<String, String>,
    pub url: String,
    pub headers: std::collections::BTreeMap<String, String>,
    /// Activado en las sesiones nuevas si no se elige otra cosa.
    pub default_on: bool,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
#[serde(default)]
pub struct SavedPrompt {
    pub name: String,
    pub text: String,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
#[serde(default)]
pub struct Schedule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub account: String,
    pub cwd: String,
    pub prompt: String,
    pub model: String,
    pub effort: String,
    pub permission_mode: String,
    pub worktree: bool,
    /// Conversación de «Mensajes» (correo y WhatsApp) en vez de una de trabajo.
    pub inbox: bool,
    /// "daily" | "weekdays" | "hourly" | "interval"
    pub when: String,
    /// "HH:MM" para daily/weekdays; minuto ("MM") para hourly.
    pub time: String,
    /// Minutos entre ejecuciones para "interval".
    pub every: u64,
    pub last_run: u64,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            port: 8787,
            claude_bin: "~/.local/bin/claude".into(),
            opencode_bin: "opencode".into(),
            codex_bin: "codex".into(),
            codex_acp_bin: "codex-acp".into(),
            default_account: None,
            accounts: vec![],
            favorites: vec![],
            defaults: Defaults::default(),
            mcp_servers: vec![],
            prompts: vec![],
            schedules: vec![],
            remote: Remote::default(),
            inbox: Default::default(),
            projects: Default::default(),
        }
    }
}

pub fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"))
}

pub fn expand(p: &str) -> PathBuf {
    if p == "~" {
        home()
    } else if let Some(rest) = p.strip_prefix("~/") {
        home().join(rest)
    } else {
        PathBuf::from(p)
    }
}

/// Carpeta de configuración (ORQUESTA_CONFIG_DIR la cambia: útil para pruebas aisladas).
pub fn config_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("ORQUESTA_CONFIG_DIR") {
        return PathBuf::from(d);
    }
    dirs::config_dir().unwrap_or_else(|| home().join(".config")).join("orquesta")
}

/// Estado (sesiones, uso, helpers, datos de la ventana). ORQUESTA_STATE_DIR la cambia.
pub fn state_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("ORQUESTA_STATE_DIR") {
        return PathBuf::from(d);
    }
    dirs::state_dir().unwrap_or_else(|| home().join(".local/state")).join("orquesta")
}

pub fn tokens_dir() -> PathBuf {
    config_dir().join("tokens")
}

fn config_path() -> PathBuf {
    config_dir().join("config.json")
}

pub fn write_private(path: &Path, data: &str) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, data)?;
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

impl Config {
    pub fn load() -> Result<Config> {
        let path = config_path();
        if path.exists() {
            let txt = std::fs::read_to_string(&path)?;
            let mut cfg: Config = serde_json::from_str(&txt).context("config.json inválido")?;
            if cfg.ensure_opencode() {
                cfg.save()?;
            }
            return Ok(cfg);
        }
        let mut cfg = Config::default();
        import_puente(&mut cfg);
        if cfg.accounts.is_empty() {
            cfg.accounts.push(Account {
                id: "principal".into(),
                label: "Principal".into(),
                color: "#7c6cf0".into(),
                ..Default::default()
            });
        }
        cfg.default_account = cfg.accounts.first().map(|a| a.id.clone());
        cfg.ensure_opencode();
        cfg.save()?;
        Ok(cfg)
    }

    /// Si opencode está instalado y no hay una cuenta OpenCode, la agrega.
    fn ensure_opencode(&mut self) -> bool {
        if self.accounts.iter().any(|a| a.is_opencode()) || which(&self.opencode_bin).is_none() {
            return false;
        }
        self.accounts.push(Account {
            id: "opencode".into(),
            kind: "opencode".into(),
            label: "OpenCode".into(),
            color: "#30b0c7".into(),
            ..Default::default()
        });
        true
    }

    pub fn opencode(&self) -> PathBuf {
        which(&self.opencode_bin).unwrap_or_else(|| expand(&self.opencode_bin))
    }

    pub fn codex_acp(&self) -> Option<PathBuf> {
        which(&self.codex_acp_bin).or_else(|| which(&format!("~/.local/bin/{}", self.codex_acp_bin)))
    }

    pub fn codex(&self) -> Option<PathBuf> {
        which(&self.codex_bin).or_else(|| which(&format!("~/.local/bin/{}", self.codex_bin)))
    }

    pub fn save(&self) -> Result<()> {
        write_private(&config_path(), &serde_json::to_string_pretty(self)?)
    }

    pub fn account(&self, id: &str) -> Option<&Account> {
        self.accounts.iter().find(|a| a.id == id)
    }

    pub fn bin(&self) -> PathBuf {
        expand(&self.claude_bin)
    }
}

/// Primera ejecución: si existe la configuración de Puente, reutiliza sus cuentas.
fn import_puente(cfg: &mut Config) {
    let path = home().join("Proyectos/puente/config.json");
    let Ok(txt) = std::fs::read_to_string(path) else { return };
    let Ok(v) = serde_json::from_str::<Value>(&txt) else { return };
    let Some(accs) = v.pointer("/claude/accounts").and_then(|a| a.as_array()) else { return };
    for a in accs {
        let s = |k: &str| a.get(k).and_then(|x| x.as_str()).map(String::from);
        cfg.accounts.push(Account {
            id: s("id").unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
            label: s("label").unwrap_or_else(|| "Cuenta".into()),
            color: s("color").unwrap_or_else(|| "#7c6cf0".into()),
            token_file: s("tokenFile"),
            email: s("email"),
            ..Default::default()
        });
    }
    if let Some(b) = v.pointer("/claude/bin").and_then(|x| x.as_str()) {
        cfg.claude_bin = b.into();
    }
}

pub fn which(bin: &str) -> Option<PathBuf> {
    let p = expand(bin);
    if p.is_absolute() {
        return p.is_file().then_some(p);
    }
    std::env::var("PATH").ok()?.split(':').map(|d| PathBuf::from(d).join(bin)).find(|c| c.is_file())
}

impl Account {
    pub fn is_opencode(&self) -> bool {
        self.kind == "opencode"
    }

    pub fn is_codex(&self) -> bool {
        self.kind == "codex"
    }

    /// Cuentas manejadas por Agent Client Protocol (opencode, codex).
    pub fn is_acp(&self) -> bool {
        self.is_opencode() || self.is_codex()
    }

    pub fn codex_home(&self) -> PathBuf {
        expand(self.config_dir.as_deref().unwrap_or("~/.codex"))
    }

    pub fn projects_root(&self) -> PathBuf {
        match &self.config_dir {
            Some(d) => expand(d).join("projects"),
            None => home().join(".claude/projects"),
        }
    }

    pub fn auth_kind(&self) -> &'static str {
        if self.is_opencode() {
            "opencode"
        } else if self.is_codex() {
            "codex"
        } else if self.token_file.is_some() {
            "token"
        } else if self.config_dir.is_some() {
            "carpeta"
        } else {
            "login"
        }
    }

    /// Variables que se quitan siempre del entorno de `claude` (las hereda Orquesta si corre dentro de otra sesión).
    pub const CLEAR_ENV: &'static [&'static str] = &[
        "CLAUDECODE",
        "CLAUDE_CODE_ENTRYPOINT",
        "CLAUDE_CODE_OAUTH_TOKEN",
        "CLAUDE_CONFIG_DIR",
        "CLAUDE_CODE_SSE_PORT",
        "ANTHROPIC_API_KEY",
    ];

    /// Variables que identifican a esta cuenta ante `claude` (token o carpeta de configuración).
    pub fn env_vars(&self) -> Result<Vec<(String, String)>> {
        let mut v = vec![];
        if let Some(f) = &self.token_file {
            let tok = std::fs::read_to_string(expand(f))
                .with_context(|| format!("no se pudo leer el token de la cuenta {}", self.label))?;
            v.push(("CLAUDE_CODE_OAUTH_TOKEN".into(), tok.trim().to_string()));
        }
        if let Some(d) = &self.config_dir {
            v.push(("CLAUDE_CONFIG_DIR".into(), expand(d).to_string_lossy().to_string()));
        }
        Ok(v)
    }

    /// Prepara el entorno del proceso `claude` para esta cuenta.
    pub fn apply_env(&self, cmd: &mut tokio::process::Command) -> Result<()> {
        for k in Self::CLEAR_ENV {
            cmd.env_remove(k);
        }
        cmd.envs(self.env_vars()?);
        Ok(())
    }
}
