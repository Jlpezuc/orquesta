<p align="center">
  <img src="docs/logo.png" alt="Logo de Orquesta" width="120">
</p>

<h1 align="center">Orquesta</h1>

<p align="center">
  <b>Todas tus cuentas y modelos de IA para programar, en una sola ventana.</b><br>
  Varias cuentas de Claude Code, OpenCode (con modelos gratis y locales) y ChatGPT · Codex, juntas en una app de escritorio para Linux.
</p>

<p align="center"><i>Hecha con vibe coding, para hacer vibe coding.</i></p>

<p align="center">
  <img alt="Linux" src="https://img.shields.io/badge/plataforma-Linux-informational">
  <img alt="Núcleo en Rust" src="https://img.shields.io/badge/n%C3%BAcleo-Rust-orange">
  <img alt="Ventana con Electron" src="https://img.shields.io/badge/ventana-Electron-47848f">
  <img alt="Todo local" src="https://img.shields.io/badge/datos-100%25%20locales-success">
  <a href="LICENSE"><img alt="Licencia MIT" src="https://img.shields.io/badge/licencia-MIT-blue"></a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/capturas/conversacion-oscuro.png">
    <img src="docs/capturas/conversacion-claro.png" alt="Orquesta mostrando una conversación con un agente que edita código" width="900">
  </picture>
</p>

## Por qué Orquesta

Si trabajas con agentes de IA a diario, es fácil acabar con una terminal por cada cuenta, un historial repartido en carpetas
distintas y ninguna idea de cuánta cuota te queda. Orquesta junta todo eso:

- **Ves y controlas todas tus sesiones desde un solo sitio**, de cualquier cuenta o motor, y te avisa cuando alguna te necesita.
- **Sabes cuánta cuota te queda** en cada cuenta de Claude (ventana de 5 horas y semanal) y puedes seguir una conversación con
  otra cuenta cuando una se agota, sin perder el hilo.
- **Los agentes no pisan tu trabajo**: cada cambio se puede revisar, cada permiso lo decides tú y antes de cada mensaje se
  guarda un punto de restauración.
- **Es tuyo y es local**: no hay servidor de Orquesta ni cuenta que crear. Usa los programas oficiales (`claude`, `opencode`,
  `codex`) que ya tienes instalados.

### Hecha con vibe coding

Orquesta no salió de un plan de diseño: nació de programar conversando con agentes y de chocar, una y otra vez, con lo
que faltaba. Cada función existe porque hizo falta en el día a día. Se escribió casi entera dando instrucciones a agentes
de IA, y desde que pudo hacerlo, dentro de la propia Orquesta: un jefe repartiendo tareas entre cuentas, permisos
aprobados con un clic y conversaciones que siguen con otra cuenta cuando una se queda sin cuota.

## Lo que puedes hacer

### Varias cuentas y motores a la vez

- **Cuentas de Claude ilimitadas.** Cada una con su login, su carpeta de configuración o un token de larga duración
  (`claude setup-token`, dura un año).
- **Barras de uso por cuenta**: lo que llevas gastado de la ventana de 5 h y de la semana, cuándo se reinicia cada una y
  cuántas sesiones tiene activas. Un gráfico de 7 días muestra cómo ha ido evolucionando.
- **OpenCode**: sus modelos gratis, los modelos locales de Ollama y llama.cpp (un botón detecta los que tengas) y los
  proveedores que conectes: ChatGPT/OpenAI, DeepSeek, OpenRouter, Groq, Gemini, Mistral y xAI.
- **ChatGPT · Codex**: cuentas de Codex con su propio inicio de sesión (puedes tener varias).
- **Cambia de cuenta a mitad de conversación** (`/account` o la barra de la sesión): la conversación sigue donde estaba, con
  otra cuenta.

<p align="center">
  <img src="docs/capturas/uso-cuentas.png" alt="Cuentas con barras de uso y gráfico de los últimos 7 días" width="800">
