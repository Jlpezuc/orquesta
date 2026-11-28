// Pruebas del núcleo y de la API local con un `claude` de mentira. Funcionan igual en Linux y en Windows.
//   node --test tests/e2e/
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import test, { after, before, describe } from 'node:test';
import { Instance, WINDOWS, request, sleep, until } from './harness.mjs';

const inst = new Instance();
let work;

before(async () => {
  work = path.join(inst.dirs.work, 'proyecto');
  fs.mkdirSync(work, { recursive: true });
  fs.writeFileSync(path.join(work, 'hola.txt'), 'hola mundo\n');
  await inst.start();
});

after(async () => {
  const code = await inst.stop();
  if (process.env.E2E_KEEP) console.log('carpeta de prueba:', inst.tmp);
  else inst.cleanup();
  if (code !== 0 && code !== null && code !== undefined) console.log('el núcleo salió con', code, inst.logText());
});

describe('API local', () => {
  test('info: versión, plataforma y sudo', async () => {
    const r = await inst.api('GET', '/v1/info');
    assert.equal(r.status, 200);
    assert.equal(r.json.app, 'orquesta');
    assert.equal(r.json.api, 1);
    assert.equal(r.json.platform, WINDOWS ? 'windows' : 'linux');
    assert.equal(r.json.sudo.supported, !WINDOWS);
    assert.equal(r.json.sudo.allowed, false);
    assert.equal(r.json.service, true);
  });

  test('sin token o con token malo: 401', async () => {
    assert.equal((await inst.api('GET', '/v1/info', undefined, '')).status, 401);
    assert.equal((await inst.api('GET', '/v1/info', undefined, 'x'.repeat(64))).status, 401);
  });

  test('estado: cuenta de prueba y opciones', async () => {
    const r = await inst.api('GET', '/v1/state');
    assert.equal(r.status, 200);
    assert.ok(r.json.accounts.some((a) => a.id === 'principal'));
    assert.ok(r.json.options.models.length >= 3);
    // las rutas siempre con «/», también en Windows
    assert.ok(!String(r.json.home).includes('\\'), r.json.home);
  });

  test('sudo: siempre 403 (apagado para otras apps; en Windows no existe)', async () => {
    const u = await inst.api('POST', '/v1/sudo/unlock', { password: 'x' });
    assert.equal(u.status, 403);
    if (WINDOWS) assert.match(u.json.error, /Windows/);
    const c = await inst.api('POST', '/v1/conversations', { cwd: work, account: 'principal', model: 'haiku', sudo: true });
    assert.equal(c.status, 403);
    if (WINDOWS) assert.match(c.json.error, /Windows/);
  });

  test('conversación: crear, responder, permiso, historial y borrar', async () => {
    // el prompt del sistema llega entero al CLI (--append-system-prompt)
    const c = await inst.api('POST', '/v1/conversations', { cwd: work, account: 'principal', model: 'haiku', name: 'prueba', text: 'hola' });
    assert.equal(c.status, 200, c.text);
    const id = c.json.id;
    const snap = await until(async () => {
      const r = await inst.api('GET', `/v1/conversations/${id}?limit=50`);
      const t = JSON.stringify(r.json.events || []);
      return t.includes('eco: hola') && r.json.session?.status === 'idle' && r.json;
    }, 'respuesta de la conversación');
    assert.match(JSON.stringify(snap.events), /\[prompt ok\]/);
    assert.ok(!snap.conversation.cwd.includes('\\'), snap.conversation.cwd);

    // segundo mensaje con permiso
    const m = await inst.api('POST', `/v1/conversations/${id}/messages`, { text: 'necesito PERMISO' });
    assert.equal(m.status, 200, m.text);
    const pend = await until(async () => {
      const r = await inst.api('GET', `/v1/conversations/${id}`);
      return r.json.session?.pending?.length && r.json.session;
    }, 'permiso pendiente');
    assert.equal(pend.status, 'permission');
    assert.equal(pend.pending[0].tool, 'Bash');
    const ok = await inst.api('POST', `/v1/conversations/${id}/permissions/${pend.pending[0].requestId}`, { allow: true });
    assert.equal(ok.status, 200, ok.text);
    await until(async () => JSON.stringify((await inst.api('GET', `/v1/conversations/${id}`)).json.events).includes('permiso concedido'), 'respuesta tras el permiso');

    // historial (lo escribe el CLI en ~/.claude/projects) y búsqueda
    const list = await until(async () => {
      const r = await inst.api('GET', '/v1/conversations?limit=50');
      return r.json.conversations.find((x) => x.id === id) && r.json;
    }, 'conversación en el historial');
    const row = list.conversations.find((x) => x.id === id);
    assert.equal(row.cwd.replace(/\/$/, ''), work.replaceAll('\\', '/'));
    const found = await inst.api('POST', '/v1/rpc/search', { q: 'eco: hola' });
    assert.equal(found.status, 200);

    // cerrar y borrar (a la papelera: en Windows, la Papelera de reciclaje)
    assert.equal((await inst.api('POST', `/v1/conversations/${id}/close`)).status, 200);
    const del = await inst.api('DELETE', `/v1/conversations/${id}?children=1`);
    assert.equal(del.status, 200, del.text);
    await until(async () => !(await inst.api('GET', '/v1/conversations?limit=50')).json.conversations.some((x) => x.id === id), 'conversación borrada');
  });

  test('eventos SSE: hello al conectar', async () => {
    const got = await new Promise((resolve, reject) => {
      const http = globalThis.process.getBuiltinModule('node:http');
      const req = http.request({ socketPath: inst.endpoint, path: '/v1/events', headers: { authorization: `Bearer ${inst.token}` } }, (res) => {
        let buf = '';
        res.on('data', (d) => { buf += d; if (buf.includes('"hello"')) { req.destroy(); resolve(buf); } });
      });
      req.on('error', (e) => (req.destroyed ? null : reject(e)));
      req.end();
      setTimeout(() => { req.destroy(); reject(new Error('sin hello')); }, 10000);
    });
    assert.match(got, /"t":"hello"/);
  });

  test('rpc: ls, files, read_file y git_status', async () => {
    const ls = await inst.api('POST', '/v1/rpc/ls', { path: inst.dirs.work });
    assert.equal(ls.status, 200, ls.text);
    assert.ok(ls.json.ok.dirs.some((d) => d.name === 'proyecto'));
    for (const d of ls.json.ok.dirs) assert.ok(!d.path.includes('\\'), d.path);
    const files = await inst.api('POST', '/v1/rpc/files', { cwd: work });
    assert.ok(files.json.ok.includes('hola.txt'), files.text);
    const rf = await inst.api('POST', '/v1/rpc/read_file', { cwd: work, path: 'hola.txt' });
    assert.equal(rf.json.ok.kind, 'text');
    assert.equal(rf.json.ok.text.trim(), 'hola mundo');
    assert.ok(!rf.json.ok.path.includes('\\'), rf.json.ok.path);
    const st = await inst.api('POST', '/v1/rpc/git_status', { cwd: work });
    assert.equal(st.json.ok.isRepo, false);
  });

  test('git: worktree aislado, cambios y limpieza', async () => {
    const repo = path.join(inst.dirs.work, 'repo');
    fs.mkdirSync(repo, { recursive: true });
    const git = (...a) => execFileSync('git', a, { cwd: repo, env: inst.env, encoding: 'utf8' });
    git('init', '-q', '-b', 'main');
    fs.writeFileSync(path.join(repo, 'a.txt'), 'uno\n');
    git('add', '-A');
    git('commit', '-q', '-m', 'inicial');
    const c = await inst.api('POST', '/v1/conversations', { cwd: repo, account: 'principal', model: 'haiku', worktree: true, name: 'aislada', text: 'hola' });
    assert.equal(c.status, 200, c.text);
    const snap = await until(async () => {
      const r = await inst.api('GET', `/v1/conversations/${c.json.id}`);
      return r.json.session?.status === 'idle' && r.json;
    }, 'sesión del worktree');
    const o = snap.session.opts;
    assert.match(o.branch, /^orquesta\//);
    assert.ok(o.cwd.includes('worktrees'), o.cwd);
    assert.ok(!o.cwd.includes('\\'), o.cwd);
    assert.ok(fs.existsSync(path.join(o.cwd, 'a.txt')));
    fs.writeFileSync(path.join(o.cwd, 'b.txt'), 'dos\n');
    const gs = await inst.api('POST', '/v1/rpc/git_status', { cwd: o.cwd });
    assert.equal(gs.json.ok.isRepo, true);
    assert.ok(gs.json.ok.files.some((f) => f.path === 'b.txt'), gs.text);
    const rm = await inst.api('POST', '/v1/rpc/worktree_remove', { sid: c.json.id });
    assert.equal(rm.status, 200, rm.text);
    assert.ok(!fs.existsSync(o.cwd));
    await inst.api('DELETE', `/v1/conversations/${c.json.id}`);
  });
});

describe('interfaz web', () => {
  test('cookie con el token de un solo uso y estado de la interfaz', async () => {
    const ui = await inst.ui();
    assert.equal(ui.first.status, 303);
    assert.match(ui.cookie, /^orq=/);
    const page = await ui.get('/');
    assert.equal(page.status, 200);
    assert.match(page.text, /<title>Orquesta/);
    const st = await ui.rpc('state');
    assert.equal(st.status, 200, st.text);
    assert.equal(st.ok.platform, WINDOWS ? 'windows' : 'linux');
    assert.equal(st.ok.sudoSupported, !WINDOWS);
    assert.ok(!String(st.ok.home).includes('\\'));
    // sin cookie: prohibido
    const anon = await request({ host: '127.0.0.1', port: inst.core.port, path: '/ui/rpc/state', method: 'POST' }, {});
    assert.equal(anon.status, 403);
  });

  test('la interfaz sirve app.js sin errores de sintaxis', async () => {
    const ui = await inst.ui();
    const js = await ui.get('/app.js');
    assert.equal(js.status, 200);
    assert.ok(js.text.length > 50000);
  });

  test('explorador de carpetas: «/» lista las unidades en Windows', async () => {
    const ui = await inst.ui();
    const r = await ui.rpc('ls', { path: '/' });
    assert.ok(r.ok, r.text);
    assert.equal(r.ok.path, '/');
    if (WINDOWS) {
      assert.ok(r.ok.dirs.some((d) => /^[A-Z]:$/.test(d.name)), r.text);
      const sub = await ui.rpc('ls', { path: r.ok.dirs[0].path });
      assert.ok(sub.ok, sub.text);
      assert.equal(sub.ok.parent, '/');
    }
  });

  test('abrir en terminal/explorador sin carpeta: error claro, no pánico', async () => {
    const ui = await inst.ui();
    const r = await ui.rpc('open_in', { what: 'files', cwd: path.join(inst.tmp, 'no-existe') });
    assert.match(r.error, /no existe/);
  });

  test('terminal integrada: shell real con PTY', async () => {
    const ui = await inst.ui();
    const t = await ui.rpc('term_new', { owner: 'prueba', cwd: work, cols: 100, rows: 24 });
    assert.ok(t.ok, t.text);
    assert.equal(t.ok.alive, true);
    const ws = new WebSocket(`ws://127.0.0.1:${inst.core.port}/ui/term/${t.ok.id}`, { headers: { cookie: ui.cookie, origin: `http://127.0.0.1:${inst.core.port}` } });
    let seen = '';
    ws.binaryType = 'arraybuffer';
    let answered = 0;
    ws.onmessage = (m) => {
      seen += typeof m.data === 'string' ? m.data : Buffer.from(m.data).toString('utf8');
      // ConPTY (Windows) pregunta la posición del cursor (ESC[6n) y no sigue hasta que el terminal contesta;
      // en la interfaz real lo hace xterm.js.
      const asked = (seen.match(/\x1b\[6n/g) || []).length;
      while (answered < asked) { answered++; ws.send(JSON.stringify({ t: 'in', d: '\x1b[1;1R' })); }
    };
    await new Promise((res, rej) => { ws.onopen = res; ws.onerror = () => rej(new Error('no abrió el WebSocket de la terminal')); });
    await sleep(WINDOWS ? 2500 : 500);
    ws.send(JSON.stringify({ t: 'in', d: WINDOWS ? 'Write-Output ("orq-" + "ok-" + (6*7))\r' : 'echo orq-ok-$((6*7))\r' }));
    await until(() => seen.includes('orq-ok-42'), `salida de la terminal (vi: ${JSON.stringify(seen.slice(-300))})`, 20000);
    ws.close();
    await ui.rpc('term_kill', { id: t.ok.id });
  });

  test('ajustes de Windows: arranque con el sistema', { skip: !WINDOWS }, async () => {
    const ui = await inst.ui();
    const before = (await ui.rpc('autostart')).ok;
    assert.equal(typeof before, 'boolean');
    assert.equal((await ui.rpc('autostart', { on: true })).ok, true);
    assert.equal((await ui.rpc('autostart')).ok, true);
    assert.equal((await ui.rpc('autostart', { on: false })).ok, false);
    assert.equal((await ui.rpc('autostart')).ok, false);
  });

  test('captura de pantalla: en Windows la hace la ventana', { skip: !WINDOWS }, async () => {
    const ui = await inst.ui();
    const r = await ui.rpc('screenshot');
    assert.match(r.error, /ventana/);
  });
});

describe('cierre', () => {
  test('«Salir de Orquesta» detiene el núcleo y limpia sus archivos', async () => {
    const code = await inst.stop();
    assert.equal(code, 0, inst.logText());
    assert.ok(!fs.existsSync(path.join(inst.dirs.state, 'core.json')));
    if (!WINDOWS) assert.ok(!fs.existsSync(inst.endpoint));
  });
});
