# Orquesta

Aplicación de escritorio para manejar varias cuentas de Claude Code y otros modelos (ChatGPT, DeepSeek, modelos gratis en
la nube y locales) desde un solo lugar. El núcleo está en Rust; la ventana es Electron (el del sistema) con una interfaz web.
Usa el CLI `claude` y, para el resto, `opencode` vía ACP.

## Uso

```bash
./instalar.sh          # compila en release, copia a ~/.local/bin y crea el lanzador «Orquesta» con su ícono
orquesta               # abre la ventana
orquesta --server      # solo el núcleo; imprime la URL de la interfaz
systemctl --user start|stop|status orquesta   # el núcleo como servicio (lo arranca también la ventana)
```

Requiere Electron del sistema (`electron`, `electron43`…; o la ruta en `ORQUESTA_ELECTRON`).

## Qué hace

- **Cuentas ilimitadas**: «＋ añadir». Cada una se conecta con un token de `claude setup-token` (recomendado: dura un año, no
  pide volver a iniciar sesión), con su propia carpeta `CLAUDE_CONFIG_DIR` o con el login actual de `~/.claude`.
  Muestra el uso de la ventana de 5 h y el semanal, cuándo se reinician y cuántas sesiones tiene activas.
- **Otros modelos (OpenCode)**: si `opencode` está instalado aparece la cuenta «OpenCode». Incluye sus modelos gratis
  (`opencode/…-free`), los locales de Ollama (botón «Detectar modelos de Ollama») y los proveedores que conectes con 🔌
  (ChatGPT/OpenAI, DeepSeek, OpenRouter, Groq, Gemini, Mistral, xAI: abre `opencode auth login <proveedor>` en una terminal).
  Se controla con el Agent Client Protocol (`opencode acp`): streaming, herramientas, permisos, cambio de modelo y modo
  (build/plan) en vivo, historial de sus conversaciones. El jefe también puede encargar trabajo a OpenCode.
- **ChatGPT · Codex**: «＋ añadir» → «ChatGPT · Codex» crea una cuenta de Codex con su propio `CODEX_HOME` (se pueden
  tener varias) e inicia sesión con ChatGPT en una terminal. Requiere `codex` y el adaptador ACP `codex-acp`
  (`npm install -g --prefix ~/.local @openai/codex @zed-industries/codex-acp`; la tarjeta ofrece instalarlo).
- **Filtro por cuenta** sobre abiertas e historial; las sesiones abiertas se cierran con ✕ (la conversación se conserva).
- **Tareas del jefe**: las sesiones que crea un jefe no aparecen en el historial ni en «Abiertas»; se ven en el panel
  desplegable «👥 N tareas creadas por esta sesión» dentro del chat del jefe.
- **Eliminar tareas**: papelera en cada fila del panel de tareas, «Eliminar varias…» en su cabecera o ⋯ → «Eliminar
  conversación…» dentro de la tarea. El jefe puede hacerlo con `delete_sessions` (solo las que creó y que no estén
  trabajando). Si el archivo de una tarea se borra por fuera de Orquesta, deja de listarse.
- **Eliminar conversaciones**: menú ⋯ (o clic derecho) en el historial. Las de Claude van a la papelera; las de
  OpenCode/Codex se borran con su propio comando (definitivo). Opcionalmente también sus tareas.
- **Historial unificado**: todas las conversaciones del CLI (y las del Code de Claude Desktop) de todas las carpetas
  de configuración, con búsqueda. Cualquier conversación se puede retomar con **cualquier cuenta**: cambia la cuenta en la
  barra de la sesión y sigue donde estaba.
- **Cualquier carpeta o repositorio**: explorador de carpetas, favoritos, recientes, crear carpeta y clonar repositorios.
- **Controles por sesión**: modelo (en vivo), esfuerzo, modo de permisos (en vivo), auto-compactado/contexto, sudo, jefe.
  Medidor de contexto usado. Aprobación de permisos con vista previa (comandos, diffs).
- **Comandos** (`/` en el chat): `/model`, `/effort`, `/mode`, `/account`, `/autocompact`, `/compact`, `/clear`, `/context`,
  `/sudo`, `/jefe`, `/rename`, `/usage` y todos los comandos/skills del CLI.
- **Jefe**: una sesión con 👑 Jefe recibe un servidor MCP (`orquesta mcp`) con `list_accounts`, `start_session`,
  `send_message`, `wait_session`, `read_session`, `list_sessions`, `interrupt_session`, `stop_session`. Así puede crear
  sesiones en otras cuentas, darles instrucciones y recoger resultados. Las sesiones hijas aparecen bajo el jefe.
  Los permisos que pidan las hijas los apruebas tú en la interfaz.