</p>

### Historial de todas tus conversaciones

- Las conversaciones de Claude Code de **todas** tus cuentas y carpetas, en una sola lista (también las del Code de Claude
  Desktop), agrupadas por fecha o por proyecto y filtrables por cuenta.
- **Búsqueda dentro del contenido** de todas las conversaciones, no solo en los títulos.
- **Títulos automáticos**: Haiku pone un título corto a cada conversación nueva. Puedes renombrarla cuando quieras
  (`/rename`), regenerar el título o borrarla.
- Retoma cualquier conversación con cualquier cuenta.

### Ramas de conversación: vuelve a un punto y sigue desde ahí

- **Respaldar aquí**: marca cualquier mensaje con un nombre (o el último, desde el menú de la sesión o `Ctrl+P`). El marcador
  se ve en el chat y en el panel de ramas.
- **Continuar desde aquí** (botón de rama en cada mensaje o en un marcador): crea una conversación nueva con el historial
  **exactamente igual** que en ese punto, sin lo que vino después. La original no cambia y cada rama sigue por su cuenta.
- **Editar y reenviar**: corta justo antes de un mensaje tuyo y lo deja en el cuadro de texto para que lo cambies.
- **Archivos**: la rama puede dejarlos como están, devolver la carpeta a ese punto (con los puntos de restauración) o trabajar
  en un worktree propio con los archivos de ese momento, para que las ramas no se pisen.
- **Panel de ramas**: la original, sus ramas en árbol (desde qué mensaje salió cada una) y los marcadores; abre o sigue
  cualquiera. En el historial las ramas aparecen debajo de su conversación, como «… · rama 2» (renombrables).
  Solo para conversaciones de Claude.

<p align="center">
  <img src="docs/capturas/busqueda.png" alt="Búsqueda dentro del contenido de las conversaciones" width="800">
</p>

### Subagentes en cualquier modelo

Pídele a Claude «haz esto con un subagente en Qwen» (o en DeepSeek, en otra de tus cuentas…) y Orquesta te muestra a quién y qué le
va a encargar. Si lo permites, aparece como subconversación, donde puedes verlo trabajar, hablarle o detenerlo.

### Sesiones «jefe»: un agente que dirige a otros

Activa 👑 **Jefe** en una sesión y podrá crear, sin preguntarte cada vez, sesiones en otras cuentas y motores, darles instrucciones, esperar sus
resultados, leerlas, ramificarlas desde un turno anterior y borrarlas (mediante un servidor MCP propio, `orquesta mcp`). Las tareas que crea aparecen como
subconversaciones dentro del chat del jefe, con su estado, y los permisos que pidan los apruebas tú desde la interfaz.
Pueden trabajar cada una en su propio worktree para no chocar entre sí.

<p align="center">
  <img src="docs/capturas/jefe.png" alt="Una sesión jefe con tres tareas repartidas entre cuentas" width="800">
</p>

### Tú decides qué puede hacer el agente

- **Tarjetas de permiso** con vista previa de lo que se va a ejecutar (comandos, diffs): *Permitir*, *Permitir siempre* o
  *Rechazar* (con motivo opcional).
- **Modos de permisos** que cambias en vivo: preguntar siempre, aceptar ediciones, automático, solo planificar, no preguntar
  (denegar) o sin restricciones. En OpenCode, modo *build* o *plan*.
- **Sesiones que te necesitan**, arriba en la barra lateral, con un punto naranja: piden permiso, piden `sudo`, fallaron o
  terminaron sin que las vieras. `Ctrl+J` salta a la siguiente.
- **Control por sesión**: modelo, esfuerzo, permisos, auto-compactado del contexto y medidor de contexto (hasta 1M de tokens
  en los modelos que lo permiten).

<p align="center">
  <img src="docs/capturas/permisos.png" alt="Tarjeta de permiso para ejecutar un comando" width="800">
</p>

### Código: cambios, ramas y marcha atrás

