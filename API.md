# API local de Orquesta (v1)

Para que otras apps del usuario (Puente…) manejen las conversaciones de Orquesta. Implementación: `src/api.rs`.

## Conexión

- HTTP/1.1 sobre socket Unix: `$XDG_RUNTIME_DIR/orquesta/api.sock` (normalmente `/run/user/<uid>/orquesta/api.sock`), modo 0600.
- Cabecera `Authorization: Bearer <token>`; el token está en `~/.config/orquesta/api-token` (0600; lo crea Orquesta al arrancar).
  Léelo en cada conexión o cuando recibas 401; no lo copies a otro sitio ni lo mandes al navegador.
- Cuerpos JSON con `content-type: application/json` (máximo 64 MB). Respuestas JSON; errores `{"error": "texto en español"}`.
- Códigos: 400 petición inválida · 401 token · 403 no permitido (API o sudo apagados en Ajustes, método no expuesto) · 404 no
  existe · 409 conflicto (no está abierta, permiso ya resuelto, envío en curso, hay que esperar a que termine el turno).
- Si el socket no existe o rechaza la conexión, Orquesta está apagada: `systemctl --user start orquesta` y reintenta hasta 10 s.
  Es un servicio de usuario (arranca al encender el equipo). Si el usuario usó «Salir de Orquesta», queda detenida a propósito.

## Conceptos

- **id**: identificador de la conversación. En Claude es el `session_id` del CLI (el mismo nombre de archivo de `~/.claude/projects`).
- **abierta / cerrada**: abierta = Orquesta la tiene cargada. Enviar un mensaje a una cerrada la abre sola. Las conversaciones de
  Claude se leen sin abrirlas; las de OpenCode/Codex se abren al leerlas.
- **status**: `closed`, `idle`, `working`, `permission` (espera una respuesta tuya), `error`, `stopping`, `stopped` (proceso detenido;
  el siguiente mensaje lo reanuda). Trata cualquier otro valor como `working`.
- **eventos** (`ev`): formato stream-json del CLI de Claude para todos los motores: `user`, `assistant`, `system` (`init`,
  `compact_boundary`), `stream_event` (deltas), `result`, `rate_limit_event`…. Al releer del historial los textos muy largos van
  recortados y las imágenes sin datos. **Deduplica por `uuid`**: es el mismo en vivo y en el historial. El mensaje del usuario llega
  como `user` con `"local": true`; los encolados durante una herramienta salen del historial con `"queued": true`.
- **Resultado estructurado de cada herramienta**: los mensajes `user` con `tool_result` traen el campo del CLI — `tool_use_result`
  en vivo y `toolUseResult` en el historial (mismo contenido, nombres como en stream-json y en los `.jsonl`). Para Edit/Write/
  MultiEdit: `filePath`, `structuredPatch:[{oldStart,oldLines,newStart,newLines,lines:[" ctx","-old","+new"]}]`, `oldString`,
  `newString`, `type:"create|update"`, `content`; para Bash: `stdout`, `stderr`, `interrupted`; para Read: `file`… Orquesta quita
  `originalFile` (copia entera del archivo) y recorta textos a 16 KB. OpenCode/Codex no lo tienen.
- **cursor**: `época:número`. Cambia de época al reiniciar Orquesta.
- Una sesión usada solo por la API e inactiva 60 min detiene su proceso (sigue abierta, `stopped`).

## Estado

`GET /v1/info` → `{app, api:1, version, pid, started, service, window, sudo:{allowed,unlocked}, cursor}`

`GET /v1/state` → lo anterior más:
- `accounts`: `[{id,label,color,auth:"login|token|opencode|codex",email,plan,isDefault,running,busy,usage}]`, con
  `usage: {fiveHour:{utilization:0..1,resetsAt:<seg>,status}, sevenDay:{…}, updated}` o null.
- `defaultAccount`, `defaults:{model,effort,permission_mode,…}`, `favorites` (carpetas), `home`.
- `prompts:[{name,text}]`, `schedules`, `mcpServers:[{name,default_on}]` (nunca comandos ni claves).
- `options:{models,efforts,permissionModes}` como pares `[valor, etiqueta]`, y `opencodeModels:["proveedor/modelo"]`.
- `open`: conversaciones abiertas.

## Conversaciones

