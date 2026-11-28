// Puente mínimo y seguro entre la página y Electron (contextIsolation + sandbox).
const { contextBridge, ipcRenderer } = require('electron');

contextBridge.exposeInMainWorld('orq', {
  pickFolder: (start) => ipcRenderer.invoke('pick-folder', start),
  copy: (text) => ipcRenderer.invoke('copy', String(text)),
  clipboardImage: () => ipcRenderer.invoke('clipboard-image'),
  notify: (title, body, sid) => ipcRenderer.invoke('notify', String(title), String(body), sid || null),
  onOpenSession: (cb) => ipcRenderer.on('open-session', (_e, sid) => cb(sid)),
  zoom: (delta) => ipcRenderer.invoke('zoom', delta),
  setTheme: (pref) => ipcRenderer.invoke('theme', String(pref)),
  screenshot: () => ipcRenderer.invoke('screenshot'),
  quit: () => ipcRenderer.invoke('quit'),
  hide: () => ipcRenderer.invoke('hide'),
});