- **Panel de cambios (`Ctrl+G`)**: archivos modificados con +/−, diff de cada uno, commit (o «que lo haga el agente»), push y
  creación de pull request con `gh`.
- **Worktrees**: «Aislar en un worktree» da a la sesión su propia rama y carpeta, así varias sesiones editan el mismo
  repositorio sin pisarse. Después fusionas en el repositorio original o descartas el worktree desde el mismo panel. Al crearlo se
  copian los `.env` y, si lo configuras, se instalan las dependencias (o lo que diga tu comando).
- **Comenta el diff**: haz clic en el número de una línea (o arrastra por varias), escribe qué cambiar y manda todos los
  comentarios juntos al agente. **Revisar** pide a otra instancia de Claude, que solo puede leer, que busque errores y los
  deje como comentarios en el mismo diff.
- **Sigue el pull request** sin salir de Orquesta: pruebas, comentarios de la revisión y fusión. Un botón le manda al agente
  los registros de lo que falla y, si lo activas en ese PR, lo **arregla solo** o lo **fusiona** cuando todo está en verde.
- **Puntos de restauración automáticos**: antes de cada mensaje se guarda una foto de los archivos. Restaura con un clic (o
  con el botón ↺ del mensaje) y, si quieres, avisa al agente de lo que pasó. Antes de restaurar se guarda el estado actual,
  así que también se puede deshacer.
- **Cualquier carpeta o repositorio**: explorador de carpetas, favoritos, recientes, crear carpetas y clonar repositorios.

<p align="center">
  <img src="docs/capturas/cambios-git.png" alt="Panel de cambios de git con diff y commit" width="800">
</p>

### Archivos, vista previa y terminal

- **Visor de archivos** con árbol y filtro, resaltado de sintaxis, markdown renderizado e imágenes. Las rutas que aparecen en
  el chat se abren con un clic; también puedes abrir el archivo con su app predeterminada o mostrarlo en tu explorador.
- **Vista previa** de la página que estés desarrollando (localhost) dentro de Orquesta: detecta las URLs que salen en el chat
  o la terminal y se recarga sola cuando el agente edita archivos.
- **Terminales integradas** con pestañas, en la carpeta de la sesión. Siguen corriendo aunque cierres la ventana y con
  «Enviar al chat» llevas la selección (o las últimas líneas) al agente.

<p align="center">
  <img src="docs/capturas/archivos.png" alt="Visor de archivos con resaltado de sintaxis" width="800">
</p>

### Un compositor pensado para trabajar

- **Dicta** en vez de escribir (micrófono o `Ctrl+M`): el texto aparece mientras hablas. Se transcribe en tu computador con
  Whisper, sin enviar tu voz a ningún sitio ni gastar uso. La primera vez descarga el modelo (575 MB).
- Pega o arrastra **imágenes**, o usa el botón de **captura de pantalla con recorte** (`Ctrl+Shift+S`).
- `@` menciona archivos de la carpeta con búsqueda difusa (respeta `.gitignore`); `↑` recupera tu último mensaje.
- `/` abre los comandos de Orquesta (`/model`, `/effort`, `/mode`, `/account`, `/compact`, `/clear`, `/context`, `/sudo`,
  `/jefe`, `/rename`, `/usage`…) y los comandos y skills de Claude Code.
- **Prompts guardados** para reutilizar, y mensajes en cola mientras el agente sigue trabajando.
- **Servidores MCP**: se configuran una vez (comando o URL) o se importan de Claude Code, y cada sesión elige cuáles usar, en
  cualquier motor.
- **Tareas programadas**: cada día, días laborables, cada hora o cada N minutos, Orquesta crea una sesión con la cuenta,
  carpeta, modelo y permisos que elijas, y te avisa al terminar.

<p align="center">
  <img src="docs/capturas/mcp.png" alt="Gestión de servidores MCP" width="640">
</p>

### Cómodo de usar todo el día

