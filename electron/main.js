// Ventana de Orquesta. El núcleo (Rust) sirve la interfaz en 127.0.0.1 y lanza este proceso.
const { app, BrowserWindow, ipcMain, dialog, shell, clipboard, nativeTheme, Notification, Menu } = require('electron');
const path = require('path');
const fs = require('fs');

const arg = (k) => (process.argv.find((a) => a.startsWith(`--${k}=`)) || '').slice(k.length + 3);
const URL_START = arg('orquesta-url');
const ICON = arg('orquesta-icon');
const DATA = arg('orquesta-data');
const ORIGIN = URL_START ? new URL(URL_START).origin : '';

if (DATA) app.setPath('userData', DATA);
app.setName('Orquesta');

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

  // Micrófono (dictado): solo la propia interfaz, nunca lo que se muestre en la vista previa, y sin cámara.
  win.webContents.session.setPermissionRequestHandler((_wc, permission, cb, d) => {
    if (permission !== 'media') return cb(true);
    let origin = '';
    try { origin = new URL(d.securityOrigin || d.requestingUrl).origin; } catch (_) {}
    cb(origin === ORIGIN && (d.mediaTypes || []).every((t) => t === 'audio'));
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
  const uris = clipboard.read('text/uri-list') || clipboard.read('x-special/gnome-copied-files') || '';
  const paths = uris.split(/\r?\n/).map((l) => l.trim()).filter((l) => l.startsWith('file://'))
    .map((u) => { try { return decodeURIComponent(new URL(u).pathname); } catch { return null; } }).filter(Boolean);
  return paths.length ? { paths } : null;
});
// «Salir de Orquesta» desde la interfaz: el núcleo ya se está cerrando.
ipcMain.handle('quit', () => { app.exit(0); });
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

if (!URL_START) {
  console.error('Falta --orquesta-url (ejecuta «orquesta», no Electron directamente).');
  app.quit();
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
  app.on('window-all-closed', () => app.quit());
}