`GET /v1/conversations?q=&cwd=&account=&open=1&limit=100` → `{conversations:[fila], total}`, la más reciente primero. Fila:
`{id,title,cwd,account,mtime,children,open,status,pending,parent,branch,fork,model,effort,permission_mode,boss,sudo,lastError?,sudoWaiting?}`.
`branch` es la rama git de su worktree; `fork` (o null) dice de qué conversación es rama: ver «Ramas y marcadores».

`POST /v1/conversations` → crea; `{id,status,cursor}`. Cuerpo: `cwd` (obligatorio en la práctica), `account`, `model`, `effort`,
`permission_mode`, `name`, `boss` (jefe: puede crear y dirigir otras sesiones), `worktree` (rama propia), `sudo`, `mcp:[nombres]`
(sin él, los marcados por defecto), `add_dirs`, `autocompact`, y opcionalmente `text` + `images` + `client_id`.

`GET /v1/conversations/{id}?limit=200` → instantánea:
`{conversation: fila, session: null|sesión, events:[ev], truncated, partial, commands, cursor}`.
- `partial`: texto que se está escribiendo ahora mismo. `commands`: comandos `/` disponibles (si está abierta).
- `session` (si está abierta): `{id,opts,status,running,pending,ctxTokens,ctxWindow,cost,turns,model,lastError,sudoWaiting,autoTitle,configOptions}`.
  `pending:[{requestId,tool,input,rawInput,reason,suggestions}]`.
- Para más historial, repite con `limit` mayor (hasta 5000) cuando `truncated` sea true.

`POST /v1/conversations/{id}/messages` `{text, images?:[{media_type,data(base64 sin prefijo)}], settings?, client_id?}` →
`{id,queued,cursor}`. Abre si hace falta, aplica `settings` (solo lo que cambie) y envía. `queued`: estaba trabajando y lo leerá
después. Con el mismo `client_id` (hasta 100 caracteres) una repetición no reenvía: devuelve la primera respuesta y `duplicate:true`.

`PATCH /v1/conversations/{id}` — ajustes: `account, model, effort, permission_mode, autocompact, boss, mcp, add_dirs, sudo, name`,
`config:{id:valor}` (OpenCode/Codex) → `{restarted, session}`. Algunos reinician el proceso conservando la conversación.

`POST /v1/conversations/{id}/permissions/{requestId}` `{allow, always?, message?, answers?}`. `always` acepta las `suggestions`.
Para `tool:"AskUserQuestion"`, manda `allow:true` y `answers:{"<texto de la pregunta>":"<opción o texto libre>"}`.
Las solicitudes con `own:true` las hace Orquesta, no el agente: ahora, crear un subagente en otro modelo o cuenta. `title` dice qué quiere
(«crear un subagente en …», va tras «Quiere») e `input` trae `{account,model,local,cwd,worktree,name,prompt}`. Se responden igual;
`always` convierte la conversación en jefe (podrá crear más sin preguntar).
Para `ExitPlanMode`, `allow:true` aprueba el plan; `allow:false` + `message` pide cambios.

`POST /v1/conversations/{id}/open | interrupt | stop | close | rename {name} | retitle`. `interrupt` corta el turno; `stop` mata el
proceso; `close` la quita de las abiertas (la conversación se conserva). `rename` con nombre vacío vuelve al automático.

`DELETE /v1/conversations/{id}?children=1&branches=0` — borra (a la papelera) también sus subconversaciones; `children=0` las
conserva. Sus ramas se conservan (pasan a colgar del origen de la borrada) salvo `branches=1`, que las borra también.

`GET /v1/conversations/{id}/children` → `{children:[fila]}` (tareas creadas por un jefe).

