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

`instalar.sh` también instala `orquesta.service` como servicio de usuario y lo deja activado para que arranque al encender
el equipo. Requiere Electron del sistema (`electron`, `electron43`…; o la ruta en `ORQUESTA_ELECTRON`).

## Archivos que usa

- `~/.config/orquesta/config.json` — cuentas, valores por defecto, favoritos, servidores MCP, prompts, tareas programadas y preparación
  de worktrees.
- `~/.config/orquesta/tokens/<cuenta>` — tokens (0600).
- `~/.config/orquesta/api-token` — token de la API local (0600).
- `~/.local/state/orquesta/` — metadatos de sesiones (`sessions.json`, incluido el origen de cada rama en `fork`), último
  uso e historial de uso, puntos de restauración, marcadores (`marks.json`), helpers de sudo, títulos automáticos
  (`titles.json`) y worktrees (`worktrees/`).

## Arquitectura

- `app.rs` núcleo: procesos `claude -p --input-format stream-json --output-format stream-json` por sesión, protocolo de
  control (permisos, `set_model`, `set_permission_mode`, `interrupt`), uso por cuenta, sudo.
- `acp.rs` motor OpenCode (JSON-RPC por stdio), traduce `session/update` al formato de eventos de Claude.
- `history.rs` lectura de `~/.claude/projects`.
- `branch.rs` ramas y marcadores de conversación (ver abajo).
- `web.rs` servidor interno en 127.0.0.1 (el mismo puerto de la última vez si está libre): interfaz, helper de sudo y MCP
  del jefe. Comprueba la cabecera `Host`; el MCP exige un secreto por ejecución y la interfaz una cookie que la ventana
  obtiene con un token de un solo uso en la URL inicial (el WebSocket además comprueba `Origin`).
- `ui.rs` API de la interfaz: archivos de `web/` (incrustados en el binario), `/ui/rpc/<método>` (JSON) y `/ui/ws` (eventos).
- `web/` interfaz (HTML/CSS/JS sin dependencias): `app.js` vista y lógica, `md.js` markdown seguro (sin HTML crudo).
- `electron/` proceso de la ventana (`main.js`) y puente mínimo (`preload.js`: diálogo de carpetas, portapapeles,
  notificaciones, zoom). Se copian a `~/.local/state/orquesta/electron/` al arrancar.
- `api.rs` API local para otras apps (Puente): HTTP por socket Unix con token. Contrato en [API.md](../API.md).
- El núcleo corre como servicio de usuario (`orquesta.service`, arranca al encender): cerrar la ventana no lo detiene, solo
  «Salir de Orquesta». Las conversaciones quedan en disco.

## Pruebas y desarrollo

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
  `wait_session`, `read_session`, `list_sessions`, `interrupt_session`, `stop_session`, `branch_session` (rama de una tarea
  suya desde un turno: `turn` 1 = el primero, -1 = el último; `mode` continue/edit; `prompt` y `worktree` opcionales; la rama
  queda también como tarea suya) y `delete_sessions` (solo las que creó y que no estén trabajando). `start_session` acepta `worktree: true`. Las sesiones hijas no aparecen en el historial
  ni en «Abiertas», solo en el panel de tareas del jefe, y los permisos que pidan los aprueba el usuario en la interfaz.
- **Sin ser jefe**, las sesiones de Claude tienen las mismas herramientas (`may_delegate`), pero `start_session` pasa por `approve_task`:
  pregunta al usuario con `ask_user` (una solicitud pendiente con `own: true`) en cualquier modo de permisos, y no admite sudo ni otro
  modo. «Permitir siempre» activa Jefe. Solo manejan las sesiones que crearon. Las tareas y las sesiones de OpenCode/Codex no las tienen.
  Cada sesión se identifica con su propio secreto (`mcp_token`), así que no puede actuar en nombre de otra.
- **Eliminar conversaciones**: las de Claude van a la papelera; las de OpenCode/Codex se borran con su propio comando
  (definitivo). Si el archivo de una tarea se borra por fuera de Orquesta, deja de listarse.
