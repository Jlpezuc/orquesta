// Ventana de Orquesta. El núcleo (Rust) sirve la interfaz en 127.0.0.1 y lanza este proceso.
const { app, BrowserWindow, ipcMain, dialog, shell, clipboard, nativeTheme, Notification, Menu } = require('electron');
const path = require('path');
const fs = require('fs');
const http = require('http');
const { spawn, spawnSync } = require('child_process');

const arg = (k) => (process.argv.find((a) => a.startsWith(`--${k}=`)) || '').slice(k.length + 3);
const flag = (k) => process.argv.includes(`--${k}`);
let URL_START = arg('orquesta-url');
let ICON = arg('orquesta-icon');
let DATA = arg('orquesta-data');
let SERVICE = false; // el núcleo corre como servicio: sigue vivo aunque se cierre la ventana
let selfLaunched = false; // esta ventana arrancó el núcleo (no la lanzó él): le toca cerrarlo al salir
const NOTIFY = flag('orquesta-notify');

// Windows: el instalador deja el núcleo en resources/orquesta-core.exe. Esta ventana lo arranca (o se conecta al que ya
// corre) con `orquesta-core ensure-core`, que imprime la URL con su token. Con el núcleo lanzando la ventana (Linux o
// `orquesta-core` desde una terminal) ya viene todo en los argumentos.
const CORE = process.env.ORQUESTA_CORE || (process.resourcesPath ? path.join(process.resourcesPath, 'orquesta-core.exe') : '');
const hasCore = process.platform === 'win32' && CORE && fs.existsSync(CORE);
if (hasCore && flag('orquesta-autostart')) {
  // Inicio de sesión de Windows: solo asegura el núcleo en segundo plano, sin ventana.
  try { spawn(CORE, ['--service'], { detached: true, stdio: 'ignore', windowsHide: true }).unref(); } catch (_) {}
  app.exit(0);
} else if (hasCore && !URL_START && !NOTIFY) {
  const r = spawnSync(CORE, ['ensure-core'], { encoding: 'utf8', windowsHide: true, timeout: 30000 });
  try {
    const info = JSON.parse((r.stdout || '').trim().split(/\r?\n/).pop());
    URL_START = info.url; ICON = info.icon; DATA = info.data; SERVICE = !!info.service; selfLaunched = true;
  } catch (_) {
    app.whenReady().then(() => {
      dialog.showErrorBox('Orquesta', 'No se pudo arrancar el núcleo de Orquesta.\n' + ((r.stderr || r.error || '') + '').slice(0, 600) + '\nMira core.log en %LOCALAPPDATA%\\orquesta.');
      app.exit(1);
    });
  }
}
const ORIGIN = URL_START ? new URL(URL_START).origin : '';

if (DATA) app.setPath('userData', DATA);
app.setName('Orquesta');
// Windows agrupa la barra de tareas y los avisos por este identificador (el mismo que el instalador).
app.setAppUserModelId('com.jlpezuc.orquesta');

// Traza para depurar (ORQUESTA_TRACE=1): <datos>/trace.log
function trace(msg) {
  if (!process.env.ORQUESTA_TRACE || !DATA) return;
  try { fs.appendFileSync(path.join(DATA, 'trace.log'), `${new Date().toISOString()} ${msg}\n`); } catch (_) {}
}

// Cierra el núcleo cuando esta ventana lo lanzó ella misma y el usuario eligió salir del todo.
function quitCore() {
  return new Promise((resolve) => {
    try {
      const k = new URL(URL_START).searchParams.get('k') || '';
      trace('quitCore');
      const req = http.request(`${ORIGIN}/api/quit`, { method: 'POST', headers: { 'x-orquesta-ui': k, 'content-length': 0 } }, (r) => { trace(`quitCore -> ${r.statusCode}`); r.resume(); r.on('end', resolve); });
      req.on('error', (e) => { trace(`quitCore error ${e.message}`); resolve(); });
      req.setTimeout(3000, () => { req.destroy(); resolve(); });
      req.end();
    } catch (_) { resolve(); }
  });
}

// Tema elegido en la interfaz ('system' | 'light' | 'dark'). Se guarda aquí también para que la
// ventana, sus diálogos y el primer pintado salgan ya con el tema correcto, sin destellos.
const THEME_FILE = DATA ? path.join(DATA, 'orquesta-theme') : null;
const THEMES = ['system', 'light', 'dark'];
let theme = 'system';
try { theme = fs.readFileSync(THEME_FILE, 'utf8').trim(); } catch (_) {}
nativeTheme.themeSource = THEMES.includes(theme) ? theme : 'system';
const windowBg = () => (nativeTheme.shouldUseDarkColors ? '#171518' : '#fefdfe'); // = --bg de app.css

let win = null;
nativeTheme.on('updated', () => { if (win) win.setBackgroundColor(windowBg()); });