`GET /v1/conversations/{id}/context?detail=summary|full` — desglose de la ventana de contexto, lo mismo que `/context` del CLI
(solo Claude; 409 en OpenCode/Codex). Responde lo que entrega el CLI: `totalTokens`, `maxTokens`, `rawMaxTokens`, `percentage`,
`model`, `isAutoCompactEnabled`, `autoCompactThreshold`, `apiUsage`, `categories:[{id,name,tokens,kind:"used|deferred|buffer|free",color,isDeferred?}]`
(`system_prompt`, `system_tools`, `system_tools_deferred`, `mcp_tools`, `memory_files`, `skills`, `messages`, `autocompact_buffer`,
`free_space`…), `gridRows` (la cuadrícula de `/context`), y con `full` además `memoryFiles`, `mcpTools`, `skills`, `agents`,
`slashCommands`, `messageBreakdown`. `summary` (por defecto) tarda milisegundos y estima con el último uso; `full` cuenta cada
categoría con la API (≈0,5 s, sin gastar cuota de mensajes). Funciona también mientras trabaja. Si la conversación estaba cerrada,
Orquesta lanza el proceso para medir y la vuelve a cerrar (≈0,5 s más). Los `color` son nombres del tema del CLI, no CSS.

## Ramas y marcadores (solo Claude; en OpenCode/Codex → 409)

Una **rama** es una conversación nueva con el historial exactamente igual que otra hasta un mensaje (copia del `.jsonl` hasta
ese punto, con id nuevo): lo que vino después no existe en ella y la original no cambia. Un **marcador** guarda un mensaje con
nombre para volver a él. Los `uuid` son los de los eventos (`ev.uuid`), los mismos en vivo y en el historial; los mensajes
heredados conservan su uuid en la rama.

`POST /v1/conversations/{id}/branches` `{uuid, mode?, files?, name?}` → `{id, name, prefill, images, note, conversation: fila}`.
- `mode`: `continue` (por defecto: conserva el turno entero del mensaje `uuid`, con su respuesta, hasta antes del siguiente
  mensaje del usuario) o `edit` (corta justo antes del mensaje del usuario `uuid`; `prefill` e `images` traen ese mensaje para
  reenviarlo cambiado con `…/messages`; si es el primero, la rama empieza vacía).
- `files`: `keep` (por defecto, misma carpeta), `restore` (devuelve la carpeta al estado de ese punto con los puntos de
  restauración; la original comparte carpeta, así que no puede estar trabajando: 409) o `worktree` (carpeta aislada con los archivos
  de ese punto). Sin foto de archivos de ese momento o fuera de un repo git → 400.
- La rama hereda cuenta, modelo y ajustes de la original; queda cerrada (envíale un mensaje para empezar). Nombre por defecto:
  «<título de la original> · rama N». 409 si ese turno sigue en curso. La original con sudo y el sudo para otras apps apagado → 403.
- `POST /v1/rpc/branch_preview` `{id, uuid, mode}` → `{label, at, empty, busy, openTurn, files:"checkpoint|current|missing|norepo", cwd, worktree, title, name}`
  sin crear nada (para un diálogo de confirmación).

`GET /v1/conversations/{id}/branches` → `{root, nodes:[{id, depth, title, fork, created, mtime, exists, status, open, account,
cwd, worktree, gitBranch, marks:[marcador], current}], marks}`: el árbol completo al que pertenece `id` (la original primero y
cada rama debajo de su origen, en orden de creación). `fork`: `{from, from_title, at, anchor, mode, label, n, files, cwd}`
(`from` vacío si su origen se borró). `marks`: los marcadores visibles en `id` como `[{mark, owner, inherited}]` (incluye los
del origen; muéstralos solo si su `uuid` está entre los eventos de la conversación).

`GET /v1/conversations/{id}/marks` → `{marks:[{mark, owner, inherited}]}` · `POST …/marks` `{uuid?, name?}` → `{mark}` (sin `uuid`,
en el último mensaje guardado) · `PATCH …/marks/{markId}` `{name}` · `DELETE …/marks/{markId}`.
Marcador: `{id, uuid, name, label, t}`. Cuando cambian las ramas o los marcadores llega el evento `branches` `{sid}`.

## Eventos (SSE)

- `GET /v1/events` — de todo Orquesta, sin el detalle de cada turno. Mantén **una** conexión permanente desde el servidor.
- `GET /v1/conversations/{id}/events?after=<cursor>` — todo lo de una conversación: `ev` y `session`.

Cada evento: `id: <cursor>` y `data: <JSON con campo t>`. Al reconectar manda `Last-Event-ID` (o `after=`) y llega lo perdido.
Primero llega `{"t":"hello","cursor"}`. Si aparece `{"t":"resync"}`, se perdieron eventos (Orquesta se reinició o pasó demasiado
tiempo): vuelve a pedir la instantánea y sigue desde su cursor. Hay un comentario cada 15 s para mantener viva la conexión.