- **Worktrees**: «Aislar en un worktree» crea rama y carpeta propias en `~/.local/state/orquesta/worktrees/`. Desde el panel
  de cambios se puede fusionar en el repositorio original o eliminar el worktree.
- **Puntos de restauración**: antes de cada mensaje se guarda una foto de los archivos (solo repos git; commits sueltos en
  `refs/orquesta/ckpt/*`, sin tocar la rama ni el índice). Restaurar guarda antes el estado actual para poder deshacer.
- **Ramas de conversación** (`branch.rs`). Una rama es una conversación nueva (id nuevo) cuyo `.jsonl` es la **copia exacta
  del de la original tal como estaba en el punto elegido**: las mismas líneas y en el mismo orden hasta la última entrada de
  ese punto, con `sessionId` cambiado (solo ese campo, por reemplazo de texto: el resto de bytes no se toca) y sin metadatos
  de presentación (`custom-title`, `ai-title`, `agent-name`, `summary`, `last-prompt`, `bridge-session`, `pr-link`,
  `relocated`, `file-history-*`). Se escribe en la carpeta de proyectos de la cuenta de la conversación y la rama se reanuda
  con `--resume` como cualquier otra: el CLI reconstruye el contexto con su propio código, igual que lo habría hecho en ese
  momento (compactaciones anteriores y segmentos preservados incluidos). Los uuid de los mensajes heredados no cambian.
  - Punto de corte: «continuar desde aquí» conserva el turno entero del mensaje elegido (hasta justo antes del siguiente
    mensaje de una persona o de un `/compact`), así nunca queda una herramienta a medias; «editar y reenviar» corta justo
    antes del mensaje elegido (si es el primero, la rama empieza vacía). No se ramifica desde un turno que sigue en curso.
  - Por qué no `--resume <id> --fork-session --resume-session-at <uuid>` (CLI 2.1.332): funciona y es fiel si el punto es
    posterior a la última compactación, pero el CLI solo carga lo que hay después de ella: un punto anterior falla («No
    message found») o llega con el resumen de la compactación en vez del historial completo. Además el archivo de la rama
    solo se escribe al primer mensaje. La copia truncada es fiel en todos los casos (probado: datos dichos antes y después
    del punto, imágenes, herramientas, compactación antes y después).
  - Lo que sí es distinto, como en cualquier reanudación: el system prompt y el entorno (fecha, git status, CLAUDE.md,
    herramientas, MCP) se generan al reanudar, y el CLI puede añadir sus avisos de archivos modificados desde entonces. Si
    la rama trabaja en otra carpeta (worktree), Orquesta añade al system prompt que las rutas de la original corresponden
    ahora a la del worktree (el historial no se toca). En la práctica la caché de prompt suele reutilizarse (el prefijo es
    idéntico), pero no está garantizado: el primer turno de una rama puede costar más y tardar un poco más.
  - Archivos: con «devolver la carpeta» se restaura la foto guardada antes del siguiente mensaje del usuario (los puntos de
    restauración guardan ahora el uuid del mensaje; los anteriores se buscan por texto y hora, también en las conversaciones
    de origen). Con «worktree» se crea uno nuevo y se le aplica esa foto (o el estado actual si el punto es el último turno).
  - Persistencia: el origen va en `fork` de `sessions.json` (`from`, `at`, `anchor`, `mode`, `label`, `n`, `files`, `cwd`);
    los marcadores en `marks.json` (por conversación; en una rama se muestran también los del origen si su mensaje está en
    la copia). Borrar una rama no toca la original; al borrar una conversación sus ramas se borran o pasan a colgar del
    origen de la borrada. Un worktree compartido por una rama no se puede eliminar desde la otra.
  - OpenCode/Codex: desactivado (sus motores no permiten reanudar desde un punto exacto).
- **Imágenes** pegadas, arrastradas o adjuntas se reducen a 1568 px de lado. La captura de pantalla usa Spectacle o, si no
  está, `grim` + `slurp` o `gnome-screenshot`.
