Quiero que Puente gestione sus conversaciones a través de Orquesta, mi otra app (~/Proyectos/orquesta), en vez de lanzar `claude -p` por su cuenta. Orquesta ya está preparada: NO modifiques nada en Orquesta, solo Puente. Si falta algo en su API, dímelo en lugar de cambiarla.

La referencia completa es ~/Proyectos/orquesta/API.md. Léela entera antes de empezar; manda sobre este resumen.

CÓMO FUNCIONA
- Orquesta corre como servicio de usuario (`orquesta.service`) y ofrece HTTP por un socket Unix: /run/user/<uid>/orquesta/api.sock, con `Authorization: Bearer <token>`; el token está en ~/.config/orquesta/api-token. Solo el servidor de Puente habla con ella: ni el socket ni el token deben llegar al navegador.
- Si no responde: `systemctl --user start orquesta` (pídelo al usuario con un botón, no en bucle: si la cerró fue a propósito) y reintenta 10 s. Probado desde un servicio con los mismos NoNewPrivileges/PrivateTmp/ProtectSystem que Puente: funciona, y los agentes corren fuera de esa jaula.
- Orquesta es la dueña de las conversaciones: procesos, cola, permisos, cuentas, títulos y programación. Puente pasa a ser interfaz + seguridad + notificaciones. La misma conversación se ve y se usa en vivo en el PC y en el teléfono.

QUÉ CAMBIAR EN PUENTE
1. Un cliente nuevo (p. ej. lib/orquesta.js): petición JSON por socketPath, SSE con reconexión por `Last-Event-ID`, y detección de «Orquesta apagada».
2. lib/claude.js: sustituir el lanzamiento de `claude -p`, los jobs, el escaneo de ~/.claude/projects y la elección de cuenta por la API. Conserva las rutas que usa la PWA cuando convenga y adáptalas por dentro:
   - cuentas/uso → GET /v1/state, POST /v1/rpc/refresh_usage, evento `usage`
   - lista/recientes → GET /v1/conversations
   - abrir conversación → GET /v1/conversations/{id}; `events` trae el mismo formato que los .jsonl y stream-json que ya entienden buildItems/handleLine (incluido compactMetadata)
   - enviar → POST /v1/conversations (nueva) o /v1/conversations/{id}/messages, con `client_id` único por envío para que un reintento de red no lo duplique
   - detener → /interrupt (corta el turno) o /stop (mata el proceso)
   - stream → /v1/conversations/{id}/events
   - cambios, archivos, git → /v1/rpc/git_status, git_diff, files, read_file…
   No dejes los dos caminos activos: si Orquesta está apagada, avisa; no lances `claude` en paralelo sobre la misma conversación.
3. Abrir una conversación sin perder ni duplicar: instantánea → pintar `events` y `partial` → conectar a events con `after=<cursor>` → deduplicar por `uuid`. Si llega `resync`, repetir. El cursor puede pasarse al teléfono como id de SSE.
4. Notificaciones push: el servidor mantiene una conexión permanente a GET /v1/events y reenvía cada `notice` (finished, permission, error, sudo) con su title/body; al tocarla, abre `sid`. Sustituye al aviso actual de fin de turno. Ante `history` o `accounts`, refresca.
5. Novedades que ahora puede ofrecer:
   - Permisos desde el teléfono: modo `manual` y tarjetas Permitir / Permitir siempre / Rechazar con motivo (session.pending → /permissions/{requestId}); preguntas AskUserQuestion con `answers`; aprobar planes (ExitPlanMode).
   - Cambiar cuenta, modelo, esfuerzo, modo y MCP a mitad de conversación (PATCH).
   - OpenCode/Codex y modelos gratis o locales; sesiones jefe y sus subconversaciones (/children); worktrees; puntos de restauración; búsqueda dentro de todas las conversaciones; prompts guardados; tareas programadas; renombrar, retitular y borrar.
   - Cambios de archivos por herramienta: `tool_use_result` (vivo) / `toolUseResult` (historial) con filePath y structuredPatch, en vez de sacarlos de git.
   - Desglose del contexto como /context: GET /v1/conversations/{id}/context (?detail=full para el detalle).
   - Mensajes en cola (`queued`), imágenes (base64, hasta 64 MB por petición), contexto usado (ctxTokens/ctxWindow) y coste.
6. Seguridad, que sigue siendo de Puente porque Orquesta confía en quien tiene el token:
   - Mantén la autenticación, las restricciones de carpetas (resolveSafe/deny) sobre TODO cwd/path/parent/add_dirs, también al leer o escribir en conversaciones existentes (comprueba su `cwd`), y filtra los resultados de listas y de `search`.
   - Face ID reciente (requireRecent) para bypassPermissions y dontAsk, para aprobar con «siempre», para git_push/git_pr, borrar y cualquier cosa de sudo. Al enviar a una conversación existente mira su permission_mode actual, no solo el del formulario.
   - No hagas un proxy genérico: lista blanca de rutas y métodos, reconstruyendo el cuerpo campo a campo.
   - Sudo viene apagado para Puente (Ajustes de Orquesta). Si el usuario lo activa, manda la contraseña solo a /v1/sudo/unlock, sin guardarla ni registrarla.
7. Adjuntos: las imágenes van en el mensaje. Los demás archivos, guárdalos en una carpeta del home (PrivateTmp hace que /tmp de Puente sea invisible para los agentes) y menciona su ruta en el texto.
8. Programación: Orquesta tiene tareas periódicas (schedule_save). Las de Puente que esperan a que se renueve el uso (five_hour/seven_day) o una hora concreta no existen en Orquesta: consérvalas en Puente y que al dispararse envíen el mensaje por la API. No pierdas las que ya estén guardadas.
9. Diferencias: SYSTEM_NOTE ya no se puede inyectar (si importa, inclúyela en el primer mensaje). `model` acepta fable/opus/sonnet/haiku o ids completos. `mtime` y `resetsAt` van en segundos; `utilization`, de 0 a 1.

PRUEBAS
Usa un núcleo aislado (sección final de API.md) y otra copia de Puente en un puerto libre; no toques mi Orquesta ni el Puente en marcha hasta que todo funcione. Crea conversaciones con haiku y bórralas. Prueba: crear, enviar, cola, permiso, pregunta, interrumpir, cortar la red a mitad de un turno y reconectar, reiniciar Orquesta a mitad, imagen de varios MB, Orquesta apagada y una carpeta prohibida.