- **Paleta de comandos (`Ctrl+P`)**: salta a cualquier sesión, conversación o acción escribiendo.
- **Vista dividida (`Ctrl+D`)**: dos sesiones lado a lado, cada una con su compositor, cambios y terminal.
- **Buscar en la conversación (`Ctrl+F`)** y botón «ir al final» que avisa si llegaron mensajes nuevos mientras leías.
- **Segundo plano con avisos de escritorio**: al cerrar la ventana puedes dejar las sesiones trabajando; te avisan cuando piden
  permiso o terminan, y al volver las encuentras tal cual.
- **Tema claro y oscuro** (o el del sistema) y zoom con `Ctrl +` / `Ctrl −`.

<p align="center">
  <img src="docs/capturas/paleta.png" alt="Paleta de comandos en tema oscuro" width="800">
</p>

### Mensajes: tu correo y tu WhatsApp

- **Lee, resume y responde** los correos de Thunderbird y los chats de WhatsApp (con [ZapZap](https://github.com/rafatosta/zapzap)).
  Usa las sesiones que ya tienes iniciadas en esos programas: no pide contraseñas ni copia tokens.
- **Nada sale sin tu aprobación.** Lo que redacta Claude queda en una bandeja, donde lo editas, envías o descartas. Si quieres,
  puedes dejar que las respuestas salgan solas, por separado en cada canal.
- **Conversaciones aisladas**: solo tienen acceso a tus mensajes, sin archivos, terminal, internet ni otros servidores MCP, para
  que un correo malicioso no pueda usar al agente en tu contra. Solo con cuentas de Claude.
- **Resumen automático** a la hora que elijas, con las tareas programadas.

> WhatsApp no permite oficialmente automatizar cuentas personales. Con uso normal el riesgo es bajo, pero podría restringir la
> tuya. Evita los envíos masivos.

### Diagnóstico

- Un panel que **prueba de verdad** cada pieza de la que depende Orquesta (Claude Code, cuentas, motores, servidores MCP, correo,
  WhatsApp, git, terminal, servicio…) y dice cómo arreglar lo que falle.
- Se revisa solo una vez al día y cuando se actualiza alguno de esos programas, y **avisa si algo que funcionaba deja de hacerlo**.
- También desde la terminal: `orquesta diagnostico` (o `--completo`).

### `sudo` sin entregar tu contraseña

Desbloqueas `sudo` una vez con el candado de la esquina. La contraseña se comprueba y **se queda solo en memoria**, nunca en
disco, y solo las sesiones en las que lo actives pueden usarla. Si un agente la necesita y está bloqueado, Orquesta te la pide
en ese momento. Puedes volver a bloquearlo cuando quieras.

### Conecta otras apps

Orquesta ofrece una **API local** (socket Unix privado, sin abrir puertos) para que otras apps tuyas usen tus sesiones y el
dictado por voz. Un
ejemplo es **Puente**, que da acceso a Orquesta desde el teléfono. Se puede desactivar en Ajustes. El contrato completo está
en [API.md](API.md).

## Atajos de teclado

| Atajo | Acción |
|---|---|
| `Ctrl+N` | Nueva sesión |
| `Ctrl+P` | Paleta: ir a cualquier sesión, conversación o acción |
| `Ctrl+K` | Buscar en el historial (títulos, carpetas y contenido) |
| `Ctrl+J` | Ir a la siguiente sesión que te necesita |
| `Ctrl+1` … `9` | Saltar a la sesión abierta número N |
| `Ctrl+G` / `Ctrl+E` / `Ctrl+B` | Panel de cambios / archivos / vista previa |
| `Ctrl+T` | Terminal integrada |
| `Ctrl+D` | Dividir la vista en dos paneles (`Alt+←` / `Alt+→` cambia de panel) |
| `Ctrl+F` | Buscar dentro de la conversación (`Enter` / `Shift+Enter` para saltar) |
| `Ctrl+M` | Dictar (mantenlo pulsado para hablar y soltar) |
| `Ctrl+Shift+S` | Captura de pantalla con recorte |
| `Ctrl`+clic | Abrir una sesión en el otro panel |
| `Enter` / `Shift+Enter` | Enviar / nueva línea |
| `Esc` | Interrumpir al agente |
| `@` · `/` · `↑` | Mencionar archivo · comandos y prompts · último mensaje |

## Instalación

### Requisitos

- Linux de escritorio.
- [Rust](https://rustup.rs) (para compilar) y **Electron del sistema** (en Arch: `sudo pacman -S electron`).
- El CLI de **Claude Code** (`claude`), con al menos una cuenta con sesión iniciada.
- Opcionales: [`opencode`](https://opencode.ai) (modelos gratis, otros proveedores y modelos locales),
  [`codex`](https://github.com/openai/codex) (ChatGPT), [Ollama](https://ollama.com) o
  [llama.cpp](https://github.com/ggml-org/llama.cpp) (modelos locales; `llama-server` en el puerto 11435 o en el 8080) y
  [`gh`](https://cli.github.com) (crear pull requests desde el panel de cambios). Para las capturas con recorte hace falta
  Spectacle, `grim` + `slurp` o `gnome-screenshot`.

### Instalar

```bash
git clone https://github.com/Jlpezuc/orquesta.git
cd orquesta
./instalar.sh
```

El script compila en modo release, copia `orquesta` a `~/.local/bin`, crea el lanzador **Orquesta** en el menú de
aplicaciones (con su ícono) y deja el núcleo preparado como servicio de usuario. Después puedes abrirla desde el menú o con:

```bash
orquesta
```

### Primeros pasos

1. **Abre Orquesta.** La primera vez crea una cuenta «Principal» que usa el inicio de sesión que ya tengas en `~/.claude`.
2. **Añade más cuentas** con «＋ Añadir»: con un token de `claude setup-token` (recomendado, no pide volver a iniciar
   sesión), con una carpeta de configuración propia, o con el login actual. Si tienes `opencode` instalado, aparece sola la
   cuenta «OpenCode»; para ChatGPT elige «ChatGPT · Codex».
3. **Crea una sesión** con `Ctrl+N`: elige la cuenta, la carpeta o el repositorio y, si quieres, escribe ya la primera
   instrucción.
4. **Mira la barra «Cuentas»** (abajo a la izquierda) y pulsa «Uso» para ver cuánta cuota te queda en cada una.
5. Prueba `Ctrl+P` para moverte rápido y `Ctrl+G` para revisar lo que cambió el agente.

## Privacidad y seguridad

- **Todo es local.** Orquesta no se conecta a ningún servidor propio ni envía telemetría: las conversaciones quedan en tu disco (las de
  Claude, en `~/.claude/projects` como siempre) y lo único que sale de tu equipo es lo que ya enviarían `claude`, `opencode`
  o `codex`.
- **Tokens y configuración** en `~/.config/orquesta` con permisos `0600` (solo tu usuario).
- La interfaz se sirve solo en `127.0.0.1`, con cookie de sesión y comprobación de cabeceras; la **API para otras apps** va
  por un **socket Unix privado** con token (no abre puertos) y puedes desactivarla en Ajustes.
- La contraseña de `sudo`, si la usas, **solo vive en memoria**.
- Los servidores MCP con claves se pasan a los agentes en un archivo privado, no en la línea de comandos.

## Más información

- [API.md](API.md): la API local para otras apps.
- [docs/DESARROLLO.md](docs/DESARROLLO.md): arquitectura, archivos que usa, variables de desarrollo, pruebas aisladas y
  límites conocidos.

Orquesta solo ve las sesiones de Claude Code: no los chats normales de claude.ai, ni sus Projects, artifacts o conectores.

## Licencia

[MIT](LICENSE): úsala, modifícala y compártela libremente, manteniendo el aviso de copyright.