- **Requieren tu atención**: arriba en la barra lateral, las sesiones que piden permiso, sudo, fallaron o terminaron sin
  que las vieras (punto naranja). Ctrl+J salta a la siguiente; el título de la ventana muestra cuántas hay.
- **Segundo plano**: al cerrar la ventana con sesiones abiertas puedes dejarlas trabajando (el núcleo sigue vivo y avisa
  en el escritorio con «Abrir»). Al abrir Orquesta otra vez se conecta al núcleo y las encuentras tal cual. «Salir de
  Orquesta» (Ajustes o Ctrl+P) detiene todo.
- **Worktrees**: «Aislar en un worktree» al crear una sesión en un repo git le da rama y carpeta propias
  (`~/.local/state/orquesta/worktrees/`), así varias sesiones editan el mismo repo sin pisarse. El jefe puede pedirlo con
  `worktree: true`.
- **Panel de cambios (Ctrl+G)**: archivos cambiados con +/−, diff por archivo, commit (o «que lo haga el agente»), push,
  crear PR con `gh` y, en worktrees, fusionar en el repo original o eliminar el worktree. La rama y los cambios se ven en
  la cabecera.
- **Compositor**: `@` menciona archivos de la carpeta (búsqueda difusa, respeta .gitignore), imágenes pegadas, arrastradas
  o con el clip (se reducen a 1568 px); el botón de recorte o Ctrl+Shift+S captura una zona de la pantalla (Spectacle) y la adjunta, ↑ con el campo vacío recupera el último mensaje.
- **Buscar en la conversación (Ctrl+F)**: resalta las coincidencias (sin distinguir mayúsculas ni tildes), Enter/Shift+Enter
  para saltar entre ellas. Botón ↓ para ir al final, que avisa «Nuevos mensajes» si llegó algo mientras leías más arriba.
- **Paleta (Ctrl+P)**: saltar a cualquier sesión, conversación o acción. Ctrl+1…9 salta a las sesiones abiertas.
- **Vista dividida (Ctrl+D)**: dos sesiones lado a lado, cada una con su compositor, panel de cambios y terminal.
  Ctrl+clic en la barra lateral (o «Abrir en el otro panel») abre una sesión en el otro lado; Alt+←/→ cambia de panel.
- **Terminal integrada (Ctrl+T)**: shells reales (PTY) en la carpeta de la sesión, con pestañas. Viven en el núcleo:
  siguen corriendo aunque cierres la ventana y al volver muestran lo último. «Enviar al chat» lleva la selección (o las
  últimas líneas) al mensaje para el agente. Ctrl+Shift+C/V copian y pegan. Usa xterm.js (MIT, en `web/vendor/`).
- **Panel lateral (Ctrl+E / Ctrl+G / Ctrl+B)**: pestañas Archivos, Cambios, Restaurar y Vista previa.
  - **Archivos**: árbol de la carpeta con filtro difuso y visor con resaltado de sintaxis (highlight.js, BSD-3, en
    `web/vendor/`), markdown renderizado o en crudo, imágenes. Las rutas que aparecen en el chat se abren con un clic.
    Botones para abrir el archivo con su app predeterminada (según el tipo: PDF → Okular, etc.; los ejecutables no) y
    para mostrarlo seleccionado en el explorador de archivos.
  - **Restaurar**: antes de cada mensaje se guarda una foto de los archivos (repos git; commits sueltos en
    `refs/orquesta/ckpt/*`, sin tocar tu rama ni tu índice). Restaurar deja la carpeta como estaba, guarda antes el estado
    actual para deshacer y opcionalmente avisa al agente. También desde el botón ↺ de cada mensaje tuyo.
  - **Vista previa**: la app que estés desarrollando (localhost) dentro de Orquesta; detecta las URLs que salen en el chat
    o la terminal y se recarga sola cuando el agente edita archivos.
- **Servidores MCP** (Ajustes o Ctrl+P): se configuran una vez (comando o URL http, variables) o se importan de
  `~/.claude.json`, y se dan a sesiones de cualquier motor (Claude, OpenCode, Codex). Cada sesión elige cuáles usar con el
  chip «MCP» de la barra. La configuración se pasa en un archivo privado, no en la línea de comandos.
- **Tema** claro, oscuro o según el sistema: en Ajustes → Apariencia o en la paleta («Tema: …»). Los colores salen de las
  variables de `web/app.css`, cada una con sus dos valores: `light-dark(claro, oscuro)`.