function openExternal(url) {
  try {
    const u = new URL(url);
    if (u.protocol === 'http:' || u.protocol === 'https:' || u.protocol === 'mailto:') shell.openExternal(url);
  } catch (_) {}
}

function create() {
  win = new BrowserWindow({
    width: 1320,
    height: 860,
    minWidth: 760,
    minHeight: 520,
    title: 'Orquesta',
    backgroundColor: windowBg(),
    icon: ICON || undefined,
    autoHideMenuBar: true,
    show: false,
    webPreferences: {
      preload: path.join(__dirname, 'preload.js'),
      contextIsolation: true,
      sandbox: true,
      nodeIntegration: false,
      spellcheck: true,
    },
  });
  if (!process.env.ORQUESTA_DEV) Menu.setApplicationMenu(null);
  win.once('ready-to-show', () => win.show());
  win.loadURL(URL_START);

  // Los enlaces externos se abren en el navegador; la ventana nunca sale de la interfaz.
  win.webContents.setWindowOpenHandler(({ url }) => {
    openExternal(url);
    return { action: 'deny' };
  });
  win.webContents.on('will-navigate', (e, url) => {
    if (!url.startsWith(ORIGIN + '/')) {
      e.preventDefault();
      openExternal(url);
    }
  });

  // Atajos de zoom y recarga (sin menú).
  win.webContents.on('before-input-event', (e, input) => {
    if (input.type !== 'keyDown' || !input.control) return;
    const wc = win.webContents;
    if (input.key === '=' || input.key === '+') { wc.setZoomLevel(wc.getZoomLevel() + 0.5); e.preventDefault(); }
    else if (input.key === '-') { wc.setZoomLevel(wc.getZoomLevel() - 0.5); e.preventDefault(); }
    else if (input.key === '0') { wc.setZoomLevel(0); e.preventDefault(); }
    else if (process.env.ORQUESTA_DEV && input.shift && input.key.toLowerCase() === 'i') { wc.toggleDevTools(); e.preventDefault(); }
  });

  // Al cerrar: si hay sesiones abiertas, se pueden dejar en segundo plano (el núcleo sigue vivo)
  // o detenerlas. Código de salida 10 = segundo plano, 0 = salir del todo.
  let closing = false;
  win.on('close', async (e) => {
    trace('evento close');
    if (closing) return;
    e.preventDefault();
    let info = { live: 0, busy: 0, mode: 'ask' };
    try { info = (await win.webContents.executeJavaScript('window.__orqCloseInfo ? window.__orqCloseInfo() : null')) || info; } catch (_) {}
    let code = 0;
    if (info.live > 0) {
      let mode = info.mode;
      if (mode === 'ask') {
        const r = await dialog.showMessageBox(win, {
          type: 'question',
          buttons: ['Dejar en segundo plano', info.service ? 'Detenerlas y cerrar' : 'Detenerlas y salir', 'Cancelar'],
          defaultId: 0,
          cancelId: 2,
          title: 'Cerrar Orquesta',
          message: `Hay ${info.live} sesión${info.live === 1 ? '' : 'es'} abierta${info.live === 1 ? '' : 's'}${info.busy ? ` (${info.busy} trabajando)` : ''}.`,
          detail: 'En segundo plano siguen trabajando y te avisan en el escritorio; al abrir Orquesta de nuevo las encuentras tal cual.',
          checkboxLabel: 'Recordar mi elección',
        });
        if (r.response === 2) return;
        mode = r.response === 0 ? 'background' : 'quit';
        if (r.checkboxChecked) {
          try { await win.webContents.executeJavaScript(`window.__orqSetCloseMode && window.__orqSetCloseMode(${JSON.stringify(mode)})`); } catch (_) {}
        }
      } else if (mode === 'quit' && info.busy > 0) {
        const r = dialog.showMessageBoxSync(win, {
          type: 'warning', buttons: [info.service ? 'Detenerlas y cerrar' : 'Detenerlas y salir', 'Cancelar'], defaultId: 1, cancelId: 1,
          title: 'Cerrar Orquesta', message: `Hay ${info.busy} sesión${info.busy === 1 ? '' : 'es'} trabajando.`,
          detail: 'Se detendrán. Las conversaciones se conservan.',
        });
        if (r === 1) return;
      }
      code = mode === 'background' ? 10 : 0;
    }
    // Como servicio, el núcleo sigue vivo sin ventana (lo usa Puente): como mucho se detienen las sesiones.
    if (info.service && code === 0) {
      if (info.live > 0) { try { await win.webContents.executeJavaScript('window.__orqStopAll && window.__orqStopAll()'); } catch (_) {} }
      code = 10;
    }
    closing = true;
    if (selfLaunched && code === 0 && !SERVICE) await quitCore();
    trace(`cerrando: código ${code}, núcleo propio ${selfLaunched}, servicio ${SERVICE}`);
    app.exit(code);
  });
  win.on('closed', () => { win = null; });
}