- **Terminales** (PTY): viven en el núcleo, así que siguen corriendo al cerrar la ventana. Usan xterm.js (MIT, en
  `web/vendor/`); el resaltado de sintaxis del visor es highlight.js (BSD-3, también en `web/vendor/`).
- **Servidores MCP**: se pasan a cada sesión en un archivo privado, no en la línea de comandos (donde `ps` mostraría las
  claves).
- **sudo**: la contraseña se comprueba con `sudo -v` y queda solo en memoria. Las sesiones con «sudo» activado reciben
  `SUDO_ASKPASS` (un helper que se la pide a Orquesta con un token propio de la sesión) y un `sudo` envoltorio que añade
  `-A`. Si una sesión pide sudo y está bloqueado, Orquesta pide la contraseña en ese momento.
- **Títulos automáticos**: Haiku (sin herramientas, sin guardar nada; si la cuenta falla prueba otra) titula la primera
  conversación sin nombre. El nombre manual siempre tiene prioridad; con el nombre vacío vuelve el automático.
- **Tema**: los colores salen de las variables de `web/app.css`, cada una con sus dos valores: `light-dark(claro, oscuro)`.
- **Tareas programadas** (cada día, días laborables, cada hora o cada N minutos) necesitan que Orquesta esté abierta o en
  segundo plano.

## Mensajes (`src/inbox.rs`, `src/bridge.rs`, `bridges/`)

- **Puentes**: cada programa expone un socket Unix privado junto a `api.sock` (`correo.sock`, `zapzap.sock`) con una línea JSON por
  petición, `{id, op, args}` → `{id, ok | error}`. Las operaciones son fijas; no hay ninguna que ejecute código arbitrario.
- **Correo**: extensión de Thunderbird (`bridges/thunderbird`, MV2) que abre por mensajería nativa el propio binario
  (`orquesta <…/orquesta_correo.json> <id>`), y este sirve el socket. La instalan `/etc/thunderbird/policies/policies.json` y
  `/usr/lib/mozilla/native-messaging-hosts/orquesta_correo.json` (`orquesta instalar-correo`, como root; `--quitar` lo deshace).
  El manifiesto no va en `~/.mozilla` porque crear esa carpeta puede cambiar dónde busca Firefox sus perfiles.
  **Al cambiar la extensión hay que subir `version`** en su `manifest.json`: el nombre del .xpi la lleva y así Thunderbird la actualiza.
- Las respuestas usan `compose.beginReply` (y no `messages.sendMessage`) porque es lo único que conserva el hilo (`In-Reply-To`).
  Si el envío falla, Thunderbird abre un diálogo: sin ventana nadie lo cierra, así que a los 60 s se cierra la instancia oculta.
- Las listas buscan por ventanas de tiempo, de lo reciente hacia atrás: un buzón real puede tener decenas de miles de mensajes.
- **WhatsApp**: `orquesta_zapzap.py` ejecuta ZapZap tal cual y añade el socket al entrar en el bucle de Qt; `wa.js` usa los módulos
  internos de WhatsApp Web (`window.require`). No son públicos: `status` devuelve en `missing` los que falten.
- Si el programa está cerrado se abre sin ventana, y se cierra tras 10 min sin uso. Los lanzadores del menú se reemplazan en
  `~/.local/share/applications` para que ZapZap abra con el puente y Thunderbird releve a la instancia oculta.
- **Bandeja** (`bandeja.json`): el envío lo hace el núcleo tras la aprobación, nunca el modelo. `unsure` = quizá salió.
- **Sesión `inbox`**: `harden()` y `cli_args()` quitan herramientas, MCP, sudo y jefe en cada arranque.
- `ORQUESTA_SYSROOT=<carpeta>` antepone una raíz a las rutas del sistema (pruebas).

## Cambios, revisión y pull requests

