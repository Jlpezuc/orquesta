# Orquesta: notas de desarrollo

Información técnica para quien quiera compilar, probar o modificar Orquesta. Para ver qué hace y cómo se usa, mira el
[README](../README.md); para el contrato de la API local, [API.md](../API.md).

## Compilar e instalar

```bash
./instalar.sh          # compila en release, copia a ~/.local/bin y crea el lanzador «Orquesta» con su ícono
orquesta               # abre la ventana
orquesta --server      # solo el núcleo; imprime la URL de la interfaz
systemctl --user start|stop|status orquesta   # el núcleo como servicio (lo arranca también la ventana)
```

En **Windows**: `powershell -ExecutionPolicy Bypass -File .\instalar.ps1` (Rust, Node 20+ y Git) compila, empaqueta con
`node packaging/windows/build.mjs` (electron-builder: instalador NSIS por usuario + `.zip` portable en
`packaging/windows/stage/dist`) y lanza el instalador. Sin instalarlo: `cargo build --release` y
`target\release\orquesta.exe` (núcleo; busca la ventana en `..\Orquesta.exe` o en `ORQUESTA_ELECTRON`).

`instalar.sh` también instala `orquesta.service` como servicio de usuario y lo deja activado para que arranque al encender
el equipo. Requiere Electron del sistema (`electron`, `electron43`…; o la ruta en `ORQUESTA_ELECTRON`).

## Archivos que usa

(En Windows: configuración en `%APPDATA%\orquesta`, estado en `%LOCALAPPDATA%\orquesta`, más `core.log` con la salida del núcleo.)

- `~/.config/orquesta/config.json` — cuentas, valores por defecto, favoritos, servidores MCP, prompts y tareas programadas.
- `~/.config/orquesta/tokens/<cuenta>` — tokens (0600).
- `~/.config/orquesta/api-token` — token de la API local (0600).
- `~/.local/state/orquesta/` — metadatos de sesiones, último uso e historial de uso, puntos de restauración, helpers de
  sudo, títulos automáticos (`titles.json`) y worktrees (`worktrees/`).

## Arquitectura

- `app.rs` núcleo: procesos `claude -p --input-format stream-json --output-format stream-json` por sesión, protocolo de
  control (permisos, `set_model`, `set_permission_mode`, `interrupt`), uso por cuenta, sudo.
- `acp.rs` motor OpenCode (JSON-RPC por stdio), traduce `session/update` al formato de eventos de Claude.
- `history.rs` lectura de `~/.claude/projects`.
- `web.rs` servidor interno en 127.0.0.1 (el mismo puerto de la última vez si está libre): interfaz, helper de sudo y MCP
  del jefe. Comprueba la cabecera `Host`; el MCP exige un secreto por ejecución y la interfaz una cookie que la ventana
  obtiene con un token de un solo uso en la URL inicial (el WebSocket además comprueba `Origin`).
- `ui.rs` API de la interfaz: archivos de `web/` (incrustados en el binario), `/ui/rpc/<método>` (JSON) y `/ui/ws` (eventos).
- `web/` interfaz (HTML/CSS/JS sin dependencias): `app.js` vista y lógica, `md.js` markdown seguro (sin HTML crudo).
- `electron/` proceso de la ventana (`main.js`) y puente mínimo (`preload.js`: diálogo de carpetas, portapapeles,
  notificaciones, zoom). Se copian a `~/.local/state/orquesta/electron/` al arrancar.
- `api.rs` API local para otras apps (Puente): HTTP por socket Unix (Linux) o canal con nombre (Windows) con token. Contrato en
  [API.md](../API.md).
- `platform/` **todo lo específico de cada sistema** (`unix.rs`, `windows.rs`; `mod.rs` lo común): permisos de archivos,
  señales y pid, abrir archivos/carpetas/terminales/editor, papelera, captura, avisos, arranque del núcleo, arranque con el
  sistema, listener de la API y los helpers de sudo. El resto del código no usa `libc` ni `cfg(unix)`; si algo nuevo depende del
  sistema, va ahí. Las rutas que salen hacia la interfaz pasan por `platform::slash` (siempre `/`).