ipcMain.handle('pick-folder', async (_e, start) => {
  const r = await dialog.showOpenDialog(win, {
    defaultPath: start || undefined,
    properties: ['openDirectory', 'createDirectory'],
  });
  return r.canceled ? null : r.filePaths[0] || null;
});
ipcMain.handle('theme', (_e, pref) => {
  if (!THEMES.includes(pref)) return false;
  nativeTheme.themeSource = pref;
  if (THEME_FILE) { try { fs.writeFileSync(THEME_FILE, pref); } catch (_) {} }
  return true;
});
ipcMain.handle('copy', (_e, text) => { clipboard.writeText(text); return true; });
// Imagen del portapapeles leída de forma nativa (algunas capturas en Wayland no llegan al evento «paste»).
ipcMain.handle('clipboard-image', () => {
  const img = clipboard.readImage();
  if (!img.isEmpty()) return { media_type: 'image/png', data: img.toPNG().toString('base64') };
  // archivos copiados en el gestor de archivos: sus rutas
  if (process.platform === 'win32') {
    try {
      const f = clipboard.readBuffer('FileNameW').toString('ucs2').replace(/\0+$/, '');
      if (f) return { paths: [f.replace(/\\/g, '/')] };
    } catch (_) {}
  }
  const uris = clipboard.read('text/uri-list') || clipboard.read('x-special/gnome-copied-files') || '';
  const paths = uris.split(/\r?\n/).map((l) => l.trim()).filter((l) => l.startsWith('file://'))
    .map((u) => { try { return decodeURIComponent(new URL(u).pathname); } catch { return null; } }).filter(Boolean);
  return paths.length ? { paths } : null;
});
// «Salir de Orquesta» desde la interfaz: el núcleo ya se está cerrando.
ipcMain.handle('quit', () => { app.exit(0); });
// Captura con recorte (Windows): abre la herramienta de recortes del sistema, que deja la imagen en el portapapeles.
ipcMain.handle('screenshot', async () => {
  if (process.platform !== 'win32') throw new Error('La captura con recorte la hace el sistema');
  const crypto = require('crypto');
  const sig = () => { const i = clipboard.readImage(); return i.isEmpty() ? '' : crypto.createHash('md5').update(i.toBitmap()).digest('hex'); };
  const before = sig();
  await shell.openExternal('ms-screenclip:');
  for (let i = 0; i < 150; i++) { // hasta 60 s
    await new Promise((r) => setTimeout(r, 400));
    const now = sig();
    if (now && now !== before) {
      const img = clipboard.readImage();
      if (win) { win.show(); win.focus(); }
      return { media_type: 'image/png', data: img.toPNG().toString('base64') };
    }
  }
  return null;
});
// «Cerrar ventana» desde la interfaz (sesiones en segundo plano).
ipcMain.handle('hide', () => { app.exit(10); });
ipcMain.handle('zoom', (_e, d) => {
  if (!win) return 0;
  const wc = win.webContents;
  wc.setZoomLevel(d === 0 ? 0 : wc.getZoomLevel() + d);
  return wc.getZoomLevel();
});
ipcMain.handle('notify', (_e, title, body, sid) => {
  if (!Notification.isSupported()) return false;
  const n = new Notification({ title, body, icon: ICON || undefined, silent: false });
  n.on('click', () => {
    if (!win) return;
    if (win.isMinimized()) win.restore();
    win.show();
    win.focus();
    if (sid) win.webContents.send('open-session', sid);
  });
  n.show();
  return true;
});

if (NOTIFY) {
  // Modo aviso (Windows, sin ventana abierta): muestra una notificación nativa. Código 12 = el usuario la pulsó.
  app.whenReady().then(() => {
    if (!Notification.isSupported()) return app.exit(0);
    const n = new Notification({ title: arg('orquesta-title'), body: arg('orquesta-body'), icon: ICON || undefined, silent: false });
    n.on('click', () => app.exit(12));
    n.on('close', () => app.exit(0));
    n.on('failed', () => app.exit(0));
    n.show();
    setTimeout(() => app.exit(0), 30000);
  });
} else if (!URL_START) {
  if (!hasCore) console.error('Falta --orquesta-url (ejecuta «orquesta», no Electron directamente).');
  if (!hasCore) app.quit();
} else if (!app.requestSingleInstanceLock()) {
  app.exit(11); // ya hay una ventana abierta: se enfoca esa
} else {
  app.on('second-instance', () => {
    if (!win) return;
    if (win.isMinimized()) win.restore();
    win.show();
    win.focus();
  });
  app.whenReady().then(create);
  app.on('window-all-closed', async () => {
    // cierre sin pasar por el diálogo (p. ej. la página llamó a window.close()): salir del todo
    trace('window-all-closed');
    if (selfLaunched && !SERVICE) await quitCore();
    app.quit();
  });
}