- **Preparación de worktrees** (`src/setup.rs`): configuración por repositorio en `projects` de `config.json`, nunca en el propio
  repo (clonar uno ajeno no debe ejecutar nada). La copia es inmediata: archivos ignorados por git que coinciden con los patrones
  (los tuyos, los de `.worktreeinclude` o `.env` y `.env.*`). El comando corre después en segundo plano; su registro queda junto al
  worktree (`<nombre>.preparacion.log`) y la última línea lleva el código de salida. El agente lo sabe por el system prompt.
- **Comentarios del diff**: viven en la ventana (`localStorage`, `orq.notes`) hasta que se mandan. Si el archivo cambia, se buscan por
  el texto de su línea; los que no aparecen se muestran arriba con el código citado.
- **Revisar** (`src/review.rs`): `claude -p` aparte con `--tools Read,Grep,Glob` y `--json-schema`, sin guardar nada en el historial. El
  diff va con las líneas ya numeradas. En sesiones de OpenCode/Codex usa la cuenta de Claude predeterminada.
- **PR** (`src/pr.rs`): una consulta GraphQL con `gh`, cada minuto si hay algo automático o pruebas en curso y cada cinco si no.
  «Arreglar solo» manda una vez cada commit fallido y cada comentario, solo de personas con permisos en el repositorio (en un repo
  público cualquiera puede comentar), y se apaga tras 5 intentos seguidos. «Fusionar solo» exige pruebas en verde, sin comentarios
  pendientes, sin trabajo local por subir y 90 s de calma; `--match-head-commit` evita fusionar un commit que no se comprobó.
- `ORQUESTA_PR_SECS` cambia el intervalo (pruebas, junto con un `gh` simulado en el `PATH`).

## Dictado (`src/voice.rs`, `web/rec.js`)

- `whisper-server` (paquete `whisper-cpp`; con `ggml-vulkan` usa la gráfica) y el modelo `large-v3-turbo` cuantizado, en `voz/` de la carpeta
  de estado. La descarga se comprueba con su sha256. Arranca al pulsar el micrófono, escucha en 127.0.0.1 bajo una ruta secreta y se
  cierra a los 5 min sin uso. Si no puede usar la gráfica, usa el procesador (unos 6 s por pasada en vez de 0,2 s).
- La ventana captura a 16 kHz con un AudioWorklet y retranscribe el tramo en curso cada segundo; en una pausa, tras 10 s, lo cierra y
  empieza otro. El detector de voz (Silero) es imprescindible: con silencio, Whisper se inventa frases.
- Otras apps usan el mismo transcriptor por `/v1/voice` (ver API.md). Lo que no sea ya WAV mono de 16 kHz pasa por `ffmpeg`, con una lista
  cerrada de formatos (una lista de reproducción podría hacerle abrir otros archivos) y un archivo temporal junto al socket (tmpfs).
- Los audios largos se parten por las pausas en tramos de 12 a 28 s (`pieces`): enteros, el modelo se salta frases o entra en bucle.
- `HINT` lleva solo vocabulario: con frases completas el modelo omitía o inventaba palabras (comprobado con audio cortado).
- La ventana concede el micrófono solo a la propia interfaz, nunca a la vista previa. Para probar sin micrófono:
  `--use-fake-device-for-media-stream --use-file-for-fake-audio-capture=<wav> --disable-features=AudioServiceSandbox,AudioServiceOutOfProcess`.

## Diagnóstico (`src/diag.rs`)

Cada comprobación devuelve `ok`, `warn`, `fail` u `off`, con `detail`, `fix` y `act` (botón de la interfaz). La rápida no gasta uso ni
abre programas; la completa manda un mensaje mínimo por cuenta y lee de verdad correo y WhatsApp. El resultado queda en
`diagnostico.json`; lo que pasa de `ok` a `fail` se anuncia. Al añadir una función que dependa de otro programa, añade su comprobación.

## Límites

No ve los chats normales de claude.ai (solo las sesiones de Claude Code), ni Projects, artifacts, conectores de claude.ai o
funciones propias de la app de escritorio.