- `window.rs` busca y lanza Electron: el del sistema en Linux, el empaquetado (`Orquesta.exe`) en Windows.
- Linux: el núcleo corre como servicio de usuario (`orquesta.service`, arranca al encender): cerrar la ventana no lo detiene,
  solo «Salir de Orquesta». Windows: no hay servicio; la ventana lanza `orquesta-core --background` como proceso independiente
  (`CREATE_NO_WINDOW`, salida en `core.log`), que se cierra con ella salvo que queden sesiones en segundo plano; con
  *Inicio con Windows* (clave `HKCU\…\Run`) arranca `--service` al iniciar sesión. En el instalador la ventana (`Orquesta.exe`)
  es el punto de entrada: su `main.js` ejecuta `orquesta-core ensure-core` (arranca o encuentra el núcleo e imprime la URL).
  Las conversaciones quedan en disco.

## Pruebas y desarrollo

**Pruebas automáticas** (sin credenciales ni modelos; las mismas en Linux y Windows, ver `.github/workflows/ci.yml`):

```bash
cargo build --release && cargo build --release --example fake_claude   # núcleo + un `claude` de mentira (examples/fake_claude.rs)
node --test tests/e2e/core.test.mjs      # núcleo y API local: conversaciones, permisos, historial, git/worktrees, terminal (PTY), UI web
ORQUESTA_WINDOW_LINUX=1 DISPLAY=:99 node --test tests/e2e/window.test.mjs   # la ventana de verdad (Xvfb + Electron); captura en $E2E_SHOTS
```

En Linux las pruebas usan una carpeta personal (`HOME`) temporal. En Windows el perfil no se puede aislar con variables, así que
`core.test.mjs` solo corre con `CI=1` (escribe en `%USERPROFILE%\.claude`). `ORQUESTA_NO_NOTIFY=1` apaga los avisos del escritorio.
En CI de Windows además se empaqueta el instalador, se instala en silencio, se comprueba el acceso directo del menú Inicio,
se abre `Orquesta.exe` instalado con el puerto de depuración de Chromium (captura de la ventana como artefacto), se cierra y se
desinstala. Con una etiqueta `v*` el instalador se adjunta a un release.

Pruebas aisladas: `ORQUESTA_CONFIG_DIR` y `ORQUESTA_STATE_DIR` cambian las carpetas de configuración y estado (otra
instancia independiente, sin tocar la tuya); con `DISPLAY` de un Xvfb la ventana no aparece en el escritorio.

Desarrollo: `ORQUESTA_WEB=$PWD/web` sirve la interfaz desde el disco (Ctrl+R recarga sin compilar), `ORQUESTA_DEV=1`
habilita las herramientas de desarrollo (Ctrl+Shift+I) y `ORQUESTA_ELECTRON_ARGS` pasa opciones extra a Electron
(p. ej. `--remote-debugging-port=9333` para pruebas automáticas).

Las capturas de `docs/capturas/` se hicieron así: una instancia aislada (`HOME`, `XDG_*`, `ORQUESTA_CONFIG_DIR` y
`ORQUESTA_STATE_DIR` en una carpeta temporal) con cuentas y conversaciones inventadas, un `claude` de mentira para que no
se gaste cuota, Electron dentro de un Xvfb y las imágenes tomadas por el protocolo de depuración de Chromium
(`Page.captureScreenshot`). El logo sale de `orquesta icon docs/logo.png 256`.

## Detalles de funcionamiento

- **Cuentas**: cada cuenta de Claude usa un token de `claude setup-token` (dura un año), su propia carpeta
  `CLAUDE_CONFIG_DIR` o el login actual de `~/.claude`. Las de Codex tienen su propio `CODEX_HOME`. Se necesita `codex` y
  el adaptador ACP `codex-acp` (`npm install -g --prefix ~/.local @openai/codex @zed-industries/codex-acp`; la tarjeta de la
  cuenta ofrece instalarlo).
- **OpenCode** se controla con el Agent Client Protocol (`opencode acp`): streaming, herramientas, permisos, cambio de
  modelo y modo (build/plan) en vivo e historial de sus conversaciones. Los proveedores se conectan con `opencode auth
  login <proveedor>` en una terminal (ChatGPT/OpenAI, DeepSeek, OpenRouter, Groq, Gemini, Mistral, xAI).
