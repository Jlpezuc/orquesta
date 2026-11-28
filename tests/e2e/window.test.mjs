// Prueba de la ventana: abre Orquesta de verdad (Electron), comprueba que la interfaz carga, saca una captura por el
// protocolo de depuración de Chromium y cierra la ventana comprobando que el núcleo también se detiene.
//
//   Windows (CI):  ORQUESTA_WINDOW_EXE=<…\Orquesta.exe> node --test tests/e2e/window.test.mjs
//   Linux (a mano): ORQUESTA_WINDOW_LINUX=1 DISPLAY=:99 node --test tests/e2e/window.test.mjs   (con Xvfb y Electron del sistema)
//
// La captura queda en $E2E_SHOTS (por defecto, carpeta temporal) como ventana.png.
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import test, { after, before } from 'node:test';
import { Instance, WINDOWS, binaries, request, sleep, until } from './harness.mjs';

const winExe = process.env.ORQUESTA_WINDOW_EXE;
const linuxWindow = !WINDOWS && process.env.ORQUESTA_WINDOW_LINUX === '1';
const skip = !(winExe || linuxWindow) && 'sin ventana que probar (define ORQUESTA_WINDOW_EXE o ORQUESTA_WINDOW_LINUX=1)';

const inst = new Instance();
let win, winExit, debugPort, shots;

const freePort = () => new Promise((res) => { const s = net.createServer().listen(0, '127.0.0.1', () => { const p = s.address().port; s.close(() => res(p)); }); });

before(async () => {
  if (skip) return;
  shots = process.env.E2E_SHOTS || inst.tmp;
  fs.mkdirSync(shots, { recursive: true });
  debugPort = await freePort();
  // El núcleo NO se arranca aquí: lo lanza la propia ventana (como hace el acceso directo del menú Inicio).
  inst.prepareEnv();
  const bin = winExe || binaries().bin;
  const env = { ...inst.env, ORQUESTA_TRACE: '1' };
  if (linuxWindow) {
    env.ORQUESTA_ELECTRON_ARGS = `--remote-debugging-port=${debugPort} --ozone-platform=x11 --no-sandbox`;
    delete env.WAYLAND_DISPLAY;
  }
  const args = WINDOWS ? [`--remote-debugging-port=${debugPort}`] : [];
  win = spawn(bin, args, { env, stdio: ['ignore', fs.openSync(path.join(inst.tmp, 'window.log'), 'a'), fs.openSync(path.join(inst.tmp, 'window.log'), 'a')] });
  winExit = new Promise((r) => win.once('exit', (c) => r(c)));
});

after(async () => {
  if (skip) return;
  if (win && win.exitCode === null) win.kill();
  // por si el núcleo quedó vivo
  try {
    const core = JSON.parse(fs.readFileSync(path.join(inst.dirs.state, 'core.json'), 'utf8'));
    await request({ host: '127.0.0.1', port: core.port, path: '/api/quit', method: 'POST', headers: { 'x-orquesta-ui': core.token } }, '');
  } catch { /* ya cerrado */ }
  await sleep(500);
  if (!process.env.E2E_KEEP) inst.cleanup();
});

/** Cliente mínimo del protocolo de depuración de Chromium. */
async function cdp() {
  const targets = await until(async () => {
    const r = await request({ host: '127.0.0.1', port: debugPort, path: '/json', method: 'GET' });
    const pages = (r.json || []).filter((t) => t.type === 'page' && t.url.startsWith('http://127.0.0.1:'));
    return pages.length && pages;
  }, 'ventana de Orquesta en el puerto de depuración', 60000);
  const ws = new WebSocket(targets[0].webSocketDebuggerUrl);
  await new Promise((res, rej) => { ws.onopen = res; ws.onerror = () => rej(new Error('CDP')); });
  let id = 0;
  const pending = new Map();
  ws.onmessage = (m) => { const v = JSON.parse(m.data); if (v.id && pending.has(v.id)) { pending.get(v.id)(v); pending.delete(v.id); } };
  const send = (method, params = {}) => new Promise((res) => { const n = ++id; pending.set(n, res); ws.send(JSON.stringify({ id: n, method, params })); });
  return { send, close: () => ws.close(), url: targets[0].url };
}

test('la ventana abre y la interfaz carga', { skip }, async () => {
  const c = await cdp();
  const ready = await until(async () => {
    const r = await c.send('Runtime.evaluate', { expression: `JSON.stringify({ready: !!window.__orq, title: document.title, side: !!document.querySelector('#top-actions'), platform: window.__orq && window.__orq.S.platform, accounts: window.__orq ? window.__orq.S.accounts.length : 0, orq: typeof window.orq})`, returnByValue: true });
    const v = r.result?.result?.value && JSON.parse(r.result.result.value);
    return v?.ready && v.platform && v;
  }, 'interfaz cargada', 60000);
  assert.equal(ready.side, true);
  assert.equal(ready.platform, WINDOWS ? 'windows' : 'linux');
  assert.equal(ready.orq, 'object'); // el puente de Electron (preload)
  assert.ok(ready.accounts >= 1);
  // sin sudo en Windows: no hay candado en la barra superior
  const lock = await c.send('Runtime.evaluate', { expression: `document.querySelectorAll('#top-actions button').length`, returnByValue: true });
  assert.ok(lock.result.result.value >= 2);
  await sleep(1500); // deja terminar el primer pintado
  const shot = await c.send('Page.captureScreenshot', { format: 'png' });
  const file = path.join(shots, 'ventana.png');
  fs.writeFileSync(file, Buffer.from(shot.result.data, 'base64'));
  assert.ok(fs.statSync(file).size > 5000, 'la captura parece vacía');
  console.log('captura:', file);
  c.close();
});

test('cerrar la ventana sin sesiones detiene también el núcleo', { skip }, async () => {
  const core = JSON.parse(fs.readFileSync(path.join(inst.dirs.state, 'core.json'), 'utf8'));
  const c = await cdp();
  if (WINDOWS) {
    // como el botón de cerrar de la ventana: WM_CLOSE (taskkill sin /F), que pasa por el diálogo de cierre de Orquesta
    execFileSync('taskkill', ['/PID', String(win.pid)]);
  } else {
    await c.send('Runtime.evaluate', { expression: 'window.close()' });
  }
  const code = await Promise.race([winExit, sleep(30000).then(() => 'timeout')]);
  assert.notEqual(code, 'timeout', 'la ventana no se cerró');
  const log = fs.readFileSync(path.join(inst.tmp, 'window.log'), 'utf8');
  let trace = '';
  try { trace = fs.readFileSync(path.join(inst.dirs.state, 'electron-data', 'trace.log'), 'utf8'); } catch { /* sin traza */ }
  console.log('código de salida de la ventana:', code, '\n--- window.log ---\n' + log.slice(-1500) + '\n--- trace.log ---\n' + trace);
  if (WINDOWS) assert.match(trace, /evento close[\s\S]*cerrando: código 0, núcleo propio true/, 'el cierre no pasó por el manejador de la ventana');
  await until(() => !fs.existsSync(path.join(inst.dirs.state, 'core.json')), 'el núcleo se detuvo y borró core.json', 20000);
  // y ya no responde
  await assert.rejects(request({ host: '127.0.0.1', port: core.port, path: '/api/ping', method: 'GET' }));
});
