// Arnés de las pruebas automáticas: arranca el núcleo de Orquesta en una instancia aislada (carpetas temporales),
// con un `claude` de mentira, y habla con él por la API local (socket Unix en Linux, canal con nombre en Windows)
// y por la interfaz web (127.0.0.1). No usa red ni modelos reales.
import { spawn, execFileSync } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, '../..');
export const WINDOWS = process.platform === 'win32';
const exe = (n) => (WINDOWS ? `${n}.exe` : n);

/** Binario del núcleo y `claude` de mentira (ORQUESTA_BIN / FAKE_CLAUDE o target/release). */
export function binaries() {
  const bin = process.env.ORQUESTA_BIN || path.join(root, 'target/release', exe('orquesta'));
  const fake = process.env.FAKE_CLAUDE || path.join(root, 'target/release/examples', exe('fake_claude'));
  for (const f of [bin, fake]) if (!fs.existsSync(f)) throw new Error(`falta ${f}: cargo build --release && cargo build --release --example fake_claude`);
  return { bin, fake };
}

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

export async function until(fn, what, ms = 20000) {
  const t0 = Date.now();
  let last;
  while (Date.now() - t0 < ms) {
    try {
      const v = await fn();
      if (v) return v;
    } catch (e) { last = e; }
    await sleep(100);
  }
  throw new Error(`tiempo agotado esperando: ${what}${last ? ` (${last.message})` : ''}`);
}

export function request(opts, body) {
  return new Promise((resolve, reject) => {
    const data = body === undefined ? null : Buffer.from(typeof body === 'string' ? body : JSON.stringify(body));
    const req = http.request({ ...opts, headers: { ...(data ? { 'content-type': 'application/json', 'content-length': data.length } : {}), ...opts.headers } }, (res) => {
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('end', () => {
        const text = Buffer.concat(chunks).toString('utf8');
        let json = null;
        try { json = JSON.parse(text); } catch { /* no es JSON */ }
        resolve({ status: res.statusCode, headers: res.headers, text, json });
      });
    });
    req.on('error', reject);
    req.setTimeout(30000, () => req.destroy(new Error('petición sin respuesta')));
    if (data) req.write(data);
    req.end();
  });
}