| `t` | contenido |
|---|---|
| `ev` | `{sid, ev}` evento del agente (solo en el flujo de la conversación) |
| `session` | `{s: sesión}` cambió estado, permisos pendientes, ajustes, contexto o coste |
| `notice` | `{sid, kind:"finished\|permission\|error\|sudo", title, body, child, at}` listo para notificación push. No se emite si el usuario interrumpió, ni al terminar una subtarea |
| `closed` | `{sid}` |
| `history` | cambió la lista: vuelve a pedirla |
| `accounts`, `usage`, `schedules`, `sudo`, `sudo_needed` | vuelve a pedir `/v1/state` |
| `pr` | `{sid, pr?, news}` novedades del pull request de esa conversación |
| `voice` | `{progress}` o `{done, error?}` descarga del modelo de voz (ver «Dictado») |
| `branches` | `{sid}` cambiaron las ramas o los marcadores de esa conversación |

**Receta para abrir una conversación sin perder ni duplicar nada**: 1) `GET /v1/conversations/{id}`; 2) pinta `events` y `partial`;
3) conéctate a `…/events?after=<cursor>`; 4) ignora los `ev` cuyo `uuid` ya tengas. Los `stream_event` no llevan ese uuid: son
deltas que se sustituyen al llegar el `assistant` completo.

## Otras funciones: `POST /v1/rpc/<método>` → `{"ok": resultado}`

| método | cuerpo |
|---|---|
| `refresh_usage` | `{account}` |
| `usage_history` | `{account, days}` |
| `search` | `{q}` busca dentro de todas las conversaciones |
| `files` | `{cwd}` · `read_file` `{cwd,path}` |
| `ls` | `{path,hidden}` · `mkdir` `{parent,name}` · `favorite` `{path}` (alterna) |
| `git_status` | `{cwd}` · `git_diff` `{cwd,path?,scope?}` (`scope:"branch"`: todo lo de la rama) · `git_commit` `{cwd,message}` · `git_push` `{cwd}` · `git_pr` `{cwd,title,body,sid?}` (con `sid` la conversación sigue el PR) |
| `pr_status` | `{sid,refresh?}` → `{pr}` (`null` si no hay) · `pr_set` `{sid,auto_fix?,auto_merge?}` · `pr_fix` `{sid}` manda al agente fallos y comentarios · `pr_merge` `{sid,method:"merge\|squash\|rebase",head}` (`head`: el commit visto en `pr_status`) |
| `review` | `{sid,scope?}` revisa los cambios: `{comments:[{path,line,severity,text}],cost}`. Tarda minutos y gasta uso |
| `setup_log` | `{sid}` registro de la preparación del worktree |
| `worktree_merge`, `worktree_remove` | `{sid}` (abierta) |
| `ckpt_list` | `{sid}` puntos de restauración · `ckpt_restore` `{sid,commit}` (abierta y sin trabajar) |
| `branch_preview` | `{id,uuid,mode}` (ver «Ramas y marcadores») |
| `prompts_save` | `{prompts:[{name,text}]}` reemplaza la lista |
| `schedule_save` | `{schedule:{id?,name,enabled,account,cwd,prompt,model,effort,permission_mode,worktree,when:"daily\|weekdays\|hourly\|interval",time:"HH:MM",every:<min>}}` |
| `schedule_delete`, `schedule_run` | `{id}` |

No se exponen a propósito: cuentas y tokens, servidores MCP y la preparación de worktrees (definen comandos), terminales, abrir ventanas en el PC ni apagar Orquesta.

Orquesta **no** restringe carpetas: quien la usa a distancia debe aplicar sus propias reglas a `cwd`, `path`, `add_dirs` y `parent`.

### Mensajes y diagnóstico

| Método | Cuerpo | Resultado |
|---|---|---|
| `inbox_state` | `{}` | Estado de `correo` y `whatsapp`, `settings` e `items` de la bandeja (`status`: `pending`, `sending`, `sent`, `discarded`, `error`, `unsure`) |
| `inbox_start` | `{prompt}` | Id de una conversación de Mensajes nueva |
| `inbox_send` | `{items: [{id, text?}]}` | Aprueba y envía (con `text`, editado). El resultado llega por el evento `outbox` |
| `inbox_discard` | `{id}` | Descarta |
| `diag` | `{deep?}` | Revisa todo: `{at, checks: [{id, group, name, status, detail, fix}]}`. Puede tardar más de un minuto con `deep` |
| `diag_last` | `{}` | Último resultado, sin revisar |