- **Búsqueda en el contenido**: el buscador de la barra lateral también busca dentro de los mensajes («En el contenido»).
- **Títulos automáticos**: al enviar el primer mensaje de una conversación nueva sin nombre, Haiku le pone un título corto
  (sin herramientas, sin guardar nada; si la cuenta falla prueba otra). «Renombrar» (clic en el título, `/rename`, menú ⋯ o
  menú del historial) siempre tiene prioridad; con el nombre vacío vuelve el automático. «Generar título» lo rehace.
  Se guardan en `~/.local/state/orquesta/titles.json`.
- **Prompts guardados**: botón de marcador del compositor o `/nombre`.
- **Tareas programadas** (🕒 arriba): cada día, días laborables, cada hora o cada N minutos; crean una sesión «⏰ nombre»
  con la cuenta, carpeta, modelo y permisos elegidos (opcionalmente en un worktree). Requieren que Orquesta esté abierta o
  en segundo plano; avisan al terminar.
- **Historial de uso**: gráfico de 7 días de la ventana de 5 h y la semanal por cuenta (icono en la tarjeta).
- **⋯ de la sesión**: abrir terminal o editor en la carpeta, abrir la carpeta, detener el proceso.
- **sudo**: 🔒 arriba a la izquierda. La contraseña se comprueba con `sudo -v` y queda **solo en memoria**. Las sesiones con
  «sudo» activado reciben `SUDO_ASKPASS` (un helper que se la pide a Orquesta con un token propio de la sesión) y un
  `sudo` envoltorio que añade `-A`. Si una sesión pide sudo y está bloqueado, Orquesta te pide la contraseña en ese momento.

## Archivos

- `~/.config/orquesta/config.json` — cuentas, valores por defecto, favoritos.
- `~/.config/orquesta/tokens/<cuenta>` — tokens (0600).
- `~/.local/state/orquesta/` — metadatos de sesiones, último uso e historial de uso, puntos de restauración, helpers de sudo.

## Arquitectura

- `app.rs` núcleo: procesos `claude -p --input-format stream-json --output-format stream-json` por sesión, protocolo de
  control (permisos, `set_model`, `set_permission_mode`, `interrupt`), uso por cuenta, sudo.
- `acp.rs` motor OpenCode (JSON-RPC por stdio), traduce `session/update` al formato de eventos de Claude.
- `history.rs` lectura de `~/.claude/projects`.
- `web.rs` servidor interno en 127.0.0.1 (el mismo puerto de la última vez si está libre): interfaz, helper de sudo y MCP del jefe. Comprueba la
  cabecera `Host`; el MCP exige un secreto por ejecución y la interfaz una cookie que la ventana obtiene con un token de un
  solo uso en la URL inicial (el WebSocket además comprueba `Origin`).
- `ui.rs` API de la interfaz: archivos de `web/` (incrustados en el binario), `/ui/rpc/<método>` (JSON) y `/ui/ws` (eventos).
- `web/` interfaz (HTML/CSS/JS sin dependencias): `app.js` vista y lógica, `md.js` markdown seguro (sin HTML crudo).
- `electron/` proceso de la ventana (`main.js`) y puente mínimo (`preload.js`: diálogo de carpetas, portapapeles,
  notificaciones, zoom). Se copian a `~/.local/state/orquesta/electron/` al arrancar.
- `api.rs` API local para otras apps (Puente): HTTP por socket Unix con token. Contrato en `API.md`.
- El núcleo corre como servicio de usuario (`orquesta.service`, arranca al encender): cerrar la ventana no lo detiene, solo
  «Salir de Orquesta». Las conversaciones quedan en disco.

Pruebas aisladas: `ORQUESTA_CONFIG_DIR` y `ORQUESTA_STATE_DIR` cambian las carpetas de configuración y estado (otra
instancia independiente, sin tocar la tuya); con `DISPLAY` de un Xvfb la ventana no aparece en el escritorio.

Desarrollo: `ORQUESTA_WEB=$PWD/web` sirve la interfaz desde el disco (Ctrl+R recarga sin compilar), `ORQUESTA_DEV=1`
habilita las herramientas de desarrollo (Ctrl+Shift+I) y `ORQUESTA_ELECTRON_ARGS` pasa opciones extra a Electron
(p. ej. `--remote-debugging-port=9333` para pruebas automáticas).

## Límites

No ve los chats normales de claude.ai (solo las sesiones de Claude Code), ni Projects, artifacts, conectores de claude.ai o
funciones propias de la app de escritorio.