export class Instance {
  constructor() {
    this.tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'orq-e2e-'));
    this.dirs = { config: path.join(this.tmp, 'config'), state: path.join(this.tmp, 'state'), work: path.join(this.tmp, 'trabajo con espacios') };
    for (const d of Object.values(this.dirs)) fs.mkdirSync(d, { recursive: true });
    this.log = path.join(this.tmp, 'core.log');
  }

  /** Config (con el claude de mentira) y entorno aislado. */
  prepareEnv() {
    const { fake } = binaries();
    fs.writeFileSync(path.join(this.dirs.config, 'config.json'), JSON.stringify({
      claude_bin: fake,
      accounts: [{ id: 'principal', label: 'Principal', color: '#7c6cf0' }],
      default_account: 'principal',
    }));
    this.env = {
      ...process.env,
      ORQUESTA_CONFIG_DIR: this.dirs.config,
      ORQUESTA_STATE_DIR: this.dirs.state,
      DBUS_SESSION_BUS_ADDRESS: 'disabled:',
      ORQUESTA_NO_NOTIFY: '1', // nada de avisos en el escritorio de quien prueba
      GIT_AUTHOR_NAME: 'Prueba', GIT_AUTHOR_EMAIL: 'prueba@example.invalid',
      GIT_COMMITTER_NAME: 'Prueba', GIT_COMMITTER_EMAIL: 'prueba@example.invalid',
    };
    delete this.env.WAYLAND_DISPLAY;
    if (!WINDOWS) {
      // Linux: carpeta personal aislada (el CLI real y el de mentira escriben en ~/.claude). En Windows el perfil
      // lo da el sistema y no se puede cambiar con variables: ahí la prueba solo corre en CI.
      const home = path.join(this.tmp, 'home');
      fs.mkdirSync(home, { recursive: true });
      Object.assign(this.env, { HOME: home, XDG_CONFIG_HOME: path.join(home, '.config'), XDG_DATA_HOME: path.join(home, '.local/share'),
        XDG_STATE_HOME: path.join(home, '.local/state'), XDG_CACHE_HOME: path.join(home, '.cache'), SHELL: '/bin/bash' });
      delete this.env.XDG_RUNTIME_DIR;
    } else if (!process.env.CI) {
      throw new Error('En Windows estas pruebas escriben en tu perfil (~/.claude): ejecútalas solo en CI (define CI=1 para forzarlas)');
    }
  }

  /** `args`: banderas del núcleo (por defecto `--service`). */
  async start(args = ['--service']) {
    const { bin } = binaries();
    this.prepareEnv();
    const out = fs.openSync(this.log, 'a');
    this.child = spawn(bin, args, { env: this.env, stdio: ['ignore', out, out], windowsHide: true });
    this.exited = new Promise((r) => this.child.once('exit', (code) => r(code)));
    const core = path.join(this.dirs.state, 'core.json');
    this.core = await until(() => JSON.parse(fs.readFileSync(core, 'utf8')), 'core.json');
    this.token = await until(() => {
      const t = fs.readFileSync(path.join(this.dirs.config, 'api-token'), 'utf8').trim();
      return t.length >= 32 && t;
    }, 'api-token');
    this.endpoint = WINDOWS
      ? await until(() => fs.readFileSync(path.join(this.dirs.state, 'api-endpoint'), 'utf8').trim(), 'api-endpoint')
      : path.join(this.dirs.state, 'api.sock');
    await until(async () => (await this.api('GET', '/v1/info')).status === 200, 'API local');
    return this;
  }

  /** Llamada a la API local (con token por defecto). */
  api(method, p, body, token = this.token) {
    return request({ socketPath: this.endpoint, path: p, method, headers: token ? { authorization: `Bearer ${token}` } : {} }, body);
  }

  /** Interfaz web: cookie de sesión obtenida con el token de un solo uso. */
  async ui() {
    const base = { host: '127.0.0.1', port: this.core.port };
    const first = await request({ ...base, path: `/?k=${this.core.token}`, method: 'GET' });
    const cookie = String(first.headers['set-cookie'] || '').split(';')[0];
    const call = (method, p, body) => request({ ...base, path: p, method, headers: { cookie } }, body);
    // /ui/rpc/<método> siempre responde 200 con {ok: valor} o {error: texto}
    return { base, cookie, first, get: (p) => call('GET', p), rpc: async (name, body = {}) => {
      const r = await call('POST', `/ui/rpc/${name}`, body);
      return { status: r.status, ok: r.json?.ok, error: r.json?.error, text: r.text };
    } };
  }

  async waitStatus(id, want, ms = 20000) {
    return until(async () => {
      const r = await this.api('GET', `/v1/conversations/${id}?limit=50`);
      return want.includes(r.json?.session?.status || r.json?.conversation?.status) && r.json;
    }, `conversación ${id} en estado ${want}`, ms);
  }

  async stop() {
    if (this.child && this.child.exitCode === null) {
      try { await request({ host: '127.0.0.1', port: this.core.port, path: '/api/quit', method: 'POST', headers: { 'x-orquesta-ui': this.core.token } }, ''); } catch { /* ya se cerró */ }
      const code = await Promise.race([this.exited, sleep(10000).then(() => 'timeout')]);
      if (code === 'timeout') {
        if (WINDOWS) { try { execFileSync('taskkill', ['/F', '/T', '/PID', String(this.child.pid)]); } catch { /* ya no está */ } } else this.child.kill('SIGKILL');
      }
      return code;
    }
    return this.child?.exitCode;
  }

  cleanup() {
    try { fs.rmSync(this.tmp, { recursive: true, force: true, maxRetries: 5 }); } catch { /* en Windows puede tardar en soltar archivos */ }
  }

  logText() {
    try { return fs.readFileSync(this.log, 'utf8'); } catch { return ''; }
  }
}