- **Jefe**: la sesión recibe un servidor MCP (`orquesta mcp`) con `list_accounts`, `start_session`, `send_message`,
  `wait_session`, `read_session`, `list_sessions`, `interrupt_session`, `stop_session` y `delete_sessions` (solo las que
  creó y que no estén trabajando). `start_session` acepta `worktree: true`. Las sesiones hijas no aparecen en el historial
  ni en «Abiertas», solo en el panel de tareas del jefe, y los permisos que pidan los aprueba el usuario en la interfaz.
- **Eliminar conversaciones**: las de Claude van a la papelera; las de OpenCode/Codex se borran con su propio comando
  (definitivo). Si el archivo de una tarea se borra por fuera de Orquesta, deja de listarse.
- **Worktrees**: «Aislar en un worktree» crea rama y carpeta propias en `~/.local/state/orquesta/worktrees/`. Desde el panel
  de cambios se puede fusionar en el repositorio original o eliminar el worktree.
- **Puntos de restauración**: antes de cada mensaje se guarda una foto de los archivos (solo repos git; commits sueltos en
  `refs/orquesta/ckpt/*`, sin tocar la rama ni el índice). Restaurar guarda antes el estado actual para poder deshacer.
- **Imágenes** pegadas, arrastradas o adjuntas se reducen a 1568 px de lado. La captura de pantalla usa Spectacle o, si no
  está, `grim` + `slurp` o `gnome-screenshot`; en Windows la hace Electron (`ms-screenclip:` y espera la imagen en el portapapeles).
- **Terminales** (PTY): viven en el núcleo, así que siguen corriendo al cerrar la ventana. Usan xterm.js (MIT, en
  `web/vendor/`); el resaltado de sintaxis del visor es highlight.js (BSD-3, también en `web/vendor/`).
- **Servidores MCP**: se pasan a cada sesión en un archivo privado, no en la línea de comandos (donde `ps` mostraría las
  claves).
- **sudo** (solo Linux; en Windows está desactivado y la API responde 403): la contraseña se comprueba con `sudo -v` y queda solo en memoria. Las sesiones con «sudo» activado reciben
  `SUDO_ASKPASS` (un helper que se la pide a Orquesta con un token propio de la sesión) y un `sudo` envoltorio que añade
  `-A`. Si una sesión pide sudo y está bloqueado, Orquesta pide la contraseña en ese momento.
- **Títulos automáticos**: Haiku (sin herramientas, sin guardar nada; si la cuenta falla prueba otra) titula la primera
  conversación sin nombre. El nombre manual siempre tiene prioridad; con el nombre vacío vuelve el automático.
- **Tema**: los colores salen de las variables de `web/app.css`, cada una con sus dos valores: `light-dark(claro, oscuro)`.
- **Tareas programadas** (cada día, días laborables, cada hora o cada N minutos) necesitan que Orquesta esté abierta o en
  segundo plano.

## Windows: notas

- Claude Code en Windows guarda las conversaciones en `%USERPROFILE%\.claude\projects\<ruta con todo lo no alfanumérico cambiado por «-»>`
  (`C:\Users\ana\app` → `C--Users-ana-app`), la misma regla que `history::project_dir_name`.
- `claude`: se busca `~/.local/bin/claude.exe` (instalador nativo), el PATH y `%APPDATA%\npm`. Un `claude.cmd` de npm no acepta
  argumentos con saltos de línea (el prompt del sistema los lleva); si junto a él está `node_modules\@anthropic-ai\claude-code\bin\claude.exe`
  se usa ese. `opencode`/`codex` se resuelven con PATHEXT (`.exe`, `.cmd`…).
- Los programas externos se lanzan con `CREATE_NO_WINDOW` (`platform::NoWindow`) para que no parpadeen consolas.
- Los avisos sin ventana los muestra un Electron mínimo (`Orquesta.exe --orquesta-notify`, código de salida 12 = el usuario los pulsó).

## Límites

No ve los chats normales de claude.ai (solo las sesiones de Claude Code), ni Projects, artifacts, conectores de claude.ai o
funciones propias de la app de escritorio.