Eventos globales: `outbox` (`{pending, added?}`) y `diag` (`{state: start|one|done, …}`). Avisos (`notice`) nuevos: `kind: "outbox"`
(hay un mensaje por aprobar) y `kind: "diag"` (algo dejó de funcionar; `sid` vacío). `kind: "pr"`: novedad del pull request (`body` lo dice).

## Dictado

Convierte una grabación en texto en el propio computador (whisper.cpp): no gasta uso de ninguna cuenta ni guarda el audio.

`GET /v1/voice` → `{ready, program, model, downloading, size, install, formats, maxSeconds}`. Muestra el botón de grabar solo con
`ready:true`; un 404 significa que esa versión de Orquesta aún no tiene dictado. Si `program` es true y `model` false, falta
descargar el modelo (`size` bytes): `POST /v1/voice/download` empieza en segundo plano y avanza por el evento global `voice`
(`{progress:0..1}` y al final `{done, error?}`); si falla, se puede repetir. Con `program:false`, `install` trae el comando que falta.

`POST /v1/voice/start` → `{ok}`. Opcional: llámalo sin esperar la respuesta al **empezar** a grabar, y el modelo se carga mientras
el usuario habla. Se descarga solo tras 5 minutos sin uso.

`POST /v1/voice/transcribe?lang=es` → `{text, seconds}`. El cuerpo es **el audio tal cual** (no JSON ni base64), sin importar el
`content-type`: lo que graba `MediaRecorder` (webm/opus en Chrome y Firefox, mp4/aac en Safari), ogg, wav, mp3, aac o flac; hasta
`maxSeconds` y 64 MB. `lang` son dos letras; sin él se detecta el idioma. `text` llega vacío si no se oye hablar a nadie: no es un
error. Repetirlo no tiene efectos, así que se puede reintentar. 400: audio ilegible o demasiado largo · 409: dictado sin preparar ·
413: demasiado grande. Tarda alrededor de 1 s por minuto de audio, pero si la gráfica está ocupada (p. ej. con un modelo local) se
usa el procesador: unos 6 s por cada 20 o 30 de audio. Pon un tiempo de espera de 3 minutos, o lo que dure la grabación si es más.

**Receta para una web**: 1) al tocar el botón, `getUserMedia({audio:true})` (exige HTTPS o localhost) y `new MediaRecorder(stream)`,
y a la vez `start`; 2) al soltar, `recorder.stop()`, espera su evento `stop`, junta los trozos en un `Blob` y apaga las pistas
(`stream.getTracks().forEach((t) => t.stop())`); 3) mándalo a **tu** servidor, que lo reenvía aquí con el token (el navegador nunca
lo ve); 4) inserta `text` donde está el cursor, sin enviarlo: el usuario lo revisa. Conserva el `Blob` hasta tener respuesta, para
poder reintentar si se corta la red.

## Sudo

Apagado para otras apps salvo que se active en Ajustes → «Acceso desde otras apps» → «Sudo desde ahí». Apagado, no se puede crear ni
manejar una conversación con sudo (403; con `settings:{sudo:false}` se le quita). `POST /v1/sudo/unlock {password}` y `/v1/sudo/lock`.

## Probar sin tocar la Orquesta del usuario

```bash
T=$(mktemp -d); cp -a ~/.config/orquesta $T/config; mkdir $T/state
DBUS_SESSION_BUS_ADDRESS=disabled: ORQUESTA_CONFIG_DIR=$T/config ORQUESTA_STATE_DIR=$T/state orquesta --service &
# socket: $T/state/api.sock   token: $T/config/api-token
```
Comparte las conversaciones reales de `~/.claude/projects`: crea las tuyas con `model:"haiku"` y bórralas con `DELETE`.

```js
import http from 'node:http';
const req = http.request({ socketPath, path: '/v1/state', headers: { authorization: 'Bearer ' + token } }, (res) => { /* … */ });
```
