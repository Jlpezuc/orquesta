// Interfaz de Orquesta. Habla con el núcleo (Rust) por /ui/rpc (JSON) y /ui/ws (eventos).
import { md } from './md.js';

// ================================================================ tema (antes de pintar nada)

// Preferencia: 'system' | 'light' | 'dark'. La lee y guarda con `store`, pero aquí store aún no existe.
const THEMES = [['system', 'Según el sistema', 'monitor'], ['light', 'Claro', 'sun'], ['dark', 'Oscuro', 'moon']];
const themeMq = matchMedia('(prefers-color-scheme: dark)');
let themePref = (() => { try { return JSON.parse(localStorage.getItem('orq.theme')) || 'system'; } catch { return 'system'; } })();
if (!THEMES.some(([k]) => k === themePref)) themePref = 'system';
const resolvedTheme = () => (themePref === 'system' ? (themeMq.matches ? 'dark' : 'light') : themePref);
document.documentElement.dataset.theme = resolvedTheme();

// ================================================================ constantes

const MODELS = [
  ['fable', 'Fable'], ['opus', 'Opus'], ['sonnet', 'Sonnet'], ['haiku', 'Haiku'],
];
const EFFORTS = [['low', 'Bajo'], ['medium', 'Medio'], ['high', 'Alto'], ['xhigh', 'Muy alto'], ['max', 'Máximo']];
const MODES = [
  ['manual', 'Preguntar siempre'], ['acceptEdits', 'Aceptar ediciones'], ['auto', 'Automático'],
  ['plan', 'Solo planificar'], ['dontAsk', 'No preguntar (denegar)'], ['bypassPermissions', 'Sin restricciones'],
];
const COMPACT = [
  ['default', 'Contexto por defecto'], ['auto', 'Auto-compactar'], ['100k', 'Compactar a 100k'], ['200k', 'Compactar a 200k'],
  ['400k', 'Compactar a 400k'], ['600k', 'Compactar a 600k'], ['1m', 'Compactar a 1M'],
];
const COLORS = ['#d97757', '#7c6cf0', '#ff9f0a', '#30b0c7', '#34c759', '#ff375f', '#af52de', '#a2845e'];
const LOCAL_CMDS = [
  ['/model', 'Cambiar modelo: opus | sonnet | haiku | fable'],
  ['/effort', 'Esfuerzo: low | medium | high | xhigh | max'],
  ['/mode', 'Permisos: manual | acceptEdits | auto | plan | bypassPermissions'],
  ['/account', 'Seguir esta conversación con otra cuenta'],
  ['/autocompact', 'Auto-compactado: auto | 200k | 400k | default'],
  ['/compact', 'Compactar el contexto ahora (opcional: instrucciones)'],
  ['/clear', 'Nueva conversación con los mismos ajustes'],
  ['/context', 'Ver cómo se usa el contexto'],
  ['/sudo', 'Activar o desactivar sudo en esta sesión'],
  ['/jefe', 'Activar o desactivar el modo jefe'],
  ['/rename', 'Renombrar la sesión'],
  ['/usage', 'Actualizar el uso de la cuenta de esta sesión'],
];
const PROVIDERS = [
  ['openai', 'ChatGPT / OpenAI', 'Con tu cuenta ChatGPT Plus/Pro o una API key'],
  ['deepseek', 'DeepSeek', 'API key de platform.deepseek.com (muy barato)'],
  ['openrouter', 'OpenRouter', 'Cientos de modelos, varios gratis (:free)'],
  ['groq', 'Groq', 'Modelos abiertos rapidísimos, capa gratuita'],
  ['google', 'Google Gemini', 'API key de AI Studio, capa gratuita'],
  ['mistral', 'Mistral', 'API key de console.mistral.ai'],
  ['xai', 'xAI (Grok)', 'API key de console.x.ai'],
];
const isLocal = (m) => S.ocLocal.includes(String(m).split('/')[0]);
const STATUS = {
  working: ['trabajando', 'var(--run)'],
  permission: ['pide permiso', 'var(--warn)'],
  idle: ['lista', 'var(--ok)'],
  stopping: ['deteniendo', 'var(--faint)'],
  error: ['error', 'var(--bad)'],
  stopped: ['detenida', 'var(--faint)'],
};
const busyStatus = (st) => st === 'working' || st === 'permission';

// ================================================================ utilidades

const $ = (sel, root = document) => root.querySelector(sel);

function h(tag, props, ...kids) {
  const el = document.createElement(tag);
  if (props) {
    for (const [k, v] of Object.entries(props)) {
      if (v == null || v === false) continue;
      if (k === 'class') el.className = v;
      else if (k === 'vars') for (const [n, x] of Object.entries(v)) el.style.setProperty(n, x);
      else if (k === 'style') el.style.cssText = v;
      else if (k.startsWith('on')) el.addEventListener(k.slice(2), v);
      else if (k === 'html') el.innerHTML = v;
      else if (k === 'tip') el.dataset.tip = v;
      else if (k === 'value') el.value = v;
      else if (typeof v === 'boolean') el[k] = v;
      else el.setAttribute(k, v);
    }
  }
  append(el, kids);
  return el;
}
/** Fragmento escapado con la búsqueda resaltada. */
function highlightQuery(text, q) {
  const e = (s) => s.replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
  const low = text.toLowerCase(), ql = q.trim().toLowerCase();
  const i = low.indexOf(ql);
  if (i < 0 || !ql) return e(text);
  return e(text.slice(0, i)) + '<mark>' + e(text.slice(i, i + ql.length)) + '</mark>' + e(text.slice(i + ql.length));
}

/** Reemplaza el contenido (aplanando listas, a diferencia de replaceChildren). */
function fill(el, ...kids) {
  el.replaceChildren();
  return append(el, kids);
}
function append(el, kids) {
  for (const k of kids.flat(Infinity)) {
    if (k == null || k === false) continue;
    el.append(k instanceof Node ? k : document.createTextNode(String(k)));
  }
  return el;
}

const ICONS = {
  mail: '<rect x="3" y="5" width="18" height="14" rx="2"/><path d="m3.5 7 8.5 6 8.5-6"/>',
  plus: '<path d="M12 5v14M5 12h14"/>',
  x: '<path d="M18 6 6 18M6 6l12 12"/>',
  sliders: '<path d="M4 21v-7M4 10V3M12 21v-9M12 8V3M20 21v-5M20 12V3M1 14h6M9 8h6M17 16h6"/>',
  lock: '<rect x="4" y="11" width="16" height="10" rx="2"/><path d="M8 11V7a4 4 0 0 1 8 0v4"/>',
  unlock: '<rect x="4" y="11" width="16" height="10" rx="2"/><path d="M8 11V7a4 4 0 0 1 7.8-1.2"/>',
  more: '<circle cx="5" cy="12" r="1.2"/><circle cx="12" cy="12" r="1.2"/><circle cx="19" cy="12" r="1.2"/>',
  refresh: '<path d="M21 12a9 9 0 1 1-3-6.7L21 8"/><path d="M21 3v5h-5"/>',
  pencil: '<path d="M17 3a2.85 2.85 0 1 1 4 4L7.5 20.5 2 22l1.5-5.5Z"/>',
  plug: '<path d="M12 22v-5M9 8V2M15 8V2M18 8v5a6 6 0 0 1-12 0V8Z"/>',
  key: '<circle cx="7.5" cy="15.5" r="5.5"/><path d="m21 2-9.6 9.6M15.5 7.5l3 3L22 7l-3-3"/>',
  crown: '<path d="m2 6 4 11h12l4-11-6 5-4-7-4 7z"/><path d="M6 21h12"/>',
  users: '<path d="M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2"/><circle cx="9" cy="7" r="4"/><path d="M22 21v-2a4 4 0 0 0-3-3.87M16 3.13a4 4 0 0 1 0 7.75"/>',
  chevR: '<path d="m9 18 6-6-6-6"/>',
  chevD: '<path d="m6 9 6 6 6-6"/>',
  chevU: '<path d="m18 15-6-6-6 6"/>',
  arrowDown: '<path d="M12 5v14M19 12l-7 7-7-7"/>',
  folder: '<path d="M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.7-.9l-.8-1.2A2 2 0 0 0 7.9 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z"/>',
  folderOpen: '<path d="m6 14 1.5-2.9A2 2 0 0 1 9.2 10H20a2 2 0 0 1 1.9 2.5l-1.5 6A2 2 0 0 1 18.5 20H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h3.9a2 2 0 0 1 1.7.9l.8 1.2a2 2 0 0 0 1.7.9H18a2 2 0 0 1 2 2v2"/>',
  folderPlus: '<path d="M12 10v6M9 13h6"/><path d="M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.7-.9l-.8-1.2A2 2 0 0 0 7.9 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z"/>',
  star: '<path d="M12 2l3.1 6.3 6.9 1-5 4.9 1.2 6.8L12 17.8 5.8 21l1.2-6.8-5-4.9 6.9-1z"/>',
  history: '<path d="M3 12a9 9 0 1 0 3-6.7L3 8"/><path d="M3 3v5h5M12 7v5l3 2"/>',
  arrowUp: '<path d="m5 12 7-7 7 7M12 19V5"/>',
  play: '<path d="M7 5v14l11-7z"/>',
  crop: '<path d="M6 2v14a2 2 0 0 0 2 2h14"/><path d="M18 22V8a2 2 0 0 0-2-2H2"/>',
  external: '<path d="M14 4h6v6M20 4l-9 9"/><path d="M18 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5"/>',
  arrowLeft: '<path d="M19 12H5M12 19l-7-7 7-7"/>',
  square: '<rect x="6" y="6" width="12" height="12" rx="2"/>',
  copy: '<rect x="9" y="9" width="13" height="13" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/>',
  trash: '<path d="M3 6h18M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/>',
  search: '<circle cx="11" cy="11" r="7"/><path d="m21 21-4.3-4.3"/>',
  power: '<path d="M12 2v10M18.4 6.6a9 9 0 1 1-12.8 0"/>',
  message: '<path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z"/>',
  sparkle: '<path d="M12 3l1.9 5.1L19 10l-5.1 1.9L12 17l-1.9-5.1L5 10l5.1-1.9z"/><path d="M19 15l.8 2.2L22 18l-2.2.8L19 21l-.8-2.2L16 18l2.2-.8z"/>',
  zap: '<path d="M13 2 3 14h9l-1 8 10-12h-9l1-8z"/>',
  shield: '<path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z"/>',
  layers: '<path d="m12 2 10 5-10 5L2 7z"/><path d="m2 17 10 5 10-5M2 12l10 5 10-5"/>',
  check: '<path d="M20 6 9 17l-5-5"/>',
  download: '<path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4M7 10l5 5 5-5M12 15V3"/>',
  terminal: '<path d="m4 17 6-6-6-6M12 19h8"/>',
  alert: '<path d="M10.3 3.9 1.8 18a2 2 0 0 0 1.7 3h17a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0zM12 9v4M12 17h.01"/>',
  git: '<circle cx="6" cy="6" r="3"/><circle cx="6" cy="18" r="3"/><circle cx="18" cy="9" r="3"/><path d="M6 9v6M18 12c0 3-3 4-9 5"/>',
  paperclip: '<path d="m21.4 11.1-9.2 9.2a6 6 0 0 1-8.5-8.5l9.2-9.2a4 4 0 0 1 5.7 5.7l-9.2 9.2a2 2 0 0 1-2.8-2.8l8.5-8.5"/>',
  command: '<path d="M15 6v12a3 3 0 1 0 3-3H6a3 3 0 1 0 3 3V6a3 3 0 1 0-3 3h12a3 3 0 1 0-3-3"/>',
  bell: '<path d="M6 8a6 6 0 0 1 12 0c0 7 3 9 3 9H3s3-2 3-9M10.3 21a1.9 1.9 0 0 0 3.4 0"/>',
  logout: '<path d="M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4M16 17l5-5-5-5M21 12H9"/>',
  columns: '<rect x="3" y="3" width="18" height="18" rx="2"/><path d="M12 3v18"/>',
  file: '<path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"/><path d="M14 2v6h6"/>',
  globe: '<circle cx="12" cy="12" r="10"/><path d="M2 12h20M12 2a15 15 0 0 1 0 20M12 2a15 15 0 0 0 0 20"/>',
  panelRight: '<rect x="3" y="3" width="18" height="18" rx="2"/><path d="M15 3v18"/>',
  activity: '<path d="M22 12h-4l-3 9L9 3l-3 9H2"/>',
  clock: '<circle cx="12" cy="12" r="10"/><path d="M12 6v6l4 2"/>',
  bookmark: '<path d="m19 21-7-4-7 4V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2z"/>',
  branch: '<circle cx="6" cy="5" r="2.2"/><circle cx="6" cy="19" r="2.2"/><circle cx="18" cy="8" r="2.2"/><path d="M6 7.2v9.6M18 10.2c0 4.3-5.5 4.1-10.4 7"/>',
  plugMcp: '<path d="M12 22v-5M9 8V2M15 8V2M18 8v5a6 6 0 0 1-12 0V8Z"/>',
  sun: '<circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4"/>',
  moon: '<path d="M20.5 13.5A8.5 8.5 0 1 1 10.5 3.5a6.8 6.8 0 0 0 10 10z"/>',
  monitor: '<rect x="2" y="4" width="20" height="13" rx="2"/><path d="M8 21h8M12 17v4"/>',
  info: '<circle cx="12" cy="12" r="9"/><path d="M12 11v5M12 8h.01"/>',
  eye: '<path d="M2 12s3.6-7 10-7 10 7 10 7-3.6 7-10 7-10-7-10-7z"/><circle cx="12" cy="12" r="3"/>',
  list: '<path d="m3 6 1.5 1.5L7 5M3 13l1.5 1.5L7 12M11 6h10M11 13h10M11 19h10"/>',
  mic: '<rect x="9" y="2" width="6" height="12" rx="3"/><path d="M5 11a7 7 0 0 0 14 0M12 18v4"/>',
  wrench: '<path d="M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.8-3.8a6 6 0 0 1-7.9 7.9l-6.9 6.9a2.1 2.1 0 0 1-3-3l6.9-6.9a6 6 0 0 1 7.9-7.9z"/>',
};
const SVGNS = 'http://www.w3.org/2000/svg';
function ic(name, cls) {
  const s = document.createElementNS(SVGNS, 'svg');
  s.setAttribute('viewBox', '0 0 24 24');
  s.setAttribute('class', 'ic' + (cls ? ' ' + cls : ''));
  s.innerHTML = ICONS[name] || '';
  return s;
}
/** Teclas sueltas a partir de 'Ctrl N', 'Alt ← →'… */
const kbds = (keys, tip) => h('span', { class: 'kbds', tip }, keys.split(' ').map((k) => h('kbd', null, k)));
const ib = (icon, tip, onclick, cls = '') =>
  h('button', { class: 'ib ' + cls, type: 'button', tip, 'aria-label': tip, onclick: (e) => { e.stopPropagation(); onclick(e); } }, ic(icon));

const store = {
  get(k, d) { try { const v = localStorage.getItem('orq.' + k); return v == null ? d : JSON.parse(v); } catch { return d; } },
  set(k, v) { try { localStorage.setItem('orq.' + k, JSON.stringify(v)); } catch {} },
};

/** Pone el tema actual en <html>, en las terminales abiertas y en la ventana. */
function applyTheme() {
  const root = document.documentElement;
  const want = resolvedTheme();
  if (root.dataset.theme !== want) {
    root.classList.add('no-anim'); // todo cambia a la vez, sin transiciones a medias
    root.dataset.theme = want;
    requestAnimationFrame(() => requestAnimationFrame(() => root.classList.remove('no-anim')));
  }
  const theme = termTheme();
  for (const p of S.panes) for (const t of p.terms || []) if (t.term) t.term.options.theme = theme;
}
function setTheme(pref) {
  themePref = pref;
  store.set('theme', pref);
  window.orq?.setTheme?.(pref); // colorea también el marco, los diálogos y el fondo al abrir
  applyTheme();
}
themeMq.addEventListener('change', applyTheme);
window.orq?.setTheme?.(themePref); // por si la ventana aún no lo sabía

const now = () => Date.now() / 1000;
const base = (p) => (p || '').replace(/\/+$/, '').split('/').pop() || '/';
const labelOf = (list, v) => (list.find(([k]) => k === v) || [, v])[1];
const shortPath = (p) => (S.home && p && p.startsWith(S.home) ? '~' + p.slice(S.home.length) : p || '');
function ago(sec) {
  const d = now() - sec;
  if (d < 60) return 'ahora';
  if (d < 3600) return `hace ${Math.floor(d / 60)} min`;
  if (d < 86400) return `hace ${Math.floor(d / 3600)} h`;
  return `hace ${Math.floor(d / 86400)} d`;
}
function until(sec) {
  const d = sec - now();
  if (d <= 0) return 'reiniciado';
  const dd = Math.floor(d / 86400), hh = Math.floor((d % 86400) / 3600), mm = Math.floor((d % 3600) / 60);
  if (dd > 0) return `${dd} d ${hh} h`;
  if (hh > 0) return `${hh} h ${mm} min`;
  return `${mm} min`;
}
const fmtTok = (n) => (n >= 1e6 ? (n / 1e6).toFixed(1) + 'M' : n >= 1000 ? Math.round(n / 1000) + 'k' : String(n));
const plural = (n, s, p = s + 's') => `${n} ${n === 1 ? s : p}`;
const planLabel = (p) => String(p).replace(/^default_/, '').replace(/^claude_/, '').replace(/_/g, ' ').toUpperCase();

async function copy(text, msg = 'Copiado') {
  try {
    if (window.orq?.copy) await window.orq.copy(text);
    else await navigator.clipboard.writeText(text);
    toast(msg);
  } catch (e) {
    toast('No se pudo copiar: ' + e.message, 'err');
  }
}

// ================================================================ núcleo

async function rpc(method, body = {}, signal) {
  const r = await fetch(`/ui/rpc/${method}`, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify(body),
    signal,
  });
  if (r.status === 403) throw new Error('sin autorización: vuelve a abrir Orquesta');
  const j = await r.json();
  if (j.error) throw new Error(j.error);
  return j.ok;
}
/** Igual que rpc pero muestra el error como aviso y devuelve undefined. */
async function act(method, body, okMsg) {
  try {
    const v = await rpc(method, body);
    if (okMsg) toast(okMsg);
    return v ?? true;
  } catch (e) {
    toast(e.message, 'err');
    return undefined;
  }
}

const S = {
  accounts: [], sessions: [], history: [], defaults: { model: 'opus', effort: 'high', permission_mode: 'acceptEdits' },
  favorites: [], ocModels: [], ocLocal: [], sudo: false, hasCodex: false, hasAdapter: false, home: '', defaultAccount: null,
  filter: store.get('filter', null), query: '', accCards: new Set(store.get('accCards', [])),
  kids: {}, kidsOpen: new Set(store.get('kidsOpen', [])), drafts: {}, opening: null, buffer: [], refreshing: false,
  // sesiones que terminaron sin que las vieras (bandeja de atención)
  unread: new Set(store.get('unread', [])),
  closeMode: store.get('closeMode', 'ask'),
  groupBy: store.get('groupBy', 'date'),
  git: {}, // cwd -> estado de git
  gitScope: {}, gitMsg: {}, // por sesión: qué cambios se ven y el mensaje de commit a medias
  notes: store.get('notes', {}), // por sesión: comentarios sobre el diff sin mandar
  reviews: {}, // por sesión: revisión en curso
  pr: {}, // por sesión: {pr, at, error}
  files: {}, // cwd -> {t, list} para las menciones con @
};
const saveUnread = () => store.set('unread', [...S.unread]);

// ---------------------------------------------------------------- paneles (vista dividida)
// Cada panel muestra una sesión. S.current, S.view, S.chat… apuntan al panel activo; para pintar
// otro panel se usa withPane(i, fn), que lo vuelve activo mientras dura fn (todo síncrono).
function newPane() {
  return {
    sid: null, chat: null, view: null, commands: [], attach: [], opening: null, buffer: [],
    side: store.get('side', null), termOpen: store.get('termOpen', false), terms: [], termActive: null,
    el: h('div', { class: 'pane' }),
  };
}
S.panes = [newPane()];
S.active = 0;
for (const k of ['view', 'chat', 'commands', 'attach']) {
  Object.defineProperty(S, k, {
    get: () => S.panes[S.active]?.[k],
    set: (v) => { S.panes[S.active][k] = v; },
  });
}
Object.defineProperty(S, 'current', {
  get: () => S.panes[S.active]?.sid ?? null,
  set: (v) => { S.panes[S.active].sid = v; },
});
const P = () => S.panes[S.active];
/** ¿Esta sesión está a la vista en algún panel? */
const shown = (id) => S.panes.some((p) => p.sid === id);
function withPane(i, fn) {
  const prev = S.active;
  S.active = i;
  try { return fn(); } finally { S.active = prev; }
}
function forPanesShowing(id, fn) {
  S.panes.forEach((p, i) => { if (p.sid === id && p.view) withPane(i, fn); });
}
function setActive(i) {
  if (S.active === i || !S.panes[i]) return;
  S.active = i;
  S.panes.forEach((p, k) => p.el.classList.toggle('active', k === i));
  updateTitleBadge();
  scheduleSide();
}
function layoutPanes() {
  const box = h('div', { class: 'panes' + (S.panes.length > 1 ? ' split' : '') }, S.panes.map((p) => p.el));
  S.panes.forEach((p, i) => {
    p.el.classList.toggle('active', i === S.active);
    if (!p.el._wired) {
      p.el._wired = true;
      const act = () => setActive(S.panes.indexOf(p));
      p.el.addEventListener('mousedown', act, true);
      p.el.addEventListener('focusin', act);
      p.el.addEventListener('dragenter', act, true);
    }
  });
  fill($('#main'), box);
}
/** Divide la vista (o la une). Al dividir, el panel nuevo queda activo. */
function toggleSplit(force) {
  const want = force ?? S.panes.length === 1;
  if (want && S.panes.length === 1) {
    S.panes.push(newPane());
    S.active = 1;
    layoutPanes();
    renderMain();
  } else if (!want && S.panes.length > 1) {
    closePane(S.panes.length - 1 === S.active && !S.panes[S.active].sid ? S.active : 1);
  }
  store.set('split', S.panes.length > 1);
}
function closePane(i) {
  if (S.panes.length < 2) return;
  const p = S.panes[i];
  detachTerms(p);
  S.panes.splice(i, 1);
  S.active = 0;
  layoutPanes();
  if (!S.current) renderMain();
  updateTitleBadge();
  scheduleSide();
}
/** Abre una sesión en el otro panel (dividiendo la vista si hace falta). */
async function openInOtherPane(id) {
  if (S.panes.length === 1) {
    S.panes.push(newPane());
    layoutPanes();
  }
  const other = S.active === 0 ? 1 : 0;
  setActive(other);
  await select(id);
  store.set('split', true);
}

const acc = (id) => S.accounts.find((a) => a.id === id);
const isAcpAcc = (a) => a && (a.auth === 'opencode' || a.auth === 'codex');
const accColor = (id) => acc(id)?.color || 'var(--none)';
const accLabel = (id) => acc(id)?.label || id || '—';
const session = (id) => S.sessions.find((s) => s.id === id);
function sessTitle(s) {
  if (s.opts?.name) return s.opts.name;
  if (s.autoTitle) return s.autoTitle;
  const eng = s.opts?.engine_id;
  const hit = S.history.find((x) => x.id === s.id || (eng && x.id === eng));
  if (hit) return hit.name || hit.title;
  const kid = Object.values(S.kids).flatMap((k) => k.list).find((k) => k.id === s.id);
  if (kid) return kid.title;
  return base(s.opts?.cwd || s.id);
}
function agentName(s) {
  const a = acc(s.opts.account);
  if (isAcpAcc(a)) {
    const m = s.opts.model || (s.configOptions || []).find((c) => c.id === 'model')?.currentValue;
    return m ? m.split('/').pop() : a.label;
  }
  return 'Claude · ' + labelOf(MODELS, s.opts.model || 'opus');
}
const agentColor = (s) => accColor(s.opts.account); // el color identifica la cuenta

// ================================================================ avisos, menús, modales, ayudas

function toast(text, kind = 'info') {
  const [icon, c] = { info: ['info', 'var(--weak)'], warn: ['bell', 'var(--warn)'], err: ['alert', 'var(--bad)'] }[kind];
  const t = h('div', { class: 'toast', role: kind === 'err' ? 'alert' : 'status', vars: { '--c': c } }, ic(icon), h('span', { class: 'selectable' }, text));
  $('#toasts').append(t);
  const life = kind === 'err' ? 8000 : 4000;
  setTimeout(() => { t.classList.add('out'); setTimeout(() => t.remove(), 170); }, life);
  t.onclick = () => t.remove();
}

function notify(title, body, sid) {
  if (document.hasFocus() && sid === S.current) return;
  window.orq?.notify?.(title, body, sid);
}

let tipEl = null, tipTimer = 0;
document.addEventListener('mouseover', (e) => {
  const t = e.target.closest?.('[data-tip]');
  clearTimeout(tipTimer);
  if (tipEl && (!t || tipEl._for !== t)) { tipEl.remove(); tipEl = null; }
  if (!t || tipEl) return;
  tipTimer = setTimeout(() => {
    if (!t.isConnected) return;
    tipEl = h('div', { class: 'tip-pop' }, t.dataset.tip);
    tipEl._for = t;
    document.body.append(tipEl);
    const r = t.getBoundingClientRect();
    const w = tipEl.offsetWidth, hh = tipEl.offsetHeight;
    let x = Math.min(Math.max(8, r.left + r.width / 2 - w / 2), innerWidth - w - 8);
    let y = r.bottom + 6;
    if (y + hh > innerHeight - 8) y = r.top - hh - 6;
    tipEl.style.left = x + 'px';
    tipEl.style.top = y + 'px';
  }, 450);
});
document.addEventListener('mousedown', () => { clearTimeout(tipTimer); if (tipEl) { tipEl.remove(); tipEl = null; } }, true);

let pop = null;
function closePop() {
  if (!pop) return;
  pop.el.remove();
  pop.anchor?.classList?.remove('keep');
  pop.onClose?.();
  pop = null;
}
/**
 * Menú flotante. `at` es un elemento (se abre debajo) o {x, y}.
 * items: {label, icon, dot, desc, check, danger, run} | '-' | {head}
 */
function popMenu(at, items, opts = {}) {
  if (pop && at instanceof Element && pop.anchor === at) return closePop();
  closePop();
  const el = h('div', { class: 'pop', role: 'menu' });
  const list = h('div');
  const render = (q = '') => {
    fill(list);
    const ql = q.toLowerCase();
    for (const it of items) {
      if (it === '-') { if (!ql) list.append(h('div', { class: 'sep' })); continue; }
      if (it.head) { if (!ql) list.append(h('div', { class: 'head' }, it.head)); continue; }
      if (ql && !(it.label + ' ' + (it.desc || '')).toLowerCase().includes(ql)) continue;
      list.append(
        h('button', { class: 'mi' + (it.danger ? ' danger' : ''), type: 'button', role: 'menuitem', onclick: () => { closePop(); it.run(); } },
          it.check !== undefined ? h('span', { class: 'check' }, it.check ? ic('check') : null) : null,
          it.icon ? ic(it.icon) : null,
          it.dot ? h('span', { class: 'dot', vars: { '--c': it.dot } }) : null,
          h('span', { class: 'ellipsis' }, it.label),
          it.desc ? h('span', { class: 'desc' }, it.desc) : null),
      );
    }
    if (!list.children.length) list.append(h('div', { class: 'empty' }, 'Sin resultados'));
  };
  const searchable = items.filter((i) => i.label).length > 12;
  if (searchable) {
    const inp = h('input', { class: 'inp', placeholder: 'Filtrar…', oninput: () => render(inp.value) });
    inp.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') list.querySelector('.mi')?.click();
    });
    el.append(inp);
    setTimeout(() => inp.focus(), 0);
  }
  el.append(list);
  render();
  if (opts.width) el.style.minWidth = opts.width + 'px';
  document.body.append(el);
  const r = at instanceof Element ? at.getBoundingClientRect() : { left: at.x, right: at.x, top: at.y, bottom: at.y };
  const w = el.offsetWidth, hh = el.offsetHeight;
  let x = opts.align === 'right' ? r.right - w : r.left;
  x = Math.min(Math.max(8, x), innerWidth - w - 8);
  let y = r.bottom + 4;
  if (y + hh > innerHeight - 8) y = Math.max(8, r.top - hh - 4);
  el.style.left = x + 'px';
  el.style.top = y + 'px';
  if (at instanceof Element) at.classList.add('keep');
  pop = { el, anchor: at instanceof Element ? at : null, onClose: opts.onClose };
}
document.addEventListener('mousedown', (e) => {
  if (pop && !pop.el.contains(e.target) && !(pop.anchor && pop.anchor.contains(e.target))) closePop();
}, true);
window.addEventListener('resize', closePop);
window.addEventListener('blur', closePop);

const modals = [];
function modal({ title, body, foot, width = 460, onClose }) {
  closePop();
  const bd = h('div', { class: 'backdrop' });
  const close = () => {
    if (!bd.isConnected) return;
    bd.remove();
    const i = modals.indexOf(close);
    if (i >= 0) modals.splice(i, 1);
    onClose?.();
  };
  const m = h('div', { class: 'modal', role: 'dialog', vars: { '--w': width + 'px' } },
    h('div', { class: 'modal-head' }, h('h2', null, title), h('div', { class: 'grow' }), ib('x', 'Cerrar (Esc)', close)),
    h('div', { class: 'modal-body' }, body),
    foot ? h('div', { class: 'modal-foot' }, foot) : null);
  bd.append(m);
  bd.addEventListener('mousedown', (e) => { if (e.target === bd) bd._down = true; });
  bd.addEventListener('mouseup', (e) => { if (e.target === bd && bd._down) close(); bd._down = false; });
  document.body.append(bd);
  modals.push(close);
  setTimeout(() => (m.querySelector('[autofocus]') || m.querySelector('input:not([type=hidden]), textarea'))?.focus(), 30);
  return { close, el: m };
}
const footer = (okLabel, onOk, { danger = false, left = null, cancel = 'Cancelar', onCancel } = {}) => {
  const ok = h('button', { class: 'btn ' + (danger ? 'danger solid' : 'primary'), type: 'button', onclick: onOk }, okLabel);
  return [left ? h('div', { class: 'left' }, left) : null, cancel ? h('button', { class: 'btn ghost', type: 'button', onclick: onCancel }, cancel) : null, ok];
};

/** Selector con menú: muestra el valor actual y abre la lista al hacer clic. */
function dropdown(list, value, onPick, { icon, width } = {}) {
  const b = h('button', { class: 'select', type: 'button', style: width ? `width:${width}px` : null },
    icon ? ic(icon) : null, h('span', null, labelOf(list, value) || '—'), ic('chevD'));
  b.onclick = () => popMenu(b, list.map(([k, l]) => ({ label: l, check: k === value, run: () => onPick(k) })), { width: b.offsetWidth });
  return b;
}
const toggleRow = (label, on, onChange, sub) =>
  h('div', { class: 'toggle-row', role: 'switch', 'aria-checked': String(on), tabindex: '0', onclick: () => onChange(!on), onkeydown: (e) => { if (e.key === ' ' || e.key === 'Enter') { e.preventDefault(); onChange(!on); } } },
    h('span', { class: 'switch' + (on ? ' on' : '') }), h('span', null, label, sub ? h('div', { class: 'help' }, sub) : null));

// ================================================================ eventos del núcleo

let ws = null;
function connect() {
  ws = new WebSocket(`ws://${location.host}/ui/ws`);
  ws.onopen = () => { $('#conn').hidden = true; loadState(); };
  ws.onmessage = (e) => { try { onEvent(JSON.parse(e.data)); } catch (err) { console.error(err); } };
  ws.onclose = () => { $('#conn').hidden = false; setTimeout(connect, 1200); };
}

function upsertSession(s) {
  const i = S.sessions.findIndex((x) => x.id === s.id);
  const prev = i >= 0 ? S.sessions[i] : null;
  if (i >= 0) S.sessions[i] = s;
  else S.sessions.unshift(s);
  return prev;
}

function onEvent(m) {
  switch (m.t) {
    case 'session': {
      const s = m.s;
      const prev = upsertSession(s);
      const was = prev?.status, st = s.status;
      if (was !== st) {
        if (st === 'permission') {
          const t = sessTitle(s);
          if (s.id !== S.current) toast(`«${t}» pide permiso`, 'warn');
          notify('Orquesta: pide permiso', `«${t}» quiere ${s.pending?.[0]?.title || `usar ${s.pending?.[0]?.tool || 'una herramienta'}`}`, s.id);
        }
        if (was === 'working' && st === 'idle') {
          loadHistory(isAcpAcc(acc(s.opts.account)));
          if (!s.opts.parent) notify('Orquesta', `«${sessTitle(s)}» terminó`, s.id);
          if (!shown(s.id) || !document.hasFocus()) { S.unread.add(s.id); saveUnread(); }
          forPanesShowing(s.id, () => refreshGit());
          bumpPreview(s.id);
        }
      }
      if (s.opts.parent) {
        delete S.kids[s.opts.parent];
        forPanesShowing(s.opts.parent, renderTasks);
      }
      forPanesShowing(s.id, updateCurrent);
      if (JSON.stringify([prev?.setup, prev?.opts.pr]) !== JSON.stringify([s.setup, s.opts.pr])) {
        if (s.setup?.status === 'error' && prev?.setup?.status === 'running') toast(`Falló la preparación del worktree de «${sessTitle(s)}»`, 'err');
        forPanesShowing(s.id, () => { if (P().side === 'git') renderGitPanel(); });
      }
      scheduleSide();
      break;
    }
    case 'ev':
      S.panes.forEach((p, i) => {
        if (p.opening) { p.buffer.push(m); return; }
        if (p.sid !== m.sid || !p.chat) return;
        p.chat.push(m.ev, true);
        // tras cada herramienta (editar, escribir, comandos) los cambios de git pueden variar
        const c = m.ev?.message?.content;
        if (m.ev.type === 'user' && Array.isArray(c) && c.some((b) => b.type === 'tool_result')) { withPane(i, () => refreshGit(700)); bumpPreview(m.sid); }
      });
      break;
    case 'usage': {
      const a = acc(m.account);
      if (a) { a.usage = m.usage; scheduleSide(); }
      break;
    }
    case 'accounts': reloadAccounts(); break;
    case 'history': loadHistory(); refreshKids(); break;
    case 'branches':
      S.panes.forEach((p, i) => {
        if (!p.chat) return;
        refreshMarks(p);
        if (p.side === 'branches') withPane(i, renderSidePanel);
      });
      loadHistory();
      break;
    case 'commands':
      S.panes.forEach((p) => { if (p.sid === m.sid) p.commands = mapCommands(m.commands); });
      break;
    case 'sudo': S.sudo = !!m.unlocked; scheduleSide(); S.panes.forEach((p, i) => p.view && withPane(i, renderToolbar)); break;
    case 'login': S.loginDone?.(m); if (!S.loginDone) toast(m.ok ? `«${accLabel(m.account)}» vuelve a tener sesión` : `No se pudo iniciar sesión: ${m.error}`, m.ok ? 'info' : 'err'); break;
    case 'terms': S.loginTerms?.(m.owner); S.panes.forEach((p, i) => { if (p.sid === m.owner && p.termOpen) withPane(i, () => syncTerms()); }); break;
    case 'sudo_needed': {
      const s = session(m.sid);
      const who = s ? sessTitle(s) : null;
      toast(`«${who || 'Una sesión'}» necesita sudo`, 'warn');
      notify('Orquesta: sudo', `«${who || 'Una sesión'}» quiere usar sudo`, m.sid);
      if (!modals.length) sudoModal(who);
      break;
    }
    case 'closed':
      S.sessions = S.sessions.filter((s) => s.id !== m.sid);
      if (S.unread.delete(m.sid)) saveUnread();
      S.panes.forEach((p, i) => { if (p.sid === m.sid) withPane(i, () => { detachTerms(p); S.current = null; renderMain(); }); });
      scheduleSide();
      break;
    case 'outbox':
      S.outbox = m.pending;
      if (m.added) {
        if (!S.inboxLoad) toast(`Respuesta para «${m.added.title}» lista para aprobar`);
        notify('Orquesta: mensaje por aprobar', `Para ${m.added.title}`, m.added.sid);
      }
      S.inboxLoad?.();
      S.panes.forEach((p, i) => p.view && withPane(i, renderToolbar));
      scheduleSide();
      break;
    case 'voice': S.voiceEvent?.(m); break;
    case 'pr': {
      if (m.pr) S.pr[m.sid] = { ...S.pr[m.sid], pr: m.pr, at: now(), error: null };
      const s = session(m.sid);
      for (const n of m.news || []) {
        const bad = /fall|no se pudo|dejé/.test(n);
        toast(s ? `${n} · «${sessTitle(s)}»` : n, bad ? 'warn' : 'info');
        notify('Orquesta', n, m.sid);
      }
      renderPr(m.sid);
      forPanesShowing(m.sid, renderHeader);
      break;
    }
    case 'diag':
      S.diagEvent?.(m);
      if (m.state === 'done') {
        S.diag = m.result;
        if (m.broken?.length) {
          if (!S.diagEvent) toast(`Dejó de funcionar: ${m.broken.join(' · ')}`, 'err');
          notify('Orquesta: algo dejó de funcionar', m.broken.join(' · '));
        }
        scheduleSide();
      }
      break;
    case 'resync': loadState(); break;
  }
}

const mapCommands = (cmds) => (cmds || []).map((c) => ['/' + (c.name || ''), c.description || '']);

async function loadState() {
  try {
    const st = await rpc('state');
    Object.assign(S, {
      accounts: st.accounts, sessions: st.sessions, sudo: st.sudo, defaults: st.defaults, favorites: st.favorites,
      ocModels: st.ocModels, ocLocal: st.ocLocal || [], hasCodex: st.hasCodex, hasAdapter: st.hasAdapter, home: st.home, defaultAccount: st.defaultAccount,
      mcpServers: st.mcpServers, prompts: st.prompts, schedules: st.schedules,
      remote: st.remote, remoteSeen: st.remoteSeen, service: st.service, outbox: st.outbox, diag: st.diag,
    });
    if (S.filter && !acc(S.filter)) S.filter = null;
    renderSide();
    S.panes.forEach((p, i) => withPane(i, () => {
      if (S.current && !session(S.current)) { S.current = null; renderMain(); }
      else if (S.current) updateCurrent();
    }));
    loadHistory();
  } catch (e) {
    toast(e.message, 'err');
  }
}

let accTimer = 0;
function reloadAccounts() {
  clearTimeout(accTimer);
  accTimer = setTimeout(async () => {
    try {
      const st = await rpc('state');
      Object.assign(S, { accounts: st.accounts, ocModels: st.ocModels, ocLocal: st.ocLocal || [], hasCodex: st.hasCodex, hasAdapter: st.hasAdapter, defaultAccount: st.defaultAccount, favorites: st.favorites });
      scheduleSide();
      S.panes.forEach((p, i) => p.view && withPane(i, renderToolbar));
    } catch {}
  }, 120);
}

let histTimer = 0, histSeq = 0;
function loadHistory(full = false, delay = 150) {
  clearTimeout(histTimer);
  histTimer = setTimeout(async () => {
    const seq = ++histSeq;
    try {
      const rows = await rpc('history', { q: S.query, full, limit: 600 });
      if (seq !== histSeq) return;
      S.history = rows;
      scheduleSide();
      S.panes.forEach((p, i) => withPane(i, () => {
        if (S.current) renderHeader();
        else if (rows.length || !p.el.querySelector('.rcard')) renderMain();
      }));
    } catch (e) {
      toast(e.message, 'err');
    }
  }, delay);
}

async function refreshUsage(account) {
  if (!account) { S.refreshing = true; scheduleSide(); }
  const errs = await act('refresh_usage', account ? { account } : {});
  if (!account) { S.refreshing = false; scheduleSide(); }
  for (const e of errs || []) toast(e, 'err');
}

// ================================================================ barra lateral

let sideQueued = false;
function scheduleSide() {
  if (sideQueued) return;
  sideQueued = true;
  requestAnimationFrame(() => { sideQueued = false; renderSide(); });
}

const diagBad = () => (S.diag?.checks || []).filter((c) => c.status === 'fail').length;

function renderSide() {
  fill($('#top-actions'), 
    S.sudo
      ? ib('unlock', 'sudo desbloqueado: clic para bloquear y olvidar la contraseña', async () => { await act('sudo_lock', {}, 'sudo bloqueado: contraseña olvidada'); }, 'on')
      : ib('lock', 'Desbloquear sudo', () => sudoModal()),
    h('span', { class: 'ib-wrap' }, ib('mail', S.outbox ? `Mensajes: ${plural(S.outbox, 'respuesta')} por aprobar` : 'Mensajes: correo y WhatsApp', inboxModal, S.outbox ? 'on' : ''), S.outbox ? h('i', { class: 'ib-n' }, S.outbox) : null),
    ib('activity', diagBad() ? `Diagnóstico: ${plural(diagBad(), 'problema')}` : 'Diagnóstico: ver si todo funciona', diagModal, diagBad() ? 'alert' : ''),
    ib('clock', 'Tareas programadas', schedulesModal, (S.schedules || []).some((x) => x.enabled) ? 'on' : ''),
    ib('sliders', 'Ajustes', settingsModal),
  );
  renderAccounts();
  renderChips();
  renderAttention();
  renderOpen();
  renderHist();
}

function meterParts(w) {
  const f = w?.utilization;
  const pct = f == null ? null : Math.round(f * 100);
  const cls = pct == null ? '' : pct >= 95 ? ' bad' : pct >= 80 ? ' warn' : '';
  return { pct, bar: h('div', { class: 'bar' + cls }, h('i', { style: `width:${pct ?? 0}%` })), txt: pct == null ? '—' : pct + '%' };
}
const meterTip = (label, w) => (w?.resetsAt ? `${label}: se reinicia en ${until(w.resetsAt)}` : `${label}: sin datos, actualiza el uso`);
function meter(label, w) {
  const m = meterParts(w);
  return h('div', { class: 'meter', tip: meterTip(label, w) },
    h('span', null, label), m.bar, h('span', { class: 'pct' }, m.txt),
    h('span', { class: 'until' }, w?.resetsAt ? until(w.resetsAt) : ''));
}
function miniMeter(label, w) {
  const m = meterParts(w);
  return h('div', { class: 'minim', tip: meterTip(label, w) }, m.bar, h('span', null, m.txt));
}

/** Acciones de una cuenta: [icono, texto, qué hace]. Son los botones de la tarjeta y su menú. */
function accActions(a) {
  const add = ['plus', 'Nueva sesión con esta cuenta', () => newSessionModal(a.id)];
  const edit = ['pencil', 'Editar cuenta', () => accountModal(a)];
  if (a.auth === 'opencode') {
    return [add,
      ['plug', 'Conectar proveedores (ChatGPT, DeepSeek, OpenRouter, Ollama…)', providersModal],
      ['refresh', 'Volver a leer modelos y conversaciones', () => { loadHistory(true, 0); toast('Leyendo modelos de opencode…'); }]];
  }
  if (a.auth === 'codex') return [add, ['key', 'Iniciar sesión con ChatGPT', () => terminal({ what: 'codex_login', id: a.id }, 'Inicia sesión con tu cuenta ChatGPT en la terminal')], edit];
  const login = ['key', 'Volver a iniciar sesión', () => loginModal(a)];
  return [add, ['refresh', 'Actualizar uso', () => refreshUsage(a.id)], ['activity', 'Historial de uso (7 días)', () => usageModal(a)], login, edit];
}

/** Tarjeta de cuenta: plegada es una línea con sus medidores; abierta muestra correo, plan y reinicios. */
function accCard(a) {
  const open = S.accCards.has(a.id);
  const flip = () => { if (open) S.accCards.delete(a.id); else S.accCards.add(a.id); store.set('accCards', [...S.accCards]); renderAccounts(); };
  const u = a.usage || {};
  const codex = a.auth !== 'codex' ? null
    : !S.hasCodex ? ['Falta el CLI de Codex', 'var(--bad)'] : !S.hasAdapter ? ['Falta el adaptador codex-acp', 'var(--warn)']
      : !a.logged ? ['Sin sesión: inicia con ChatGPT', 'var(--warn)'] : ['Sesión iniciada', 'var(--ok)'];
  const models = a.auth === 'opencode' ? (S.ocModels.length ? plural(S.ocModels.length, 'modelo') : 'leyendo…') : null;
  const acts = accActions(a);
  const menu = (at) => popMenu(at, [{ head: a.label }, ...acts.map(([icon, label, run]) => ({ icon, label: label.replace(/ \(.*/, ''), run }))], { align: at instanceof Element ? 'right' : 'left' });
  const more = open ? null : ib('more', 'Acciones de la cuenta', () => menu(more), 'sm');
  const head = h('div', { class: 'acc-head', tabindex: '0', role: 'button', 'aria-expanded': String(open), onclick: flip, onkeydown: (e) => { if (e.target === head && (e.key === 'Enter' || e.key === ' ')) { e.preventDefault(); flip(); } } },
    h('span', { class: 'dot' }), h('span', { class: 'acc-name ellipsis' }, a.label),
    a.isDefault ? h('span', { class: 'acc-star', tip: 'Cuenta principal' }, '★') : null,
    a.running > 0 ? h('span', { class: 'acc-live', tip: plural(a.running, 'sesión activa', 'sesiones activas') }, h('span', { class: 'dot', vars: { '--c': 'var(--run)' } }), open ? plural(a.running, 'activa') : a.running) : null,
    open ? null : codex ? h('span', { class: 'acc-mini text', style: `color:${codex[1]}` }, a.logged && S.hasAdapter ? 'lista' : 'sin conectar')
      : a.loggedOut ? h('button', { class: 'acc-mini text acc-relogin', type: 'button', tip: 'La sesión caducó: inicia sesión de nuevo', onclick: (e) => { e.stopPropagation(); loginModal(a); } }, ic('key'), 'Iniciar sesión')
      : models ? h('span', { class: 'acc-mini text' }, models)
        : u.fiveHour?.utilization == null && u.sevenDay?.utilization == null ? h('span', { class: 'acc-mini text' }, 'sin datos')
        : h('span', { class: 'acc-mini' }, miniMeter('Ventana de 5 h', u.fiveHour), miniMeter('Semana', u.sevenDay)),
    h('div', { class: 'acc-actions' }, open ? acts.map(([icon, label, run]) => ib(icon, label, run, 'sm')) : more));
  const el = h('div', { class: 'acc' + (open ? ' open' : ''), vars: { '--c': a.color } }, head);
  el.addEventListener('contextmenu', (e) => { e.preventDefault(); menu({ x: e.clientX, y: e.clientY }); });
  if (!open) return el;
  if (models) {
    const provs = [...new Set(S.ocModels.map((m) => m.split('/')[0]))];
    append(el, [h('div', { class: 'acc-sub', tip: S.ocModels.join('\n').slice(0, 1200) }, h('span', { class: 'ellipsis' }, [models, ...provs].join(' · ')), h('span', { class: 'badge' }, 'Otros'))]);
  } else if (codex) {
    append(el, [
      h('div', { class: 'acc-sub' }, h('span', { class: 'ellipsis' }, a.email || 'cuenta ChatGPT'), h('span', { class: 'badge' }, 'Codex')),
      h('div', { class: 'acc-state' }, h('span', { class: 'dot', vars: { '--c': codex[1] } }), h('span', { style: `color:${codex[1]}` }, codex[0]),
        !S.hasAdapter || !S.hasCodex ? h('button', { class: 'btn small', type: 'button', onclick: () => terminal({ what: 'install_codex' }, 'Al terminar en la terminal, Codex queda listo') }, 'Instalar') : null)]);
  } else {
    append(el, [
      h('div', { class: 'acc-sub' },
        h('span', { class: 'ellipsis' }, a.email || (a.auth === 'token' ? 'token (sin correo)' : 'sin verificar')),
        a.plan ? h('span', { class: 'badge' }, planLabel(a.plan)) : null),
      a.loggedOut ? h('div', { class: 'acc-state' }, h('span', { class: 'dot', vars: { '--c': 'var(--warn)' } }), h('span', { style: 'color:var(--warn)' }, 'Sesión caducada'),
        h('button', { class: 'btn small', type: 'button', onclick: () => loginModal(a) }, ic('key'), 'Iniciar sesión')) : null,
      meter('5 h', u.fiveHour), meter('Semana', u.sevenDay)]);
  }
  return el;
}

function renderAccounts() {
  const box = $('#accounts');
  const top = box.scrollTop;
  const any = S.accounts.some((a) => S.accCards.has(a.id));
  const toggle = h('button', { class: 'toggle' + (any ? '' : ' closed'), type: 'button', tip: any ? 'Plegar las cuentas' : 'Ver el detalle de las cuentas', onclick: () => {
    S.accCards = new Set(any ? [] : S.accounts.map((a) => a.id));
    store.set('accCards', [...S.accCards]);
    renderAccounts();
  } }, ic('chevD'), 'Cuentas');
  fill(box,
    h('div', { class: 'sec-title' }, toggle, h('div', { class: 'grow' }),
      h('button', { class: 'link-btn', type: 'button', disabled: S.refreshing, tip: 'Consulta el uso de todas las cuentas de Claude (una petición mínima con Haiku)', onclick: () => refreshUsage() }, ic('refresh'), S.refreshing ? 'Actualizando…' : 'Uso'),
      h('button', { class: 'link-btn', type: 'button', tip: 'Añadir una cuenta', onclick: () => accountModal() }, ic('plus'), 'Añadir')),
    S.accounts.map(accCard),
    !S.accounts.length ? h('div', { class: 'empty' }, 'Añade tu primera cuenta para empezar.') : null,
  );
  box.scrollTop = top;
}

function renderChips() {
  const chip = (id, label, color) => h('button', {
    class: 'chip' + (S.filter === id ? ' on' : ''), type: 'button', tip: id ? 'Ver solo las conversaciones de esta cuenta' : null,
    onclick: () => { S.filter = S.filter === id || !id ? null : id; store.set('filter', S.filter); renderChips(); renderOpen(); renderHist(); },
  }, color ? h('span', { class: 'dot', vars: { '--c': color } }) : null, label);
  fill($('#chips'), S.accounts.length > 1 ? [chip(null, 'Todas'), S.accounts.map((a) => chip(a.id, a.label, a.color))] : []);
}

const pass = (account) => !S.filter || account === S.filter;

/** Marca de una sesión: el color es la cuenta; la forma, el estado. */
function mark(status, color) {
  if (status === 'working') return h('span', { class: 'mark' }, h('span', { class: 'eq', vars: { '--c': color } }, h('i'), h('i'), h('i')));
  if (status === 'permission') return h('span', { class: 'mark', vars: { '--c': 'var(--warn)' } }, ic('shield'));
  if (status === 'error') return h('span', { class: 'mark', vars: { '--c': 'var(--bad)' } }, ic('alert'));
  return h('span', { class: 'mark' }, h('span', { class: 'dot', vars: { '--c': color } }));
}

function row({ sel, color, title, crown, sub, status, onClick, onClose, onDelete, onMenu, closeTip, unread, badge }) {
  const r = h('div', { class: 'row' + (sel ? ' sel' : '') + (unread ? ' unread' : ''), tabindex: '0', onclick: onClick, onkeydown: (e) => { if (e.key === 'Enter') onClick(); } });
  const [stLabel, stColor] = status ? STATUS[status] || STATUS.stopped : [];
  r.append(
    mark(status, color),
    h('div', { class: 'main' },
      h('div', { class: 'title' }, crown ? h('span', { class: 'crown' }, ic('crown')) : null, h('span', null, title)),
      h('div', { class: 'sub' }, badge ? h('span', { class: 'branch' }, ic('git'), badge) : null, sub)),
    h('div', { class: 'tail' },
      unread ? h('span', { class: 'unread-dot', tip: 'Terminó y aún no lo has visto' }) : null,
      status && status !== 'stopped' && status !== 'idle' ? h('span', { class: 'st', vars: { '--c': stColor } }, stLabel) : null,
      onMenu ? (() => { const b = ib('more', 'Más opciones', (e) => onMenu(b), 'sm hover-only'); return b; })() : null,
      onDelete ? ib('trash', 'Eliminar…', onDelete, 'sm') : null,
      onClose ? ib('x', closeTip || 'Cerrar', onClose, 'sm hover-only') : null),
  );
  if (onMenu) r.addEventListener('contextmenu', (e) => { e.preventDefault(); onMenu({ x: e.clientX, y: e.clientY }); });
  return r;
}

/** Sesiones que necesitan algo de ti: permisos, sudo, errores y las que terminaron sin que las vieras. */
function attentionList() {
  const out = [];
  for (const s of S.sessions) {
    let why = null, kind = null;
    if (s.status === 'permission') { why = `pide permiso: ${s.pending?.[0]?.title || s.pending?.[0]?.tool || 'herramienta'}`; kind = 'permission'; }
    else if (s.sudoWaiting) { why = 'espera la contraseña de sudo'; kind = 'permission'; }
    else if (s.status === 'error') { why = 'se detuvo con un error'; kind = 'error'; }
    else if (S.unread.has(s.id) && !shown(s.id)) { why = 'terminó'; kind = 'idle'; }
    if (why) out.push({ s, why, kind });
  }
  const rank = { permission: 0, error: 1, idle: 2 };
  return out.sort((a, b) => rank[a.kind] - rank[b.kind]);
}

function updateTitleBadge() {
  const n = attentionList().length;
  const cur = session(S.current);
  document.title = (n ? `(${n}) ` : '') + (cur ? `${sessTitle(cur)} — Orquesta` : 'Orquesta');
}

function renderAttention() {
  const list = attentionList().filter(({ s }) => pass(s.opts.account));
  updateTitleBadge();
  fill($('#attn'),
    list.length ? h('div', { class: 'sec-title attn-title' }, h('span', { class: 'attn-count' }, list.length), 'Requieren tu atención',
      h('div', { class: 'grow' }), kbds('Ctrl J', 'Ir a la siguiente')) : null,
    list.map(({ s, why, kind }) => {
      const parent = s.opts.parent ? session(s.opts.parent) : null;
      return row({
        color: accColor(s.opts.account), title: sessTitle(s), status: kind === 'idle' ? null : s.status,
        sub: `${parent ? `tarea de «${sessTitle(parent)}» · ` : ''}${why}`,
        unread: kind === 'idle', sel: shown(s.id),
        onClick: () => select(s.id),
        onClose: kind === 'idle' ? () => { S.unread.delete(s.id); saveUnread(); scheduleSide(); } : null, closeTip: 'Marcar como vista',
      });
    }),
  );
}

function renderOpen() {
  const ids = new Set(S.sessions.map((s) => s.id));
  const live = S.sessions.filter((s) => pass(s.opts.account) && !(s.opts.parent && ids.has(s.opts.parent)));
  const parents = new Set(S.panes.map((p) => session(p.sid)?.opts.parent).filter(Boolean));
  fill($('#open'),
    live.length ? h('div', { class: 'sec-title' }, 'Abiertas', h('div', { class: 'grow' }), live.length > 1 ? kbds('Ctrl 1…9', 'Saltar a la sesión 1…9') : null) : null,
    live.map((s) => {
      const kids = S.sessions.filter((c) => c.opts.parent === s.id).length;
      let sub = `${accLabel(s.opts.account)} · ${base(s.opts.repo || s.opts.cwd)}`;
      if (kids) sub += ` · ${plural(kids, 'tarea')}`;
      if (s.opts.fork) sub = `rama ${s.opts.fork.n || ''} · ${sub}`;
      return row({
        sel: shown(s.id) || parents.has(s.id), color: accColor(s.opts.account), title: sessTitle(s),
        crown: s.opts.boss || kids > 0, sub, status: s.status, unread: S.unread.has(s.id),
        badge: s.opts.branch ? s.opts.branch.replace(/^orquesta\//, '') : null,
        onClick: (e) => (e?.ctrlKey ? openInOtherPane(s.id) : select(s.id)),
        onClose: () => closeSession(s.id), closeTip: 'Cerrar (la conversación se conserva)',
      });
    }),
  );
}

function renameConvModal(it) {
  const inp = h('input', { class: 'inp', value: it.name || it.title, autofocus: true });
  const save = async () => { if (await act('rename', { id: it.id, name: inp.value.trim() })) m.close(); };
  const m = modal({
    title: 'Renombrar conversación', width: 440,
    body: [inp, h('div', { class: 'help' }, 'Déjalo vacío para volver al título automático.')],
    foot: footer('Guardar', save, { onCancel: () => m.close() }),
  });
  inp.addEventListener('keydown', (e) => { if (e.key === 'Enter') { e.preventDefault(); save(); } });
  setTimeout(() => inp.select(), 40);
}

/** Pide un título a Haiku a partir del primer mensaje; reemplaza el nombre que hubiera. */
async function generateTitle(id) {
  toast('Generando título…');
  const t = await act('retitle', { id });
  if (t) toast(`Título: ${t}`);
}

function histRow(it, depth = 0, rootTitle = null) {
  let sub = S.groupBy === 'project' || depth ? ago(it.mtime) : `${base(it.cwd)} · ${ago(it.mtime)}`;
  if (it.account && !depth) sub += ` · ${accLabel(it.account)}`;
  if (it.children) sub += ` · ${plural(it.children, 'tarea')}`;
  let title = it.name || it.title;
  if (it.fork && !depth) sub = `rama de «${histTitle(it.fork.from) || it.fork.from_title}» · ${sub}`;
  else if (it.fork) {
    // debajo de la original sobra repetir su título: «Título · rama 2» → «Rama 2»
    if (rootTitle && title.startsWith(rootTitle + ' · ')) title = title.slice(rootTitle.length + 3).replace(/^./, (c) => c.toUpperCase());
    sub = `${sub} · ${it.fork.mode === 'edit' ? 'mensaje editado' : `tras «${it.fork.label || '…'}»`}`;
  }
  const r = row({
    color: accColor(it.account), title, crown: it.children > 0, sub,
    onClick: (e) => (e?.ctrlKey ? openInOtherPane(it.id) : select(it.id)),
    onMenu: (at) => popMenu(at, [
      { label: 'Abrir', icon: 'message', run: () => select(it.id) },
      { label: 'Abrir en el otro panel', icon: 'columns', desc: 'Ctrl+clic', run: () => openInOtherPane(it.id) },
      { label: 'Renombrar…', icon: 'pencil', run: () => renameConvModal(it) },
      { label: 'Generar título', icon: 'sparkle', run: () => generateTitle(it.id) },
      it.cwd ? { label: 'Copiar ruta de la carpeta', icon: 'copy', run: () => copy(it.cwd, 'Ruta copiada') } : null,
      it.cwd ? { label: 'Nueva sesión en esta carpeta', icon: 'plus', run: () => newSessionModal(it.account, it.cwd) } : null,
      isAcpAcc(acc(it.account)) ? null : { label: 'Ramas y marcadores', icon: 'branch', run: async () => { await select(it.id); toggleSide('branches', true); } },
      '-',
      { label: 'Eliminar…', icon: 'trash', danger: true, run: () => deleteConvModal(it) },
    ].filter(Boolean), { align: at instanceof Element ? 'right' : 'left' }),
  });
  if (depth) { r.classList.add('nested'); r.style.setProperty('--depth', depth); r.prepend(h('span', { class: 'nest-ic' }, ic('branch'))); }
  return r;
}
const histTitle = (id) => { const x = id && (session(id) || S.history.find((y) => y.id === id)); return x ? (x.opts ? sessTitle(x) : x.name || x.title) : null; };

/** Filas del historial con las ramas debajo de su origen (si el origen está en la misma lista). */
function histRows(list, all) {
  const ids = new Set(all.map((x) => x.id));
  const kids = new Map();
  for (const it of all) {
    const f = it.fork?.from;
    if (f && ids.has(f)) { if (!kids.has(f)) kids.set(f, []); kids.get(f).push(it); }
  }
  const out = [];
  const walk = (it, d, root) => {
    out.push(histRow(it, d, root));
    if (d > 6) return;
    for (const k of (kids.get(it.id) || []).sort((a, b) => (a.fork.n || 0) - (b.fork.n || 0))) walk(k, d + 1, root);
  };
  for (const it of list) if (!(it.fork?.from && ids.has(it.fork.from))) walk(it, 0, it.name || it.title);
  return out;
}

function renderHist() {
  const open = new Set(S.sessions.flatMap((s) => [s.id, s.opts.engine_id].filter(Boolean)));
  const items = S.history.filter((it) => !open.has(it.id) && pass(it.account));
  const seg = (k, l) => h('button', { class: 'seg-btn' + (S.groupBy === k ? ' on' : ''), type: 'button', onclick: () => { S.groupBy = k; store.set('groupBy', k); renderHist(); } }, l);
  const out = [h('div', { class: 'sec-title' }, 'Historial', h('div', { class: 'grow' }), h('div', { class: 'seg-mini' }, seg('date', 'Fecha'), seg('project', 'Proyecto')))];
  if (S.groupBy === 'project') {
    const groups = new Map();
    for (const it of items) {
      const k = it.cwd || '(sin carpeta)';
      if (!groups.has(k)) groups.set(k, []);
      groups.get(k).push(it);
    }
    const closed = new Set(store.get('closedProjects', []));
    for (const [cwd, list] of groups) {
      const isClosed = closed.has(cwd);
      out.push(h('div', { class: 'group-title proj' + (isClosed ? ' closed' : ''), tip: cwd, onclick: () => {
        if (closed.has(cwd)) closed.delete(cwd); else closed.add(cwd);
        store.set('closedProjects', [...closed]);
        renderHist();
      } }, ic('chevD', 'chev'), ic('folder'), h('span', { class: 'ellipsis' }, base(cwd)), h('span', { class: 'n' }, list.length),
      h('button', { class: 'ib sm hover-only', type: 'button', tip: 'Nueva sesión en esta carpeta', onclick: (e) => { e.stopPropagation(); newSessionModal(list[0].account, cwd); } }, ic('plus'))));
      if (!isClosed) out.push(...histRows(list.slice(0, 30), items));
    }
  } else {
    const groups = [['Hoy', 86400], ['Esta semana', 7 * 86400], ['Este mes', 30 * 86400], ['Antes', Infinity]];
    let gi = -1;
    const t = now();
    // una rama va debajo de su origen aunque sea más reciente (si el origen también está en la lista)
    const ids = new Set(items.map((x) => x.id));
    for (const it of items) {
      if (it.fork?.from && ids.has(it.fork.from)) continue;
      const g = groups.findIndex(([, max]) => t - it.mtime < max);
      if (g !== gi) { gi = g; out.push(h('div', { class: 'group-title' }, groups[g][0])); }
      out.push(...histRows([it], items));
    }
  }
  if (!items.length && !(S.query && S.searchHits?.length)) out.push(h('div', { class: 'empty' }, S.filter || S.query ? 'Sin resultados en los títulos' : 'Sin conversaciones todavía'));
  if (S.query && S.query.trim().length >= 3) {
    out.push(h('div', { class: 'sec-title' }, 'En el contenido'));
    if (S.searchHits == null) out.push(h('div', { class: 'empty' }, 'Buscando…'));
    else if (!S.searchHits.length) out.push(h('div', { class: 'empty' }, 'Nada en el texto de las conversaciones'));
    else for (const hit of S.searchHits) {
      out.push(h('div', { class: 'row hit', tabindex: '0', onclick: (e) => (e.ctrlKey ? openInOtherPane(hit.id) : select(hit.id)) },
        h('div', { class: 'main' },
          h('div', { class: 'title' }, h('span', null, hit.title)),
          h('div', { class: 'snippet', html: highlightQuery(hit.snippet, S.query) }),
          h('div', { class: 'sub' }, `${hit.role === 'user' ? 'tú' : 'agente'} · ${base(hit.cwd)} · ${ago(hit.mtime)}`))));
    }
  }
  fill($('#hist'), ...out);
}

async function closeSession(id) {
  await act('close', { sid: id });
  S.sessions = S.sessions.filter((s) => s.id !== id);
  S.panes.forEach((p, i) => { if (p.sid === id) withPane(i, () => { detachTerms(p); S.current = null; renderMain(); }); });
  scheduleSide();
  loadHistory();
}

// ================================================================ chat

function resultText(c) {
  if (typeof c === 'string') return c;
  if (Array.isArray(c)) return c.map((b) => (b.type === 'text' ? b.text : b.type === 'image' ? '[imagen]' : '')).join('\n');
  if (c == null) return '';
  return JSON.stringify(c);
}
function userText(msg) {
  const c = msg?.content;
  if (typeof c === 'string') return c;
  if (!Array.isArray(c)) return null;
  const t = c.filter((b) => b.type === 'text').map((b) => b.text || '').join('');
  return t || null;
}
const between = (s, a, b) => {
  const i = s.indexOf(a);
  if (i < 0) return null;
  const j = s.indexOf(b, i + a.length);
  return j < 0 ? null : s.slice(i + a.length, j);
};
function toolArg(inp) {
  for (const k of ['command', 'file_path', 'pattern', 'url', 'query', 'description', 'prompt', 'path', 'session_id']) {
    if (typeof inp?.[k] === 'string') return inp[k].split('\n')[0];
  }
  return inp && typeof inp === 'object' && Object.keys(inp).length ? JSON.stringify(inp) : '';
}
/** Vista previa de una herramienta (comando, diff, archivo o JSON). */
function toolDetail(tool, inp) {
  const pre = h('pre', { class: 'block' });
  const lines = (s, cls, mark) => (s || '').split('\n').map((l) => h('span', { class: cls }, `${mark} ${l}\n`));
  if (tool === 'Bash' && inp?.command) {
    if (inp.description) append(pre, [h('span', { class: 'weak' }, `# ${inp.description}\n`)]);
    append(pre, [inp.command]);
  } else if ((tool === 'Edit' || tool === 'MultiEdit') && inp?.file_path) {
    append(pre, [h('span', { class: 'weak' }, inp.file_path + '\n')]);
    const edits = Array.isArray(inp.edits) ? inp.edits : [inp];
    edits.forEach((e, i) => {
      if (i) append(pre, ['\n']);
      append(pre, [lines(e.old_string, 'del', '-'), lines(e.new_string, 'add', '+')]);
    });
  } else if (tool === 'Write' && inp?.file_path) {
    append(pre, [h('span', { class: 'weak' }, inp.file_path + '\n'), String(inp.content || '').slice(0, 6000)]);
  } else {
    append(pre, [typeof inp === 'string' ? inp : JSON.stringify(inp, null, 2)]);
  }
  return pre;
}

/** Convierte en enlaces al visor los `código` que parecen rutas de archivo (src/main.rs, ./a.txt:12…). */
function linkPaths(el) {
  for (const c of el.querySelectorAll('code')) {
    if (c.closest('pre')) continue;
    const txt = c.textContent.trim();
    if (!PATH_RE.test(txt) || /^\d/.test(txt)) continue;
    c.classList.add('pathlink');
    c.title = 'Abrir en el visor';
    c.addEventListener('click', () => openFile(txt));
  }
}

const TOOL_ICONS = {
  Bash: 'terminal', BashOutput: 'terminal', KillShell: 'terminal', bash: 'terminal', Read: 'eye', read: 'eye', Edit: 'pencil', MultiEdit: 'pencil', edit: 'pencil',
  Write: 'file', write: 'file', NotebookEdit: 'pencil', Grep: 'search', Glob: 'search', grep: 'search', glob: 'search', WebFetch: 'globe', WebSearch: 'globe',
  Task: 'users', Agent: 'users', TodoWrite: 'list', Skill: 'sparkle', AskUserQuestion: 'message', ExitPlanMode: 'list',
};

class ChatView {
  constructor(parts, s) {
    Object.assign(this, parts);
    this.child = !!s.opts.parent;
    this.sid = s.id;
    this.canBranch = !isAcpAcc(acc(s.opts.account)); // ramas y marcadores: solo Claude
    this.byUuid = new Map(); // uuid del mensaje -> último nodo que lo dibuja (marcadores, corte de la rama)
    this.seen = new Set();
    this.tools = new Map();
    this.prevUser = true;
    this.lastUser = null;
    this.streamText = null;
    this.raf = 0;
    this.loading = false;
    this.count = 0;
    this.setAgent(s);
  }
  setAgent(s) {
    this.agent = agentName(s);
    this.color = agentColor(s);
    this.busyEl.style.setProperty('--c', this.color);
    this.busyEl.querySelector('.who').textContent = `${this.agent} está trabajando…`;
  }
  atBottom() {
    const sc = this.scroller;
    return sc.scrollHeight - sc.scrollTop - sc.clientHeight < 160;
  }
  toBottom() {
    cancelAnimationFrame(this.bottomRaf);
    this.bottomRaf = requestAnimationFrame(() => { this.scroller.scrollTop = this.scroller.scrollHeight; });
  }
  add(node, kind) {
    const stick = this.loading || this.atBottom();
    if (kind === 'agent' && this.prevUser) {
      this.msgs.append(h('div', { class: 'agent', vars: { '--c': this.color } }, h('span', { class: 'dot' }), this.agent));
    }
    if (kind === 'agent') this.prevUser = false;
    else if (kind === 'user') this.prevUser = true;
    this.msgs.append(node);
    this.count++;
    this.emptyEl.hidden = true;
    if (stick && !this.loading) this.toBottom();
    else if (!this.loading) this.markNew();
  }
  markNew() {
    if (!this.jump) return;
    this.jump.hidden = false;
    this.jump.classList.add('new');
  }
  note(text, err) { this.add(h('div', { class: 'note' + (err ? ' err' : '') }, text), 'other'); }
  load(events) {
    this.loading = true;
    for (const ev of events) this.push(ev, false);
    this.loading = false;
    this.refreshEmpty();
    this.scroller.scrollTop = this.scroller.scrollHeight;
  }
  refreshEmpty() {
    const busy = busyStatus(session(S.current)?.status);
    this.emptyEl.hidden = this.count > 0 || busy || this.streamText;
  }
  push(ev, live) {
    if (ev.uuid) {
      if (this.seen.has(ev.uuid)) return;
      this.seen.add(ev.uuid);
    }
    switch (ev.type) {
      case 'stream_event': return this.stream(ev.event || {});
      case 'user': return this.user(ev, live);
      case 'assistant': return this.assistant(ev);
      case 'result':
        this.endStream();
        if (ev.is_error) this.note('⚠ ' + (ev.result || 'Error'), true);
        else if (ev.duration_ms != null) {
          let t = `✓ ${Math.max(1, Math.round(ev.duration_ms / 1000))} s`;
          if (ev.total_cost_usd) t += ` · $${ev.total_cost_usd.toFixed(3)} acumulado`;
          this.note(t);
        }
        return;
      case 'system':
        if (ev.subtype === 'compact_boundary') this.add(h('div', { class: 'divider' }, 'contexto compactado'), 'other');
        else if (ev.subtype === 'api_retry') this.note('Reintentando la API…');
        return;
    }
  }
  stream(e) {
    if (e.type === 'content_block_start' && e.content_block?.type === 'text') {
      this.startStream();
    } else if (e.type === 'content_block_delta' && e.delta?.type === 'text_delta') {
      if (this.streamText == null) this.startStream();
      this.streamText += e.delta.text || '';
      if (!this.raf) this.raf = requestAnimationFrame(() => this.paintStream());
    }
  }
  startStream() {
    if (this.prevUser) {
      this.msgs.append(h('div', { class: 'agent', vars: { '--c': this.color } }, h('span', { class: 'dot' }), this.agent));
      this.prevUser = false;
    }
    this.streamText = '';
    this.emptyEl.hidden = true;
  }
  paintStream() {
    this.raf = 0;
    if (this.streamText == null) return;
    const stick = this.atBottom();
    this.streamEl.hidden = false;
    this.streamEl.innerHTML = md(this.streamText + ' ▍');
    if (stick) this.toBottom();
    else this.markNew();
  }
  endStream() {
    this.streamText = null;
    cancelAnimationFrame(this.raf);
    this.raf = 0;
    this.streamEl.hidden = true;
    fill(this.streamEl);
  }
  user(ev, live) {
    if (ev.isMeta) return;
    const msg = ev.message || {};
    if (Array.isArray(msg.content) && msg.content.some((b) => b.type === 'tool_result')) {
      for (const b of msg.content) {
        if (b.type !== 'tool_result') continue;
        const t = this.tools.get(b.tool_use_id);
        if (t) t.setResult(resultText(b.content) || '(sin salida)', b.is_error === true);
      }
      return;
    }
    const imgs = Array.isArray(msg.content) ? msg.content.filter((b) => b.type === 'image') : [];
    const text = userText(msg) || '';
    if (!text && !imgs.length) return;
    if (ev.local !== true && live && this.lastUser === text && !imgs.length) return; // eco del CLI
    const out = between(text, '<local-command-stdout>', '</local-command-stdout>');
    if (out != null) {
      if (out.trim()) this.add(h('pre', { class: 'block' }, out.trim()), 'other');
      return;
    }
    const name = between(text, '<command-name>', '</command-name>');
    if (name != null) {
      const args = between(text, '<command-args>', '</command-args>') || '';
      this.add(h('div', { class: 'cmd' }, `${name} ${args}`.trim()), 'user');
      return;
    }
    if (text.startsWith('<')) return; // recordatorios internos del CLI
    if (ev.isCompactSummary || text.startsWith('This session is being continued from a previous conversation')) {
      this.add(h('details', { class: 'fold' }, h('summary', null, ic('chevR', 'chev'), 'Resumen de la conversación compactada'), h('div', { class: 'fold-body selectable' }, text)), 'other');
      return;
    }
    const boss = this.child && ev.local !== true;
    this.lastUser = text;
    const uuid = ev.uuid;
    const pics = imgs.length ? h('div', { class: 'user-imgs' }, imgs.map((b) => {
      const src = b.source || {};
      const data = src.data || b.data || '';
      return data.length > 64
        ? h('img', { class: 'user-img', src: `data:${src.media_type || b.mimeType || 'image/png'};base64,${data}`, alt: '', onclick: (e) => viewImage(e.target.src) })
        : h('span', { class: 'img-chip' }, ic('paperclip'), 'imagen');
    })) : null;
    const node = h('div', { class: 'user-wrap' + (boss ? ' boss' : '') },
      h('div', { class: 'user-who' },
        this.canBranch && uuid ? h('button', { class: 'user-act', type: 'button', tip: 'Ramificar o respaldar desde aquí', onclick: (e) => msgBranchMenu(e.currentTarget, this.sid, uuid, ev.queued ? 'queued' : 'user') }, ic('branch')) : null,
        text ? h('button', { class: 'user-act', type: 'button', tip: 'Restaurar los archivos a como estaban antes de este mensaje', onclick: () => restoreFromMessage(text) }, ic('history')) : null,
        text ? h('button', { class: 'user-act', type: 'button', tip: 'Copiar el mensaje', onclick: () => copy(text) }, ic('copy')) : null,
        boss ? '👑 jefe' : 'tú'),
      pics,
      text ? h('div', { class: 'user-msg' }, text) : null);
    this.add(node, 'user');
    if (uuid) this.byUuid.set(uuid, node);
  }
  assistant(ev) {
    let last = null;
    for (const b of ev.message?.content || []) {
      if (b.type === 'text') {
        const t = (b.text || '').trim();
        if (!t) continue;
        this.endStream();
        const el = h('div', { class: 'md msg', html: md(t) });
        linkPaths(el);
        last = this.canBranch && ev.uuid ? h('div', { class: 'agent-msg' }, el, h('div', { class: 'msg-acts' },
          h('button', { class: 'user-act', type: 'button', tip: 'Continuar desde aquí en una rama nueva', onclick: (e) => msgBranchMenu(e.currentTarget, this.sid, ev.uuid, 'agent') }, ic('branch')),
          h('button', { class: 'user-act', type: 'button', tip: 'Respaldar aquí (marcador)', onclick: () => markModal(this.sid, ev.uuid) }, ic('bookmark')))) : el;
        this.add(last, 'agent');
        highlightIn(el);
      } else if (b.type === 'thinking') {
        const t = (b.thinking || '').trim();
        if (!t) continue;
        last = h('details', { class: 'fold' }, h('summary', null, ic('chevR', 'chev'), 'Razonamiento'), h('div', { class: 'fold-body selectable' }, t));
        this.add(last, 'agent');
      } else if (b.type === 'tool_use') {
        last = this.toolNode(b);
        this.add(last, 'agent');
      }
    }
    if (last && ev.uuid) this.byUuid.set(ev.uuid, last);
  }
  /** Marcadores y, en una rama, el punto donde empieza lo suyo. Se recolocan cada vez (son nodos sueltos). */
  paintMarks(list, s) {
    this.msgs.querySelectorAll(':scope > .chat-mark, :scope > .fork-line').forEach((n) => n.remove());
    const f = s?.opts?.fork;
    if (f) {
      const from = f.from ? session(f.from) || S.history.find((x) => x.id === f.from) : null;
      const fromTitle = from ? (from.opts ? sessTitle(from) : from.name || from.title) : f.from_title;
      const line = h('div', { class: 'fork-line' }, ic('branch'),
        h('span', null, f.at ? 'Aquí empieza esta rama de ' : 'Rama de cero de ',
          f.from ? h('button', { class: 'link-btn', type: 'button', tip: 'Abrir la conversación de origen', onclick: () => select(f.from) }, `«${fromTitle}»`) : `«${fromTitle}» (borrada)`,
          f.mode === 'edit' ? ' · mensaje editado' : ''));
      const at = f.anchor && this.byUuid.get(f.anchor);
      if (at) at.after(line);
      else if (!f.at) this.msgs.prepend(line);
    }
    for (const { mark: m, owner, inherited } of list || []) {
      const at = this.byUuid.get(m.uuid);
      if (!at) continue;
      const chip = h('button', { class: 'mark-chip' + (inherited ? ' inherited' : ''), type: 'button',
        tip: inherited ? 'Marcador de la conversación de origen (este mensaje está en la copia)' : 'Marcador: clic para continuar desde aquí o editarlo' },
      ic('bookmark'), h('span', { class: 'ellipsis' }, m.name || 'Marcador'), h('span', { class: 'when' }, ago(m.t)));
      chip.onclick = () => popMenu(chip, [
        { head: m.name || 'Marcador' },
        { label: 'Continuar desde aquí en una rama nueva', icon: 'branch', run: () => branchModal(this.sid, m.uuid, 'continue') },
        inherited ? null : { label: 'Renombrar…', icon: 'pencil', run: () => markModal(owner, m.uuid, m) },
        inherited ? null : { label: 'Quitar el marcador', icon: 'trash', danger: true, run: () => act('mark_delete', { id: owner, mark: m.id }) },
        '-',
        { label: 'Ver ramas y marcadores', icon: 'list', run: () => toggleSide('branches', true) },
      ].filter(Boolean));
      const wrap = h('div', { class: 'chat-mark' }, chip);
      at.after(wrap);
    }
  }
  toolNode(b) {
    const raw = b.name || '?';
    const boss = raw.startsWith('mcp__orquesta__');
    const name = boss ? raw.slice('mcp__orquesta__'.length) : raw.replace(/^mcp__/, '').replace(/__/g, ' · ');
    const st = h('span', { class: 'tool-st run' }, '…');
    const icon = boss ? 'crown' : TOOL_ICONS[raw] || (raw.startsWith('mcp__') ? 'plug' : 'wrench');
    const body = h('div', { class: 'tool-body' });
    const d = h('details', { class: 'tool' },
      h('summary', null, ic('chevR', 'chev'), h('span', { class: boss ? 'crown' : 'tool-ic' }, ic(icon)),
        h('span', { class: 'tool-name' }, name), h('span', { class: 'tool-arg ellipsis' }, toolArg(b.input)),
        (b.input?.file_path || b.input?.notebook_path) ? h('button', { class: 'ib sm tool-open', type: 'button', tip: 'Ver el archivo', onclick: (e) => { e.preventDefault(); e.stopPropagation(); openFile(b.input.file_path || b.input.notebook_path); } }, ic('file')) : null,
        st),
      body);
    let result = null, isErr = false, built = false;
    const build = () => {
      built = true;
      fill(body, toolDetail(raw, b.input));
      if (result != null) body.append(h('div', { class: 'lbl' }, isErr ? 'Error' : 'Resultado'), h('pre', { class: 'block' }, result));
    };
    d.addEventListener('toggle', () => { if (d.open && !built) build(); });
    d.setResult = (text, err) => {
      result = text;
      isErr = err;
      st.className = 'tool-st ' + (err ? 'err' : 'ok');
      st.textContent = err ? '✗ error' : '✓';
      if (built) build();
    };
    this.tools.set(b.id, d);
    return d;
  }
}

function buildChat(s) {
  const msgs = h('div', { class: 'msgs' });
  const streamEl = h('div', { class: 'md msg', hidden: true });
  const busyEl = h('div', { class: 'busy', hidden: true }, h('span', { class: 'dots' }, h('i'), h('i'), h('i')), h('span', { class: 'who' }));
  const emptyEl = h('div', { class: 'chat-empty' }, 'Conversación nueva. Escribe tu primer mensaje.');
  const scroller = h('div', { class: 'scroll' }, h('div', { class: 'thread' }, msgs, streamEl, busyEl, emptyEl));
  const top = h('div', { class: 'chat-top' }, h('div', { class: 'chat-head' }), h('div', { class: 'tasks-slot' }));
  const toolbar = h('div', { class: 'toolbar', role: 'toolbar', 'aria-label': 'Ajustes de la sesión' });
  const perms = h('div');
  const errLine = h('div', { class: 'err-line', hidden: true });
  const ta = h('textarea', { rows: 1, placeholder: 'Escribe un mensaje…', spellcheck: true });
  const slash = h('div', { class: 'slash', hidden: true });
  const hint = h('span', { class: 'comp-hint' });
  const btns = h('div', { class: 'hstack' });
  const thumbs = h('div', { class: 'thumbs', hidden: true });
  const fileInp = h('input', { type: 'file', accept: 'image/png,image/jpeg,image/gif,image/webp', multiple: true, hidden: true });
  fileInp.onchange = () => { addImages([...fileInp.files]); fileInp.value = ''; };
  const attachBtn = ib('paperclip', 'Adjuntar imagen (también puedes pegarla o arrastrarla)', () => fileInp.click(), 'sm');
  const promptBtn = ib('bookmark', 'Prompts guardados', () => promptsMenu(promptBtn), 'sm');
  const shotBtn = ib('crop', 'Capturar una zona de la pantalla (Ctrl+Shift+S)', captureScreen, 'sm');
  const micBtn = micButton(ta, { sid: s.id, send: sendCurrent });
  const composer = h('div', { class: 'composer' }, slash, thumbs, ta,
    h('div', { class: 'comp-row' }, attachBtn, shotBtn, promptBtn, fileInp, hint, h('div', { class: 'grow' }), micBtn, btns));
  const jump = h('button', { class: 'jump', type: 'button', hidden: true, tip: 'Ir al final de la conversación',
    onclick: () => scroller.scrollTo({ top: scroller.scrollHeight, behavior: 'smooth' }) },
  ic('arrowDown'), h('span', { class: 'jump-new' }, 'Nuevos mensajes'));
  const bottom = h('div', { class: 'bottom' }, h('div', { class: 'bottom-inner' }, jump, perms, errLine, composer, toolbar));
  const termTabs = h('div', { class: 'term-tabs' });
  const termBody = h('div', { class: 'term-body' });
  const termBox = h('div', { class: 'term-box', hidden: true, style: `height:${store.get('termH', 280)}px` }, termTabs, termBody);
  termBox.prepend(termResizer(termBox));
  const col = h('div', { class: 'chat-col' }, top, scroller, bottom, termBox);
  const panel = h('aside', { class: 'gitpanel sidepanel', hidden: !P().side });
  fill(P().el, h('div', { class: 'chat-wrap' }, col, panel));
  scroller.addEventListener('scroll', () => {
    top.classList.toggle('scrolled', scroller.scrollTop > 4);
    const far = scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight > 300;
    if (!far) jump.classList.remove('new');
    jump.hidden = !far && !jump.classList.contains('new');
  }, { passive: true });
  // arrastrar imágenes sobre el chat
  col.addEventListener('dragover', (e) => { if ([...(e.dataTransfer?.items || [])].some((i) => i.type.startsWith('image/'))) { e.preventDefault(); col.classList.add('drop'); } });
  col.addEventListener('dragleave', (e) => { if (e.target === col || !col.contains(e.relatedTarget)) col.classList.remove('drop'); });
  col.addEventListener('drop', (e) => {
    col.classList.remove('drop');
    const files = [...(e.dataTransfer?.files || [])].filter((f) => f.type.startsWith('image/'));
    if (files.length) { e.preventDefault(); addImages(files); }
  });
  S.view = { top, toolbar, scroller, perms, errLine, ta, slash, hint, btns, composer, thumbs, panel, termBox, termTabs, termBody };
  S.chat = new ChatView({ msgs, streamEl, busyEl, emptyEl, scroller, jump }, s);
  if (findOwner && !findOwner.bar.isConnected) clearFindHighlights();
  S.attach = [];
  setupComposer(s.id);
}

// ---------------------------------------------------------------- buscar en la conversación (Ctrl+F)
// Resalta con la API CSS Custom Highlight (no toca el DOM del chat). Sin distinguir mayúsculas ni tildes.
let findOwner = null;
const fold = (t) => { let o = ''; for (const c of t) { const f = c.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase(); o += f.length === c.length ? f : c.toLowerCase().length === c.length ? c.toLowerCase() : c; } return o; };

function clearFindHighlights() {
  CSS.highlights?.delete('orq-find');
  CSS.highlights?.delete('orq-find-cur');
  findOwner = null;
}

function openFind() {
  const v = S.view, chat = S.chat;
  if (!v || !chat) return;
  if (v.find) { v.find.inp.focus(); v.find.inp.select(); return; }
  const inp = h('input', { class: 'find-inp', placeholder: 'Buscar en la conversación…', spellcheck: false, autocomplete: 'off' });
  const n = h('span', { class: 'find-n' });
  const f = { inp, n, chat, scroller: v.scroller, ranges: [], i: -1, timer: 0 };
  const close = () => {
    clearTimeout(f.timer);
    if (findOwner === f) clearFindHighlights();
    f.bar.remove();
    v.find = null;
    v.ta?.focus();
  };
  f.bar = h('div', { class: 'find-bar' }, ic('search'), inp, n,
    ib('chevU', 'Anterior (Shift+Enter)', () => stepFind(f, -1), 'sm'),
    ib('chevD', 'Siguiente (Enter)', () => stepFind(f, 1), 'sm'),
    ib('x', 'Cerrar (Esc)', close, 'sm'));
  inp.addEventListener('input', () => { clearTimeout(f.timer); f.timer = setTimeout(() => runFind(f, true), 140); });
  inp.addEventListener('keydown', (e) => {
    if (e.key === 'Enter') { e.preventDefault(); stepFind(f, e.shiftKey ? -1 : 1); }
    else if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); close(); }
  });
  v.top.append(f.bar);
  v.find = f;
  inp.focus();
}

function runFind(f, fromView) {
  const q = fold(f.inp.value.trim());
  f.ranges = [];
  if (q) {
    const walker = document.createTreeWalker(f.chat.msgs, NodeFilter.SHOW_TEXT, {
      acceptNode: (t) => (t.parentElement?.closest('button, .code-copy, .code-lang, svg') ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT),
    });
    for (let t = walker.nextNode(); t; t = walker.nextNode()) {
      const txt = fold(t.data);
      for (let at = txt.indexOf(q); at >= 0; at = txt.indexOf(q, at + q.length)) {
        const r = new Range();
        r.setStart(t, at);
        r.setEnd(t, at + q.length);
        f.ranges.push(r);
      }
    }
  }
  if (!f.ranges.length) f.i = -1;
  else if (fromView) {
    // la primera coincidencia visible o por debajo de lo que estás viendo
    const top = f.scroller.getBoundingClientRect().top;
    f.i = f.ranges.findIndex((r) => r.getBoundingClientRect().bottom >= top);
    if (f.i < 0) f.i = f.ranges.length - 1;
  } else f.i = Math.min(Math.max(f.i, 0), f.ranges.length - 1);
  paintFind(f, fromView);
}

function stepFind(f, d) {
  const before = f.ranges[f.i];
  runFind(f, false); // por si llegaron mensajes nuevos
  if (!f.ranges.length) return;
  if (before) { const k = f.ranges.findIndex((r) => r.startContainer === before.startContainer && r.startOffset === before.startOffset); if (k >= 0) f.i = k; }
  f.i = (f.i + d + f.ranges.length) % f.ranges.length;
  paintFind(f, true);
}

function paintFind(f, scroll) {
  const q = f.inp.value.trim();
  f.n.textContent = !q ? '' : f.ranges.length ? `${f.i + 1} de ${f.ranges.length}` : 'Sin resultados';
  f.bar.classList.toggle('none', !!q && !f.ranges.length);
  if (!CSS.highlights) return;
  findOwner = f;
  CSS.highlights.set('orq-find', new Highlight(...f.ranges));
  const cur = f.ranges[f.i];
  if (!cur) { CSS.highlights.delete('orq-find-cur'); return; }
  CSS.highlights.set('orq-find-cur', new Highlight(cur));
  if (!scroll) return;
  // si está dentro de un desplegable cerrado (razonamiento, herramienta), se abre
  for (let d = cur.startContainer.parentElement?.closest('details'); d; d = d.parentElement?.closest('details')) d.open = true;
  const rr = cur.getBoundingClientRect(), sr = f.scroller.getBoundingClientRect();
  if (rr.top < sr.top + 40 || rr.bottom > sr.bottom - 40) f.scroller.scrollTop += rr.top - sr.top - f.scroller.clientHeight / 2;
}

async function select(id) {
  if (!id) return;
  // si ya está a la vista en un panel, solo se activa ese
  const already = S.panes.findIndex((p) => p.sid && (p.sid === id || session(p.sid)?.opts.engine_id === id));
  if (already >= 0) { setActive(already); S.view?.ta.focus(); return; }
  const pane = P();
  pane.opening = id;
  pane.buffer = [];
  let r;
  try {
    r = await rpc('open', { id });
  } catch (e) {
    pane.opening = null;
    pane.buffer = [];
    toast(e.message, 'err');
    return;
  }
  const i = S.panes.indexOf(pane);
  if (i < 0) return; // el panel se cerró mientras tanto
  const s = r.s;
  withPane(i, () => {
    upsertSession(s);
    if (S.current && S.view) S.drafts[S.current] = S.view.ta.value;
    detachTerms(pane);
    S.current = s.id;
    if (S.unread.delete(s.id)) saveUnread();
    S.commands = mapCommands(r.commands);
    buildChat(s);
    S.chat.load(r.events || []);
    const buf = pane.buffer;
    pane.opening = null;
    pane.buffer = [];
    for (const m of buf) if (m.sid === s.id) S.chat.push(m.ev, true);
    refreshMarks(pane);
    pane.fileView = null;
    updateCurrent();
    refreshGit();
    if (pane.side) renderSidePanel();
    if (pane.termOpen) openTerms();
  });
  setActive(i);
  scheduleSide();
  updateTitleBadge();
  pane.view?.ta.focus();
}

function renderMain() {
  if (S.current && session(S.current)) return;
  S.chat = null;
  S.view = null;
  updateTitleBadge();
  const pane = P();
  const split = S.panes.length > 1;
  const recent = S.history.filter((x) => !shown(x.id)).slice(0, split ? 8 : 6);
  const open = S.sessions.filter((s) => !shown(s.id) && !s.opts.parent);
  const keys = [
    ['Ctrl N', 'Nueva sesión'], ['Ctrl P', 'Ir a cualquier sitio'], ['Ctrl J', 'La que te necesita'],
    ['Ctrl 1…9', 'Sesión abierta'], ['Ctrl E', 'Archivos'], ['Ctrl G', 'Cambios (git)'], ['Ctrl T', 'Terminal'],
    ['Ctrl F', 'Buscar en el chat'], ['Ctrl M', 'Dictar'], ['Ctrl D', 'Dividir la vista'], ['Alt ← →', 'Cambiar de panel'], ['@', 'Mencionar un archivo'], ['/', 'Comandos y prompts'],
  ];
  const card = (title, sub, status, color, onclick) => h('button', { class: 'rcard', type: 'button', onclick },
    h('div', { class: 'rc-title' }, mark(status, color), h('span', { class: 'ellipsis' }, title)),
    h('div', { class: 'rc-sub ellipsis' }, sub));
  const openCards = open.map((s) => card(sessTitle(s), `${accLabel(s.opts.account)} · ${base(s.opts.cwd)} · ${(STATUS[s.status] || STATUS.stopped)[0]}`, s.status, accColor(s.opts.account), () => select(s.id)));
  const recentCards = recent.map((it) => card(it.name || it.title, `${base(it.cwd)} · ${ago(it.mtime)}${it.account ? ' · ' + accLabel(it.account) : ''}`, null, accColor(it.account), () => select(it.id)));
  if (split) {
    fill(pane.el, h('div', { class: 'welcome-scroll' }, h('div', { class: 'welcome pane-pick' },
      h('div', { class: 'hstack' }, h('h2', null, 'Panel vacío'), h('div', { class: 'grow' }),
        h('button', { class: 'btn small ghost', onclick: () => closePane(S.panes.indexOf(pane)) }, ic('x'), 'Cerrar panel')),
      h('p', null, 'Elige una sesión de la barra lateral o de aquí abajo para verla en este lado.'),
      h('button', { class: 'btn primary', onclick: () => newSessionModal() }, ic('plus'), 'Nueva sesión aquí'),
      openCards.length ? [h('div', { class: 'w-sec' }, 'Abiertas'), h('div', { class: 'recent' }, openCards)] : null,
      recentCards.length ? [h('div', { class: 'w-sec' }, 'Recientes'), h('div', { class: 'recent' }, recentCards)] : null)));
    return;
  }
  fill(pane.el,
    h('div', { class: 'welcome-scroll' }, h('div', { class: 'welcome' },
      h('div', { class: 'w-head' },
        h('img', { src: '/icon.png', alt: '' }),
        h('div', { class: 'w-text' }, h('h1', null, 'Orquesta'), h('p', null, 'Todas tus cuentas y modelos, en un solo lugar.')),
        h('div', { class: 'hstack' },
          h('button', { class: 'btn big primary', type: 'button', onclick: () => newSessionModal() }, ic('plus'), 'Nueva sesión'),
          h('button', { class: 'btn big', type: 'button', onclick: () => palette() }, ic('search'), 'Buscar', kbds('Ctrl P')))),
      openCards.length ? [h('div', { class: 'w-sec' }, 'Abiertas'), h('div', { class: 'recent' }, openCards)] : null,
      recentCards.length ? [h('div', { class: 'w-sec' }, 'Continuar donde quedaste'), h('div', { class: 'recent' }, recentCards)] : null,
      h('div', { class: 'w-sec' }, 'Atajos'),
      h('div', { class: 'keys' }, keys.map(([k, d]) => h('div', { class: 'key' }, h('span', null, d), kbds(k)))),
    )),
  );
}

function updateCurrent() {
  const s = session(S.current);
  if (!s || !S.view) return;
  S.chat.setAgent(s);
  renderHeader();
  renderToolbar();
  renderTasks();
  renderPerms();
  const busy = busyStatus(s.status);
  S.chat.busyEl.hidden = !busy || S.chat.streamText != null;
  S.chat.busyEl.querySelector('.who').textContent = s.status === 'permission'
    ? `${S.chat.agent} espera tu permiso…` : `${S.chat.agent} está trabajando…`;
  if (busy && S.chat.atBottom()) S.chat.toBottom();
  S.chat.refreshEmpty();
  renderComposerState();
  updateTitleBadge();
}

function sessionMenu(at, s) {
  const o = s.opts;
  popMenu(at, [
    { label: 'Abrir terminal aquí', icon: 'terminal', run: () => act('open_in', { what: 'terminal', cwd: o.cwd }) },
    { label: 'Abrir en el editor', icon: 'pencil', run: () => act('open_in', { what: 'editor', cwd: o.cwd }) },
    { label: 'Abrir la carpeta', icon: 'folderOpen', run: () => act('open_in', { what: 'files', cwd: o.cwd }) },
    { label: 'Generar título', icon: 'sparkle', run: () => generateTitle(s.id) },
    { label: 'Copiar ruta', icon: 'copy', run: () => copy(o.cwd, 'Ruta copiada') },
    '-',
    { label: 'Buscar en la conversación', icon: 'search', desc: 'Ctrl F', run: () => openFind() },
    { label: 'Archivos', icon: 'folder', desc: 'Ctrl E', run: () => toggleSide('files', true) },
    { label: 'Panel de cambios', icon: 'git', desc: 'Ctrl G', run: () => toggleSide('git', true) },
    { label: 'Puntos de restauración', icon: 'history', run: () => toggleSide('ckpt', true) },
    { label: 'Ramas y marcadores', icon: 'branch', run: () => toggleSide('branches', true) },
    isAcpAcc(acc(o.account)) ? null : { label: 'Respaldar aquí (marcador)…', icon: 'bookmark', run: () => markModal(s.id) },
    { label: 'Vista previa web', icon: 'globe', desc: 'Ctrl B', run: () => toggleSide('preview', true) },
    { label: P().termOpen ? 'Ocultar la terminal' : 'Terminal integrada', icon: 'terminal', desc: 'Ctrl T', run: () => toggleTerm() },
    S.panes.length > 1
      ? { label: 'Cerrar este panel', icon: 'x', run: () => closePane(S.active) }
      : { label: 'Dividir la vista', icon: 'columns', desc: 'Ctrl D', run: () => toggleSplit(true) },
    { label: 'Nueva sesión en esta carpeta', icon: 'plus', run: () => newSessionModal(o.account, o.repo || o.cwd) },
    { label: 'Renombrar', icon: 'pencil', run: () => { const t = $('.chat-title', S.view.top); if (t) startRename(t, s); } },
    '-',
    s.running ? { label: 'Detener el proceso', icon: 'power', run: () => act('stop', { sid: s.id }) } : null,
    { label: 'Cerrar sesión', icon: 'x', run: () => closeSession(s.id) },
    { label: 'Eliminar conversación…', icon: 'trash', danger: true, run: () => deleteConvModal({
      id: s.id, title: sessTitle(s), name: o.name, account: o.account, parent: o.parent, children: (S.kids[s.id]?.list || []).length,
      forks: S.history.find((x) => x.id === s.id)?.forks || 0, fork: o.fork }) },
  ].filter(Boolean), { align: 'right' });
}

function renderHeader() {
  const s = session(S.current);
  if (!s || !S.view) return;
  const head = $('.chat-head', S.view.top);
  const o = s.opts;
  const [stLabel, stColor] = STATUS[s.status] || STATUS.stopped;
  const title = h('span', { class: 'chat-title ellipsis', tip: 'Clic para renombrar' }, sessTitle(s));
  title.onclick = () => startRename(title, s);
  const g = S.git[o.cwd];
  const changes = g?.isRepo ? g.files.length : 0;
  const gitChip = g?.isRepo
    ? h('button', { class: 'branch-chip' + (P().side === 'git' ? ' on' : ''), type: 'button', tip: `Rama ${g.branch}${o.worktree ? ' (worktree aislado)' : ''}. Clic: panel de cambios (Ctrl G)`, onclick: () => toggleGit() },
      ic('git'), h('span', { class: 'ellipsis' }, g.branch), changes ? h('span', { class: 'chg' }, `${changes}`) : null,
      g.ahead ? h('span', { class: 'ahead', tip: `${g.ahead} commit(s) sin subir` }, `↑${g.ahead}`) : null)
    : null;
  const menuBtn = ib('more', 'Más acciones', () => sessionMenu(menuBtn, s));
  const sideBtn = ib('panelRight', 'Panel lateral: archivos, cambios, restaurar y vista previa (Ctrl E)', () => toggleSide(P().side || store.get('lastSide', 'files')), P().side ? 'on' : '');
  const termBtn = ib('terminal', 'Terminal en la carpeta de la sesión (Ctrl T)', () => toggleTerm(), P().termOpen ? 'on' : '');
  const splitBtn = S.panes.length > 1
    ? ib('x', 'Cerrar este panel', () => closePane(S.active))
    : ib('columns', 'Dividir la vista (Ctrl D)', () => toggleSplit(true));
  fill(head,
    o.parent ? h('button', { class: 'back', type: 'button', tip: 'Ir a la sesión jefe que la dirige', onclick: () => select(o.parent) }, ic('arrowLeft'), 'Jefe') : null,
    title,
    h('span', { class: 'chat-cwd ellipsis', tip: `${o.cwd}\n(clic para copiar)`, onclick: () => copy(o.cwd, 'Ruta copiada') }, shortPath(o.repo || o.cwd)),
    o.worktree ? h('span', { class: 'badge wt', tip: `Worktree aislado en ${o.worktree}` }, s.setup?.status === 'running' ? 'preparando worktree…' : 'worktree') : null,
    gitChip,
    o.pr?.state === 'open' ? h('button', { class: 'branch-chip', type: 'button', tip: `PR #${o.pr.number}: ${{ ok: 'pasaron las pruebas', fail: 'hay pruebas fallidas', pending: 'pruebas en curso', cancel: 'pruebas canceladas' }[o.pr.checks] || 'sin pruebas'}${o.pr.open_threads ? `, ${plural(o.pr.open_threads, 'comentario')} sin resolver` : ''}`, onclick: () => toggleSide('git', true) },
      h('span', { class: 'dot', vars: { '--c': o.pr.checks === 'fail' ? 'var(--bad)' : o.pr.checks === 'pending' ? 'var(--run)' : o.pr.open_threads ? 'var(--warn)' : o.pr.checks === 'ok' ? 'var(--ok)' : 'var(--weak)' } }), `PR #${o.pr.number}`) : null,
    forkChip(s),
    h('div', { class: 'grow' }),
    h('span', { class: 'pill' + (['idle', 'stopped', 'stopping'].includes(s.status) ? ' quiet' : ''), vars: { '--c': stColor } },
      s.status === 'working' ? h('span', { class: 'eq' }, h('i'), h('i'), h('i')) : h('span', { class: 'dot' }), stLabel),
    s.cost > 0 ? h('span', { class: 'cost', tip: 'Costo equivalente en API de esta sesión' }, `$${s.cost.toFixed(s.cost < 1 ? 3 : 2)}`) : null,
    sideBtn,
    termBtn,
    splitBtn,
    menuBtn,
    ib('power', 'Cerrar la sesión (la conversación se conserva)', () => closeSession(s.id)),
  );
}


// ================================================================ terminal integrada

/** Tema de xterm leído de las variables --t-* del tema actual (claro u oscuro). */
function termTheme() {
  const probe = h('span', { hidden: true });
  document.body.append(probe);
  const css = getComputedStyle(probe);
  const c = (name) => { probe.style.color = `var(--t-${name})`; return css.color; };
  const t = { background: c('bg'), foreground: c('fg'), cursor: c('cursor'), cursorAccent: c('bg'), selectionBackground: c('sel') };
  for (const n of ['black', 'red', 'green', 'yellow', 'blue', 'magenta', 'cyan', 'white']) {
    t[n] = c(n);
    t['bright' + n[0].toUpperCase() + n.slice(1)] = c('br-' + n);
  }
  probe.remove();
  return t;
}

/** Cierra las conexiones de las terminales de un panel (las shells siguen vivas en el núcleo). */
function detachTerms(pane) {
  for (const t of pane.terms || []) {
    try { t.ws?.close(); } catch {}
    try { t.ro?.disconnect(); } catch {}
    try { t.term?.dispose(); } catch {}
  }
  pane.terms = [];
  pane.termActive = null;
}

function toggleTerm(force) {
  const pane = P();
  if (!pane.view) return;
  pane.termOpen = force ?? !pane.termOpen;
  store.set('termOpen', pane.termOpen);
  renderHeader();
  if (pane.termOpen) openTerms();
  else {
    pane.view.termBox.hidden = true;
    pane.view.ta.focus();
  }
}

/** Muestra el panel de terminal del panel activo: reconecta las shells de la sesión o abre una. */
async function openTerms() {
  const pane = P();
  if (!pane.view) return;
  pane.view.termBox.hidden = false;
  await syncTerms(true);
}

async function syncTerms(createIfNone = false) {
  const pane = P();
  const sid = pane.sid;
  if (!pane.view || !sid) return;
  let list;
  try { list = await rpc('term_list', { owner: sid }); } catch { return; }
  if (pane.sid !== sid) return;
  if (!list.length && createIfNone) {
    const s = session(sid);
    const t = await act('term_new', { owner: sid, cwd: s?.opts.cwd, cols: 100, rows: 20 });
    if (!t || pane.sid !== sid) return;
    list = [t];
  }
  // quitar pestañas cuyas shells ya no existen
  for (const t of [...pane.terms]) {
    if (!list.some((x) => x.id === t.id)) {
      try { t.ws?.close(); t.ro?.disconnect(); t.term?.dispose(); } catch {}
      pane.terms.splice(pane.terms.indexOf(t), 1);
    }
  }
  for (const x of list) if (!pane.terms.some((t) => t.id === x.id)) pane.terms.push({ id: x.id, title: x.title, alive: x.alive });
  for (const t of pane.terms) t.alive = list.find((x) => x.id === t.id)?.alive ?? t.alive;
  if (!pane.terms.some((t) => t.id === pane.termActive)) pane.termActive = pane.terms[pane.terms.length - 1]?.id ?? null;
  const i = S.panes.indexOf(pane);
  if (i >= 0) withPane(i, renderTermTabs);
  if (!pane.terms.length && pane.view) pane.view.termBox.hidden = !pane.termOpen;
}

function renderTermTabs() {
  const pane = P();
  const v = pane.view;
  if (!v) return;
  const tabs = pane.terms.map((t, k) => h('button', {
    class: 'ttab' + (t.id === pane.termActive ? ' on' : '') + (t.alive === false ? ' dead' : ''), type: 'button',
    onclick: () => { pane.termActive = t.id; renderTermTabs(); },
  }, ic('terminal'), `${t.title} ${k + 1}`,
  h('span', { class: 'ttab-x', tip: 'Cerrar la terminal (termina la shell)', onclick: (e) => { e.stopPropagation(); killTerm(t.id); } }, ic('x'))));
  fill(v.termTabs, tabs,
    ib('plus', 'Nueva terminal', () => newTerm()),
    h('div', { class: 'grow' }),
    h('button', { class: 'btn small ghost', type: 'button', tip: 'Pega lo seleccionado en la terminal (o sus últimas líneas) en el mensaje para el agente', onclick: termToChat }, ic('message'), 'Enviar al chat'),
    ib('chevD', 'Ocultar (Ctrl T)', () => toggleTerm(false)));
  // pintar solo la terminal activa
  for (const t of pane.terms) {
    if (!t.el) t.el = h('div', { class: 'tview' });
    t.el.hidden = t.id !== pane.termActive;
    if (t.el.parentNode !== v.termBody) v.termBody.append(t.el);
  }
  for (const el of [...v.termBody.children]) if (!pane.terms.some((t) => t.el === el)) el.remove();
  const act = pane.terms.find((t) => t.id === pane.termActive);
  if (act) {
    if (!act.term) attachTerm(act);
    requestAnimationFrame(() => { try { act.fit?.fit(); } catch {} act.term?.focus(); });
  }
}

async function attachTerm(t) {
  const { Terminal } = await import('./vendor/xterm.mjs');
  const { FitAddon } = await import('./vendor/xterm-fit.mjs');
  if (t.term) return;
  const term = new Terminal({
    fontFamily: "'Hack', 'JetBrains Mono', 'DejaVu Sans Mono', monospace", fontSize: 13, lineHeight: 1.15,
    theme: termTheme(), minimumContrastRatio: 4.5, cursorBlink: true, scrollback: 8000, allowTransparency: false, macOptionIsMeta: true,
  });
  const fit = new FitAddon();
  term.loadAddon(fit);
  term.open(t.el);
  t.term = term;
  t.fit = fit;
  const ws = new WebSocket(`ws://${location.host}/ui/term/${t.id}`);
  ws.binaryType = 'arraybuffer';
  t.ws = ws;
  const send = (o) => { if (ws.readyState === 1) ws.send(JSON.stringify(o)); };
  ws.onmessage = (e) => term.write(new Uint8Array(e.data));
  ws.onopen = () => { try { fit.fit(); } catch {} send({ t: 'resize', c: term.cols, r: term.rows }); };
  ws.onclose = () => { t.ws = null; };
  term.onData((d) => send({ t: 'in', d }));
  term.onResize(({ cols, rows }) => send({ t: 'resize', c: cols, r: rows }));
  // Ctrl+Shift+C / Ctrl+Shift+V copian y pegan (Ctrl+C sigue siendo interrumpir en la shell)
  term.attachCustomKeyEventHandler((e) => {
    if (e.type === 'keydown' && e.ctrlKey && !e.shiftKey && !e.altKey && e.code === 'KeyT') return false; // Ctrl+T oculta la terminal
    if (e.type !== 'keydown' || !e.ctrlKey || !e.shiftKey) return true;
    if (e.code === 'KeyC') { const s = term.getSelection(); if (s) copy(s, 'Copiado de la terminal'); return false; }
    if (e.code === 'KeyV') { navigator.clipboard.readText().then((x) => send({ t: 'in', d: x })).catch(() => {}); return false; }
    return true;
  });
  t.ro = new ResizeObserver(() => { if (!t.el.hidden) { try { fit.fit(); } catch {} } });
  t.ro.observe(t.el);
  try { fit.fit(); } catch {}
  term.focus();
}

async function newTerm() {
  const pane = P();
  const s = session(pane.sid);
  if (!s) return;
  const t = await act('term_new', { owner: s.id, cwd: s.opts.cwd, cols: 100, rows: 20 });
  if (!t) return;
  pane.terms.push({ id: t.id, title: t.title, alive: true });
  pane.termActive = t.id;
  renderTermTabs();
}

async function killTerm(id) {
  const pane = P();
  await act('term_kill', { id });
  const t = pane.terms.find((x) => x.id === id);
  if (t) { try { t.ws?.close(); t.ro?.disconnect(); t.term?.dispose(); } catch {} t.el?.remove(); }
  pane.terms = pane.terms.filter((x) => x.id !== id);
  if (pane.termActive === id) pane.termActive = pane.terms[pane.terms.length - 1]?.id ?? null;
  if (!pane.terms.length) toggleTerm(false);
  else renderTermTabs();
}

/** Lleva la selección de la terminal (o las últimas líneas visibles) al compositor como bloque de código. */
function termToChat() {
  const pane = P();
  const t = pane.terms.find((x) => x.id === pane.termActive);
  if (!t?.term || !pane.view) return;
  let text = t.term.getSelection();
  if (!text.trim()) {
    const b = t.term.buffer.active;
    const lines = [];
    for (let y = Math.max(0, b.length - 60); y < b.length; y++) lines.push(b.getLine(y)?.translateToString(true) ?? '');
    text = lines.join('\n').replace(/\n+$/, '');
  }
  if (!text.trim()) return;
  const ta = pane.view.ta;
  ta.value = (ta.value ? ta.value.replace(/\s*$/, '\n\n') : 'Esto salió en la terminal:\n\n') + '```\n' + text.trim() + '\n```\n';
  S.drafts[pane.sid] = ta.value;
  pane.view.autosize?.();
  renderComposerState();
  ta.focus();
  ta.setSelectionRange(ta.value.length, ta.value.length);
}

/** Arrastrar el borde superior para cambiar la altura de la terminal. */
function termResizer(box) {
  const grip = h('div', { class: 'term-grip', tip: 'Arrastra para cambiar la altura' });
  grip.addEventListener('mousedown', (e) => {
    e.preventDefault();
    const startY = e.clientY, startH = box.offsetHeight;
    const move = (ev) => { box.style.height = Math.max(120, Math.min(innerHeight * 0.75, startH + startY - ev.clientY)) + 'px'; };
    const up = () => { removeEventListener('mousemove', move); removeEventListener('mouseup', up); store.set('termH', box.offsetHeight); };
    addEventListener('mousemove', move);
    addEventListener('mouseup', up);
  });
  return grip;
}

// ---------------------------------------------------------------- panel lateral: archivos, cambios, restaurar, vista previa

const SIDE_TABS = [
  ['files', 'folder', 'Archivos', 'Ctrl E'],
  ['git', 'git', 'Cambios', 'Ctrl G'],
  ['ckpt', 'history', 'Restaurar', ''],
  ['branches', 'branch', 'Ramas', ''],
  ['preview', 'globe', 'Vista previa', 'Ctrl B'],
];

/** Abre/cierra el panel lateral en una pestaña (misma pestaña = cerrar). */
function toggleSide(tab, force) {
  const pane = P();
  if (!pane.view) return;
  const open = force ?? pane.side !== tab;
  pane.side = open ? tab : null;
  store.set('side', pane.side);
  if (pane.side) store.set('lastSide', pane.side);
  pane.view.panel.hidden = !pane.side;
  renderHeader();
  if (pane.side) renderSidePanel();
  if (pane.side === 'git') refreshGit();
}
const toggleGit = (force) => toggleSide('git', force);

function renderSidePanel() {
  const pane = P();
  const v = pane.view;
  if (!v || !pane.side) return;
  const tabs = h('div', { class: 'sp-tabs' },
    SIDE_TABS.map(([k, icon, label, key]) => h('button', {
      class: 'sp-tab' + (pane.side === k ? ' on' : ''), type: 'button', tip: key ? `${label} (${key})` : label,
      onclick: () => toggleSide(k, true),
    }, ic(icon), h('span', null, label))),
    h('div', { class: 'grow' }),
    ib('x', 'Cerrar el panel', () => toggleSide(pane.side, false)));
  const body = h('div', { class: 'sp-body' });
  fill(v.panel, panelResizer(v.panel), tabs, body);
  v.panel.body = body;
  if (pane.side === 'git') renderGitPanel();
  else if (pane.side === 'files') renderFiles();
  else if (pane.side === 'ckpt') renderCheckpoints();
  else if (pane.side === 'branches') renderBranches();
  else if (pane.side === 'preview') renderPreview();
}

/** Arrastrar el borde izquierdo para cambiar el ancho del panel (doble clic: ancho normal). */
function panelResizer(panel) {
  const grip = h('div', { class: 'panel-grip' });
  const set = (w) => document.documentElement.style.setProperty('--panel-w', w + 'px');
  grip.addEventListener('dblclick', () => { set(PANEL_W); store.set('panelW', PANEL_W); });
  grip.addEventListener('mousedown', (e) => {
    e.preventDefault();
    const x0 = e.clientX, w0 = panel.offsetWidth;
    let w = w0;
    grip.classList.add('drag');
    document.body.classList.add('dragging'); // que el iframe no se quede con el ratón
    const move = (ev) => { w = Math.round(Math.min(1100, Math.max(300, w0 + x0 - ev.clientX))); set(w); };
    const up = () => {
      removeEventListener('mousemove', move);
      removeEventListener('mouseup', up);
      grip.classList.remove('drag');
      document.body.classList.remove('dragging');
      if (w !== w0) store.set('panelW', panel.offsetWidth);
    };
    addEventListener('mousemove', move);
    addEventListener('mouseup', up);
  });
  return grip;
}
const PANEL_W = 440;

// ---- resaltado de sintaxis (highlight.js, se carga al primer uso)

let hljsP = null;
const getHljs = () => (hljsP ||= import('./vendor/highlight.mjs').then((m) => m.default).catch(() => null));
const EXT_LANG = {
  js: 'javascript', mjs: 'javascript', cjs: 'javascript', jsx: 'javascript', ts: 'typescript', tsx: 'typescript',
  py: 'python', rs: 'rust', go: 'go', rb: 'ruby', java: 'java', kt: 'kotlin', c: 'c', h: 'c', cpp: 'cpp', cc: 'cpp',
  hpp: 'cpp', cs: 'csharp', php: 'php', sh: 'bash', bash: 'bash', zsh: 'bash', fish: 'bash', json: 'json', toml: 'ini',
  ini: 'ini', cfg: 'ini', yml: 'yaml', yaml: 'yaml', md: 'markdown', html: 'xml', htm: 'xml', xml: 'xml', svg: 'xml',
  vue: 'xml', css: 'css', scss: 'scss', less: 'less', sql: 'sql', lua: 'lua', swift: 'swift', dart: 'dart', r: 'r',
  diff: 'diff', patch: 'diff', makefile: 'makefile', dockerfile: 'dockerfile', graphql: 'graphql', tex: 'latex',
};
/** Colorea los bloques de código dentro de `el` que tengan lenguaje conocido. */
async function highlightIn(el) {
  const codes = el.querySelectorAll('pre code[class*="language-"]:not(.hl)');
  if (!codes.length) return;
  const hl = await getHljs();
  if (!hl) return;
  for (const c of codes) {
    c.classList.add('hl');
    const lang = (c.className.match(/language-([\w+#-]+)/) || [])[1];
    const l = EXT_LANG[lang] || lang;
    if (!l || !hl.getLanguage(l) || c.textContent.length > 200000) continue;
    try { c.innerHTML = hl.highlight(c.textContent, { language: l, ignoreIllegals: true }).value; } catch {}
  }
}

// ---- archivos

const PATH_RE = /^(?:\.{0,2}\/|~\/)?[\w@.+-]+(?:\/[\w@.+-]+)*\.[A-Za-z0-9]{1,8}(?::\d+)?$/;

/** Abre un archivo en el visor del panel activo (ruta relativa a la carpeta de la sesión, o absoluta). */
function openFile(path, line) {
  const pane = P();
  if (!pane.view) return;
  const m = /^(.*?):(\d+)$/.exec(path);
  if (m && !line) { path = m[1]; line = +m[2]; }
  pane.fileView = { path, line };
  toggleSide('files', true);
}

async function renderFiles() {
  const pane = P();
  const v = pane.view;
  const s = session(pane.sid);
  if (!v || !s) return;
  const body = v.panel.body;
  const cwd = s.opts.cwd;
  if (pane.fileView) return renderViewer(pane, s, body);
  const filter = h('input', { class: 'inp sp-filter', placeholder: 'Buscar archivo…', value: pane.fileFilter || '', spellcheck: false });
  const list = h('div', { class: 'tree' }, h('div', { class: 'empty' }, 'Leyendo archivos…'));
  fill(body, h('div', { class: 'sp-row' }, filter, ib('refresh', 'Volver a leer', () => { delete S.files[cwd]; renderFiles(); }),
    ib('folderOpen', 'Abrir la carpeta en el editor', () => act('open_in', { what: 'editor', cwd }))), list);
  const files = await sessionFiles(cwd);
  if (P() !== pane || pane.fileView || pane.side !== 'files') return;
  const changed = new Map((S.git[cwd]?.files || []).map((f) => [f.path, f.status]));
  const open = (pane.openDirs ||= new Set());
  const fileRow = (p, depth, label) => {
    const st = changed.get(p);
    const [code, color] = st ? GIT_ST[st] || ['?', 'var(--weak)'] : [null, null];
    return h('div', { class: 'tnode file', style: `padding-left:${8 + depth * 14}px`, tip: p, onclick: () => openFile(p) },
      ic('file'), h('span', { class: 'ellipsis', style: color ? `color:${color}` : null }, label ?? p.split('/').pop()),
      label ? h('span', { class: 'tdir ellipsis' }, p.slice(0, p.length - p.split('/').pop().length)) : null,
      code ? h('span', { class: 'gs', style: `color:${color}` }, code) : null);
  };
  const paint = () => {
    const q = filter.value.trim();
    pane.fileFilter = q;
    if (q) {
      const hits = files.map((p) => [p, fuzzy(p, q)]).filter(([, sc]) => sc >= 0).sort((a, b) => b[1] - a[1]).slice(0, 300);
      fill(list, hits.length ? hits.map(([p]) => fileRow(p, 0, p.split('/').pop())) : h('div', { class: 'empty' }, 'Sin resultados'));
      return;
    }
    // árbol: carpetas primero, cerradas salvo las que abriste
    const root = { dirs: new Map(), files: [] };
    for (const p of files) {
      const parts = p.split('/');
      let node = root;
      for (const d of parts.slice(0, -1)) {
        if (!node.dirs.has(d)) node.dirs.set(d, { dirs: new Map(), files: [] });
        node = node.dirs.get(d);
      }
      node.files.push(p);
    }
    const out = [];
    const walk = (node, prefix, depth) => {
      for (const [name, sub] of [...node.dirs].sort((a, b) => a[0].localeCompare(b[0]))) {
        const full = prefix + name;
        const isOpen = open.has(full);
        out.push(h('div', { class: 'tnode dir' + (isOpen ? ' open' : ''), style: `padding-left:${8 + depth * 14}px`, onclick: () => {
          if (open.has(full)) open.delete(full); else open.add(full);
          paint();
        } }, ic('chevR', 'chev'), ic(isOpen ? 'folderOpen' : 'folder'), h('span', { class: 'ellipsis' }, name)));
        if (isOpen) walk(sub, full + '/', depth + 1);
      }
      for (const p of node.files.sort()) out.push(fileRow(p, depth));
    };
    walk(root, '', 0);
    fill(list, out.length ? out : h('div', { class: 'empty' }, 'Carpeta vacía'));
  };
  filter.addEventListener('input', paint);
  filter.addEventListener('keydown', (e) => { if (e.key === 'Enter') list.querySelector('.tnode.file')?.click(); });
  paint();
}

async function renderViewer(pane, s, body) {
  const { path, line } = pane.fileView;
  const back = h('button', { class: 'btn small ghost', type: 'button', onclick: () => { pane.fileView = null; renderFiles(); } }, ic('arrowLeft'), 'Archivos');
  const head = h('div', { class: 'sp-row viewer-head' }, back, h('span', { class: 'viewer-path ellipsis', tip: path }, path));
  const content = h('div', { class: 'viewer' }, h('div', { class: 'empty' }, 'Abriendo…'));
  fill(body, head, content);
  let f;
  try {
    f = await rpc('read_file', { cwd: s.opts.cwd, path });
  } catch (e) {
    fill(content, h('div', { class: 'empty' }, e.message));
    return;
  }
  if (pane.fileView?.path !== path) return;
  const rel = f.path.startsWith(s.opts.cwd + '/') ? f.path.slice(s.opts.cwd.length + 1) : f.path;
  const ext = (f.path.split('.').pop() || '').toLowerCase();
  const isMd = ext === 'md' || ext === 'markdown';
  append(head, [
    h('span', { class: 'help viewer-size' }, f.size < 1024 ? `${f.size} B` : `${Math.round(f.size / 1024)} KB`),
    isMd ? h('button', { class: 'btn small ghost', type: 'button', onclick: () => { pane.mdRaw = !pane.mdRaw; renderViewer(pane, s, body); } }, pane.mdRaw ? 'Ver renderizado' : 'Ver código') : null,
    ib('message', 'Mencionar en el mensaje (@)', () => {
      const ta = pane.view.ta;
      ta.value = (ta.value && !/\s$/.test(ta.value) ? ta.value + ' ' : ta.value) + '@' + rel + ' ';
      S.drafts[pane.sid] = ta.value;
      renderComposerState();
      ta.focus();
    }),
    ib('copy', 'Copiar la ruta', () => copy(f.path, 'Ruta copiada')),
    f.app ? ib('external', `Abrir con ${f.app}`, () => act('open_file', { cwd: s.opts.cwd, path: f.path, how: 'default' })) : null,
    ib('folderOpen', 'Mostrar en el explorador de archivos', () => act('open_file', { cwd: s.opts.cwd, path: f.path, how: 'reveal' })),
    ib('pencil', 'Abrir la carpeta en el editor', () => act('open_in', { what: 'editor', cwd: f.path.replace(/\/[^/]*$/, '') }))]);
  if (f.kind === 'image') {
    fill(content, h('div', { class: 'viewer-img' }, h('img', { src: `data:${f.mime};base64,${f.data}`, alt: '', onclick: (e) => viewImage(e.target.src) })));
    return;
  }
  if (f.kind !== 'text') {
    fill(content, h('div', { class: 'empty viewer-out' },
      h('div', null, f.kind === 'big' ? 'Archivo demasiado grande para el visor (más de 2 MB).' : 'Este tipo de archivo no se puede mostrar aquí.'),
      h('div', { class: 'hstack center' },
        f.app ? h('button', { class: 'btn primary small', type: 'button', onclick: () => act('open_file', { cwd: s.opts.cwd, path: f.path, how: 'default' }) }, ic('external'), `Abrir con ${f.app}`) : null,
        h('button', { class: 'btn small', type: 'button', onclick: () => act('open_file', { cwd: s.opts.cwd, path: f.path, how: 'reveal' }) }, ic('folderOpen'), 'Mostrar en el explorador'))));
    return;
  }
  if (isMd && !pane.mdRaw) {
    const el = h('div', { class: 'md viewer-md', html: md(f.text) });
    fill(content, el);
    highlightIn(el);
    return;
  }
  const lines = f.text.split('\n');
  const gutter = h('pre', { class: 'gutter' }, lines.map((_, i) => `${i + 1}\n`).join(''));
  const code = h('code', { class: `language-${EXT_LANG[ext] || ext || 'plaintext'}` }, f.text);
  const pre = h('pre', { class: 'code-pre' }, code);
  fill(content, h('div', { class: 'viewer-code' }, gutter, pre));
  await highlightIn(content);
  if (line) {
    const lh = parseFloat(getComputedStyle(pre).lineHeight) || 19;
    content.scrollTop = Math.max(0, (line - 4) * lh);
    const mark = h('div', { class: 'line-mark', style: `top:${(line - 1) * lh + 8}px` });
    content.querySelector('.viewer-code').append(mark);
  }
}

// ---- puntos de restauración

async function renderCheckpoints() {
  const pane = P();
  const s = session(pane.sid);
  const v = pane.view;
  if (!s || !v) return;
  const body = v.panel.body;
  let list = [];
  try { list = await rpc('ckpt_list', { sid: s.id }); } catch {}
  if (P() !== pane || pane.side !== 'ckpt') return;
  const g = S.git[s.opts.cwd];
  const rows = [...list].reverse().map((c, i) => h('div', { class: 'ck' },
    h('div', { class: 'ck-main' },
      h('div', { class: 'ck-text ellipsis' }, c.text || '(sin texto)'),
      h('div', { class: 'help' }, `${ago(c.t)}${i === 0 ? ' · el más reciente' : ''}`)),
    h('button', { class: 'btn small', type: 'button', tip: 'Deja los archivos como estaban antes de este mensaje', onclick: () => restoreCheckpoint(s, c) }, ic('history'), 'Restaurar')));
  fill(body,
    h('div', { class: 'sp-pad help' }, 'Antes de cada mensaje Orquesta guarda una foto de los archivos de la carpeta. Restaurar deja todo como estaba en ese momento; el estado actual se guarda primero, así que también puedes deshacerlo.'),
    g && !g.isRepo ? h('div', { class: 'sp-pad help warn' }, 'Funciona solo en repositorios git: esta carpeta no lo es.') : null,
    rows.length ? h('div', { class: 'ck-list' }, rows) : h('div', { class: 'empty' }, 'Todavía no hay puntos: aparecen al enviar mensajes.'));
}

function restoreCheckpoint(s, c) {
  let tell = true;
  const body = h('div', { class: 'vstack' });
  const render = () => fill(body,
    h('div', null, 'Los archivos de ', h('code', null, shortPath(s.opts.cwd)), ' vuelven a como estaban antes de:'),
    h('div', { class: 'ck-quote' }, c.text || '(sin texto)'),
    h('div', { class: 'help' }, 'Los archivos nuevos desde entonces se borran (los ignorados por git no se tocan). El estado actual queda guardado como punto, para deshacer.'),
    toggleRow('Avisarle al agente', tell, (x) => { tell = x; render(); }, 'Le envía un mensaje para que sepa que los archivos cambiaron'));
  render();
  const m = modal({
    title: 'Restaurar archivos', body,
    foot: footer('Restaurar', async () => {
      m.close();
      const undo = await act('ckpt_restore', { sid: s.id, commit: c.commit });
      if (undo === undefined) return;
      toast('Archivos restaurados. Para deshacer, restaura «(estado antes de restaurar)».');
      if (tell) await act('send', { sid: s.id, text: `(Orquesta) Restauré los archivos al estado anterior a mi mensaje «${(c.text || '').slice(0, 80)}». Ten en cuenta que los cambios hechos después ya no están.` });
      refreshGit();
      S.panes.forEach((p, i) => { if (p.sid === s.id && p.side === 'ckpt') withPane(i, renderSidePanel); });
    }, { onCancel: () => m.close() }),
  });
}

/** Desde un mensaje del chat: restaurar al punto guardado justo antes de él. */
async function restoreFromMessage(text) {
  const s = session(S.current);
  if (!s) return;
  let list = [];
  try { list = await rpc('ckpt_list', { sid: s.id }); } catch {}
  const key = text.slice(0, 120);
  const c = [...list].reverse().find((x) => x.text === key || key.startsWith(x.text));
  if (!c) { toast('No hay un punto de restauración para ese mensaje (solo en repos git y mensajes enviados desde Orquesta).', 'warn'); return; }
  restoreCheckpoint(s, c);
}

// ---- ramas y marcadores
// Una rama es una conversación nueva con el historial exactamente igual hasta un punto (la original no cambia).
// Un marcador («respaldar aquí») guarda un mensaje con nombre para volver a él cuando quieras.

const ACP_BRANCH = 'Las ramas y los marcadores solo funcionan con conversaciones de Claude: OpenCode y Codex no permiten reanudar desde un punto exacto.';

/** Vuelve a pedir los marcadores de la sesión de un panel y los dibuja en su chat. */
async function refreshMarks(pane) {
  const sid = pane.sid;
  const s = session(sid);
  if (!s || !pane.chat || !pane.chat.canBranch) { pane.chat?.paintMarks([], s); return; }
  let list = [];
  try { list = await rpc('marks', { id: sid }); } catch {}
  if (pane.sid === sid && pane.chat) pane.chat.paintMarks(list, session(sid));
}

/** Menú de un mensaje: continuar en una rama, editar y reenviar, respaldar. */
function msgBranchMenu(at, sid, uuid, kind) {
  popMenu(at, [
    { label: 'Continuar desde aquí en una rama nueva', icon: 'branch', desc: kind === 'agent' ? '' : 'con su respuesta', run: () => branchModal(sid, uuid, 'continue') },
    kind === 'user' ? { label: 'Editar y reenviar en una rama nueva', icon: 'pencil', run: () => branchModal(sid, uuid, 'edit') } : null,
    { label: 'Respaldar aquí (marcador)…', icon: 'bookmark', run: () => markModal(sid, uuid) },
    '-',
    { label: 'Ver ramas y marcadores', icon: 'list', run: () => toggleSide('branches', true) },
  ].filter(Boolean), { align: kind === 'agent' ? 'left' : 'right' });
}

/** Crear un marcador (o renombrarlo si se pasa `m`). Sin uuid: en el último mensaje guardado. */
function markModal(id, uuid, m) {
  const inp = h('input', { class: 'inp', value: m?.name || '', placeholder: 'p. ej. «antes de cambiar la base de datos» (opcional)', autofocus: true, maxlength: 80 });
  const save = async () => {
    const ok = m ? await act('mark_rename', { id, mark: m.id, name: inp.value }) : await act('mark_add', { id, uuid, name: inp.value }, 'Marcador guardado: desde él puedes continuar en una rama cuando quieras');
    if (ok !== undefined) md_.close();
  };
  const md_ = modal({
    title: m ? 'Renombrar marcador' : 'Respaldar aquí', width: 460,
    body: [h('div', { class: 'field' }, h('label', null, 'Nombre del marcador'), inp),
      m ? null : h('div', { class: 'help' }, uuid
        ? 'Marca este punto de la conversación. Más tarde puedes volver a él y seguir desde ahí en una rama nueva, con el contexto exactamente igual que ahora.'
        : 'Marca el último mensaje de la conversación. Más tarde puedes volver a este punto y seguir desde ahí en una rama nueva.')],
    foot: footer(m ? 'Guardar' : 'Guardar marcador', save, { onCancel: () => md_.close() }),
  });
  inp.addEventListener('keydown', (e) => { if (e.key === 'Enter') { e.preventDefault(); save(); } });
}

/** Diálogo para crear una rama desde un mensaje. mode: 'continue' (con la respuesta) o 'edit' (antes del mensaje). */
async function branchModal(sid, uuid, mode) {
  let info;
  try { info = await rpc('branch_preview', { id: sid, uuid, mode }); } catch (e) { toast(e.message, 'err'); return; }
  let files = 'keep', busy = false;
  const name = h('input', { class: 'inp', placeholder: info.name, spellcheck: false });
  const canRestore = info.files === 'checkpoint' || info.files === 'current';
  const opts = [
    ['keep', 'Dejar los archivos como están', 'La rama trabaja en la misma carpeta, con los archivos tal como están ahora.', true],
    ['restore', 'Devolver la carpeta a ese punto', info.files === 'current' ? 'Ya están como en ese punto: no hubo mensajes después.' : `Restaura ${shortPath(info.cwd)} a como estaba entonces. Afecta también a la conversación original, que usa la misma carpeta (el estado actual queda guardado para deshacer).`, canRestore],
    ['worktree', 'Carpeta aislada (worktree) con los archivos de ese punto', 'La rama trabaja en su propia copia del repositorio: ni ella ni la original se pisan.', canRestore],
  ];
  const why = { norepo: 'La carpeta no es un repositorio git: los archivos no se pueden restaurar ni aislar.', missing: 'No hay foto de los archivos de ese momento (solo se guardan en repos git y para mensajes enviados desde Orquesta).' }[info.files];
  const body = h('div', { class: 'vstack' });
  const render = () => fill(body,
    h('div', { class: 'help' }, mode === 'edit'
      ? 'Se crea una conversación nueva con el historial exactamente igual hasta justo antes de este mensaje; el mensaje queda en el cuadro de texto para que lo cambies y lo envíes.'
      : 'Se crea una conversación nueva con el historial exactamente igual hasta la respuesta a este mensaje. Lo que vino después no existe en la rama.'),
    info.empty ? h('div', { class: 'help' }, 'Es el primer mensaje: la rama empieza vacía.') : null,
    h('div', { class: 'ck-quote' }, info.label || '(sin texto)'),
    h('div', { class: 'help' }, 'La conversación original no cambia y cada rama sigue por su cuenta.'),
    info.openTurn ? h('div', { class: 'help warn' }, 'Ese turno todavía está en curso: espera a que termine (o interrúmpelo) para ramificar desde ahí.') : null,
    h('div', { class: 'field' }, h('label', null, 'Archivos'),
      h('div', { class: 'vstack tight' }, opts.map(([k, label, sub, ok]) => h('button', {
        class: 'opt block' + (files === k ? ' on' : ''), type: 'button', disabled: !ok, onclick: () => { files = k; render(); },
      }, h('span', null, label), h('small', null, sub)))),
      why ? h('div', { class: 'help' }, why) : null),
    h('div', { class: 'field' }, h('label', null, 'Nombre'), name),
  );
  render();
  const go = async () => {
    if (busy || info.openTurn) return;
    busy = true;
    let r;
    try { r = await rpc('branch_create', { id: sid, uuid, mode, files, name: name.value.trim() }); } catch (e) { busy = false; toast(e.message, 'err'); return; }
    m.close();
    if (r.prefill) S.drafts[r.id] = r.prefill;
    await select(r.id);
    if (r.images?.length && S.current === r.id) { S.attach = r.images.map((im, i) => ({ ...im, name: `imagen ${i + 1}` })); renderThumbs(); renderComposerState(); }
    if (r.prefill && S.view) { S.view.ta.value = r.prefill; S.view.autosize?.(); renderComposerState(); S.view.ta.focus(); }
    toast(r.note || (mode === 'edit' ? 'Rama creada: edita el mensaje y envíalo' : 'Rama creada: sigue desde aquí'));
  };
  const m = modal({ title: mode === 'edit' ? 'Editar y reenviar en una rama' : 'Continuar en una rama nueva', width: 520, body,
    foot: footer('Crear rama', go, { onCancel: () => m.close() }) });
}

/** En la cabecera: «rama N de …» o cuántas ramas/marcadores tiene. Clic: panel de ramas. */
function forkChip(s) {
  const o = s.opts;
  if (isAcpAcc(acc(o.account))) return null;
  const forks = S.history.find((x) => x.id === s.id)?.forks || 0;
  if (!o.fork && !forks) return null;
  const label = o.fork ? `rama ${o.fork.n || ''}`.trim() : plural(forks, 'rama');
  const tip = o.fork ? `Rama de «${histTitle(o.fork.from) || o.fork.from_title}». Clic: ramas y marcadores` : 'Ramas y marcadores de esta conversación';
  return h('button', { class: 'branch-chip fork-chip' + (P().side === 'branches' ? ' on' : ''), type: 'button', tip, onclick: () => toggleSide('branches') },
    ic('branch'), h('span', { class: 'ellipsis' }, label));
}

/** Panel lateral: la conversación original, sus ramas (en árbol) y los marcadores de cada una. */
async function renderBranches() {
  const pane = P();
  const s = session(pane.sid);
  const v = pane.view;
  if (!s || !v) return;
  const body = v.panel.body;
  if (isAcpAcc(acc(s.opts.account))) { fill(body, h('div', { class: 'sp-pad help' }, ACP_BRANCH)); return; }
  let tree = null, err = null;
  try { tree = await rpc('branch_tree', { id: s.id }); } catch (e) { err = e.message; }
  if (P() !== pane || pane.side !== 'branches') return;
  const markRow = (n, m) => h('div', { class: 'br-mark' },
    ic('bookmark'),
    h('div', { class: 'br-main' },
      h('div', { class: 'ellipsis' }, m.name || 'Marcador'),
      h('div', { class: 'help ellipsis' }, `${m.label} · ${ago(m.t)}`)),
    h('button', { class: 'btn small', type: 'button', tip: 'Crear una rama que continúa desde este marcador', onclick: () => branchModal(n.id, m.uuid, 'continue') }, ic('branch'), 'Continuar'),
    ib('more', 'Más', (e) => popMenu(e.currentTarget, [
      { label: 'Renombrar…', icon: 'pencil', run: () => markModal(n.id, m.uuid, m) },
      { label: 'Quitar el marcador', icon: 'trash', danger: true, run: () => act('mark_delete', { id: n.id, mark: m.id }) },
    ], { align: 'right' }), 'sm'));
  const node = (n) => {
    const f = n.fork;
    const st = n.open ? n.status : null;
    const sub = f ? `${f.mode === 'edit' ? 'editó' : 'sigue tras'} «${f.label || '…'}»` : 'conversación original';
    const extra = [f?.files === 'worktree' || n.worktree ? 'worktree' : null, f?.files === 'restore' ? 'archivos restaurados' : null].filter(Boolean);
    const el = h('div', { class: 'br-node' + (n.current ? ' cur' : '') + (n.depth ? ' sub' : ''), vars: { '--depth': n.depth, '--c': accColor(n.account) } },
      h('div', { class: 'br-head', tabindex: '0', role: 'button', onclick: (e) => (n.current ? null : e.ctrlKey ? openInOtherPane(n.id) : select(n.id)),
        onkeydown: (e) => { if (e.key === 'Enter' && !n.current) select(n.id); } },
      n.depth ? h('span', { class: 'br-ic' }, ic('branch')) : mark(st, accColor(n.account)),
      h('div', { class: 'br-main' },
        h('div', { class: 'br-title ellipsis', tip: n.full !== n.title ? n.full : null }, n.title),
        h('div', { class: 'help ellipsis', tip: f?.label || '' }, sub, extra.length ? ` · ${extra.join(' · ')}` : '', n.created ? ` · ${ago(n.created)}` : '')),
      n.current ? h('span', { class: 'badge' }, 'aquí') : st && st !== 'idle' && st !== 'stopped' ? h('span', { class: 'st', vars: { '--c': (STATUS[st] || STATUS.stopped)[1] } }, (STATUS[st] || STATUS.stopped)[0]) : null,
      n.current ? null : ib('columns', 'Abrir en el otro panel', (e) => { e.stopPropagation(); openInOtherPane(n.id); }, 'sm hover-only')),
      n.marks.map((m) => markRow(n, m)));
    return el;
  };
  const nodes = tree?.nodes || [];
  // «Título · rama 2» debajo de «Título» → «Rama 2» (el título completo queda en el aviso)
  const rootTitle = nodes[0]?.title;
  for (const n of nodes) {
    n.full = n.title;
    if (n.depth && rootTitle && n.title.startsWith(rootTitle + ' · ')) n.title = n.title.slice(rootTitle.length + 3).replace(/^./, (c) => c.toUpperCase());
  }
  fill(body,
    h('div', { class: 'sp-pad vstack tight' },
      h('div', { class: 'help' }, 'Marca un punto con «Respaldar aquí» o, desde cualquier mensaje (botón ', ic('branch'), '), sigue en una rama nueva con el contexto exactamente igual que entonces. La original no cambia y cada rama continúa por su cuenta.'),
      h('div', { class: 'hstack' },
        h('button', { class: 'btn small', type: 'button', onclick: () => markModal(s.id) }, ic('bookmark'), 'Respaldar aquí'),
        h('div', { class: 'grow' }),
        h('span', { class: 'help' }, nodes.length > 1 ? plural(nodes.length - 1, 'rama') : ''))),
    err ? h('div', { class: 'sp-pad help warn' }, err) : null,
    h('div', { class: 'br-list' }, nodes.map(node)),
    nodes.length === 1 && !nodes[0].marks.length ? h('div', { class: 'empty' }, 'Todavía no hay ramas ni marcadores.') : null);
}

// ---- vista previa

const URL_RE = /https?:\/\/(?:localhost|127\.0\.0\.1|0\.0\.0\.0|\[::1\]):\d{2,5}[^\s"'<>)\]`]*/g;
function detectUrls(pane) {
  const found = new Set();
  const txt = (pane.chat?.msgs?.innerText || '').slice(-40000);
  for (const m of txt.matchAll(URL_RE)) found.add(m[0].replace('0.0.0.0', 'localhost').replace(/[.,;:]+$/, ''));
  for (const t of pane.terms || []) {
    const b = t.term?.buffer?.active;
    if (!b) continue;
    for (let y = Math.max(0, b.length - 400); y < b.length; y++) {
      for (const m of (b.getLine(y)?.translateToString(true) || '').matchAll(URL_RE)) found.add(m[0].replace('0.0.0.0', 'localhost').replace(/[.,;:]+$/, ''));
    }
  }
  return [...found].slice(-6).reverse();
}

function renderPreview() {
  const pane = P();
  const s = session(pane.sid);
  const v = pane.view;
  if (!s || !v) return;
  const body = v.panel.body;
  const urls = store.get('previewUrls', {});
  const urlInp = h('input', { class: 'inp mono sp-filter', placeholder: 'http://localhost:3000', value: pane.previewUrl || urls[s.opts.cwd] || '', spellcheck: false });
  const frameBox = h('div', { class: 'preview-box' });
  const load = (u) => {
    u = (u || urlInp.value).trim();
    if (!u) { fill(frameBox, h('div', { class: 'empty' }, 'Escribe la dirección de tu app (por ejemplo la que muestra el servidor de desarrollo) o elige una detectada.')); return; }
    if (!/^https?:\/\//.test(u)) u = 'http://' + u;
    urlInp.value = u;
    pane.previewUrl = u;
    urls[s.opts.cwd] = u;
    store.set('previewUrls', urls);
    const f = h('iframe', { class: 'preview', src: u, sandbox: 'allow-scripts allow-same-origin allow-forms allow-popups allow-modals allow-downloads' });
    fill(frameBox, f);
    pane.previewFrame = f;
  };
  urlInp.addEventListener('keydown', (e) => { if (e.key === 'Enter') load(); });
  const detected = detectUrls(pane);
  const auto = store.get('previewAuto', true);
  fill(body,
    h('div', { class: 'sp-row' }, urlInp,
      ib('refresh', 'Recargar', () => { if (pane.previewFrame) pane.previewFrame.src = pane.previewFrame.src; else load(); }),
      ib('globe', 'Abrir en el navegador', () => urlInp.value && window.open(urlInp.value, '_blank'))),
    h('div', { class: 'sp-row wrap' },
      detected.map((u) => h('button', { class: 'chip', type: 'button', tip: 'Detectada en el chat o la terminal', onclick: () => load(u) }, u.replace(/^https?:\/\//, ''))),
      h('div', { class: 'grow' }),
      h('label', { class: 'help check-lbl', tip: 'Recarga sola cuando el agente edita archivos o termina' },
        h('input', { type: 'checkbox', checked: auto, onchange: (e) => store.set('previewAuto', e.target.checked) }), 'auto')),
    frameBox,
    h('div', { class: 'help sp-note' }, '¿Se ve en blanco? Algunas páginas no permiten mostrarse dentro de otra app; ábrela en el navegador con el botón del globo.'));
  load(urlInp.value);
}

let previewTimer = 0;
/** Tras ediciones del agente, recarga las vistas previas abiertas (si está activado). */
function bumpPreview(sid) {
  if (!store.get('previewAuto', true)) return;
  clearTimeout(previewTimer);
  previewTimer = setTimeout(() => {
    for (const p of S.panes) {
      if (p.sid === sid && p.side === 'preview' && p.previewFrame) p.previewFrame.src = p.previewFrame.src;
    }
  }, 900);
}

// ---------------------------------------------------------------- panel de cambios (git)

function refreshGit(delay = 0) {
  const pane = P();
  clearTimeout(pane.gitTimer);
  pane.gitTimer = setTimeout(async () => {
    const s = session(pane.sid);
    if (!s) return;
    const cwd = s.opts.cwd;
    try {
      S.git[cwd] = await rpc('git_status', { cwd });
    } catch {
      return;
    }
    // la cabecera de todos los paneles con esa carpeta
    S.panes.forEach((p, i) => {
      if (!p.view || session(p.sid)?.opts.cwd !== cwd) return;
      withPane(i, () => { renderHeader(); if (p.side === 'git') renderGitPanel(); else if (p.side === 'files' && !p.fileView) renderFiles(); });
    });
  }, delay);
}

const GIT_ST = { nuevo: ['A', 'var(--ok)'], modificado: ['M', 'var(--warn)'], borrado: ['D', 'var(--bad)'], renombrado: ['R', 'var(--run)'], conflicto: ['!', 'var(--bad)'] };

// ---- comentarios sobre el diff: los tuyos y los de la revisión, hasta que se mandan al agente

const NOTE_SEV = { alta: 'var(--bad)', media: 'var(--warn)', baja: 'var(--weak)' };
const notesOf = (sid) => S.notes[sid] || [];
function setNotes(sid, list) {
  delete S.notes[sid];
  if (list.length) S.notes[sid] = list;
  const keys = Object.keys(S.notes); // las más antiguas, fuera
  for (const k of keys.slice(0, Math.max(0, keys.length - 60))) delete S.notes[k];
  store.set('notes', S.notes);
}

/** Líneas de un diff con su archivo y su número en la versión vieja y la nueva. */
function parseDiff(text) {
  const rows = [];
  let path = '', o = 0, n = 0, leftO = 0, leftN = 0;
  const lines = text.split('\n');
  if (lines[lines.length - 1] === '') lines.pop();
  for (const line of lines) {
    if (leftO <= 0 && leftN <= 0) {
      if (line.startsWith('diff --git')) { path = line.replace(/^diff --git "?a\/(.*?)"? "?b\/.*/, '$1'); rows.push({ k: 'file', path, text: path }); continue; }
      if (line.startsWith('+++ ') && !line.startsWith('+++ /dev/null')) { // tras un renombre manda el nombre nuevo
        path = line.slice(4).replace(/^"?b\//, '').replace(/["\t]+$/, '');
        const f = rows.findLast((r) => r.k === 'file');
        if (f) f.path = f.text = path;
        continue;
      }
      const m = line.match(/^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/);
      if (m) {
        [o, leftO, n, leftN] = [+m[1], +(m[2] ?? 1), +m[3], +(m[4] ?? 1)];
        rows.push({ k: 'hunk', path, text: line });
      } else if (/^(Binary files|GIT binary|… )/.test(line)) rows.push({ k: 'info', path, text: line });
      continue;
    }
    const c = line[0];
    if (c === '\\') continue;
    if (c === '+') { rows.push({ k: 'add', path, side: 'new', n: n++, text: line }); leftN--; }
    else if (c === '-') { rows.push({ k: 'del', path, side: 'old', n: o++, text: line }); leftO--; }
    else { rows.push({ k: 'ctx', path, side: 'new', n: n++, text: line || ' ' }); o++; leftO--; leftN--; }
  }
  return rows;
}

/** Fila a la que pertenece un comentario: la misma línea o, si el archivo cambió, la más cercana con ese texto. */
function anchorOf(rows, note) {
  const same = rows.filter((r) => r.n != null && r.path === note.path);
  const want = note.code?.length ? note.code[note.code.length - 1] : null;
  const exact = same.find((r) => r.side === note.side && r.n === note.to);
  if (exact && (want == null || exact.text.slice(1) === want)) return exact;
  if (want == null) return note.by ? same.filter((r) => r.side === note.side && r.n <= note.to).pop() : null;
  if (!want.trim()) return null;
  return same.filter((r) => r.text.slice(1) === want).sort((x, y) => Math.abs(x.n - note.to) - Math.abs(y.n - note.to))[0] || null;
}

const noteWhere = (x) => `${x.path}${x.to ? `:${x.from === x.to ? x.to : `${x.from}-${x.to}`}` : ''}${x.side === 'old' ? ' (línea borrada)' : ''}`;

function diffView(text, sid, sel) {
  const pre = h('div', { class: 'diff' });
  const rows = parseDiff(text);
  if (!rows.length) pre.append(h('div', { class: 'empty' }, 'Sin cambios.'));
  const frag = document.createDocumentFragment();
  for (const r of rows) {
    r.el = r.k === 'file' ? h('div', { class: 'dfile' }, r.text)
      : h('div', { class: 'dl ' + r.k, 'data-n': r.n ?? null }, r.text);
    r.el._row = r;
    frag.append(r.el);
  }
  pre.append(frag);
  pre._rows = rows;

  const gutter = (e) => {
    const el = e.target.closest?.('.dl[data-n]');
    return el && e.clientX - Math.max(el.getBoundingClientRect().left, pre.parentElement.getBoundingClientRect().left) < 46 ? el._row : null;
  };
  // clic en el número: comentar esa línea; arrastrar: varias
  pre.addEventListener('mousedown', (e) => {
    const a = e.button === 0 && gutter(e);
    if (!a) return;
    e.preventDefault();
    let b = a;
    const range = () => {
      const [i, j] = [rows.indexOf(a), rows.indexOf(b)].sort((x, y) => x - y);
      return rows.slice(i, j + 1);
    };
    const paint = () => { const on = new Set(range()); for (const r of rows) r.el.classList.toggle('sel', on.has(r)); };
    paint();
    const move = (ev) => {
      const r = document.elementFromPoint(ev.clientX, ev.clientY)?.closest?.('.dl[data-n]')?._row;
      if (!r || r === b || r.path !== a.path || !pre.contains(r.el)) return;
      b = r;
      paint();
    };
    const up = () => {
      removeEventListener('mousemove', move);
      removeEventListener('mouseup', up);
      for (const r of rows) r.el.classList.remove('sel');
      const picked = range().filter((r) => r.n != null);
      const last = picked[picked.length - 1];
      const nums = picked.filter((r) => r.side === last.side).map((r) => r.n);
      editNote(pre, sid, { path: last.path, side: last.side, from: Math.min(...nums), to: last.n, code: picked.slice(-30).map((r) => r.text.slice(1)), marks: picked.slice(-30).map((r) => r.text[0]), text: '' }, last);
    };
    addEventListener('mousemove', move);
    addEventListener('mouseup', up);
  });
  paintNotes(pre, sid, sel);
  return pre;
}

/** Pinta los comentarios guardados bajo su línea; los que ya no la encuentran van arriba con el código citado. */
function paintNotes(pre, sid, sel) {
  pre.querySelectorAll('.dnote:not(.editing)').forEach((x) => x.remove());
  const lost = [];
  for (const x of notesOf(sid)) {
    if (sel && x.path !== sel) continue;
    const at = anchorOf(pre._rows, x);
    if (!at) { lost.push(x); continue; }
    let last = at.el;
    while (last.nextElementSibling?.classList.contains('dnote')) last = last.nextElementSibling;
    last.after(noteCard(pre, sid, x, at, sel));
  }
  for (const x of lost.reverse()) pre.prepend(noteCard(pre, sid, x, null, sel));
}

function noteCard(pre, sid, x, at, sel) {
  const drop = () => { setNotes(sid, notesOf(sid).filter((y) => y.id !== x.id)); paintNotes(pre, sid, sel); renderNoteBar(sid); };
  return h('div', { class: 'dnote' + (x.by ? ' rev' : '') },
    h('div', { class: 'dn-head' },
      x.by ? h('span', { class: 'dn-sev', vars: { '--c': NOTE_SEV[x.sev] || 'var(--weak)' } }, `Revisión · ${x.sev}`) : null,
      h('span', { class: 'ellipsis' }, at ? (x.from !== x.to ? `Líneas ${x.from}-${x.to}` : x.by ? '' : `Línea ${x.to}`) : noteWhere(x)),
      h('div', { class: 'grow' }),
      ib('pencil', 'Editar', () => editNote(pre, sid, x, at)),
      ib('x', 'Quitar', drop)),
    at || !x.code?.length ? null : h('pre', { class: 'dn-code' }, x.code.slice(-6).join('\n')),
    h('div', { class: 'dn-text selectable' }, x.text));
}

function editNote(pre, sid, x, at) {
  const prev = pre.querySelector('.dnote.editing');
  if (prev) prev._save(); // no perder lo que ya estaba escrito
  const ta = h('textarea', { class: 'inp', rows: 3, placeholder: 'Qué quieres que cambie aquí' });
  ta.value = x.text;
  const sel = pre._sel;
  const save = () => {
    const text = ta.value.trim();
    box.remove();
    const list = notesOf(sid);
    if (!text) { if (!x.id) { paintNotes(pre, sid, sel); return; } setNotes(sid, list.filter((y) => y.id !== x.id)); }
    else if (x.id) setNotes(sid, list.map((y) => (y.id === x.id ? { ...y, text } : y)));
    else setNotes(sid, [...list, { ...x, id: crypto.randomUUID(), text }]);
    paintNotes(pre, sid, sel);
    renderNoteBar(sid);
  };
  const cancel = () => { box.remove(); paintNotes(pre, sid, sel); };
  const box = h('div', { class: 'dnote editing' },
    h('div', { class: 'dn-head' }, h('span', { class: 'ellipsis' }, noteWhere(x))),
    ta,
    h('div', { class: 'hstack' }, h('button', { class: 'btn small primary', type: 'button', onclick: save }, 'Guardar'),
      h('button', { class: 'btn small ghost', type: 'button', onclick: cancel }, 'Cancelar'), h('div', { class: 'grow' }), kbds('Ctrl Enter')));
  box._save = save;
  ta.addEventListener('keydown', (e) => {
    if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) { e.preventDefault(); save(); }
    if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); cancel(); }
  });
  if (x.id) {
    const card = [...pre.querySelectorAll('.dnote:not(.editing)')].find((c) => c.querySelector('.dn-text')?.textContent === x.text);
    if (card) card.replaceWith(box); else pre.prepend(box);
  } else at.el.after(box);
  ta.focus();
}

/** Texto para el agente con todos los comentarios. */
function notesText(list) {
  const one = (x, i) => {
    const code = (x.code || []).map((l, k) => (x.marks?.[k] || ' ') + l);
    const fence = code.some((l) => l.includes('```')) ? '~~~~' : '```';
    return `${i + 1}. \`${noteWhere(x)}\`\n${code.length ? `${fence}diff\n${code.join('\n')}\n${fence}\n` : ''}${x.text}`;
  };
  return `Comentarios sobre los cambios. Aplícalos todos; si alguno no te parece correcto, no lo apliques y dime por qué.\n\n${list.map(one).join('\n\n')}`;
}

async function sendNotes(sid) {
  for (const p of S.panes) p.view?.panel?.body?.querySelector?.('.dnote.editing')?._save(); // lo que esté a medio escribir también va
  const list = notesOf(sid);
  if (!list.length) return;
  if (await act('send', { sid, text: notesText(list) }) === undefined) return;
  const sent = new Set(list.map((x) => x.id));
  setNotes(sid, notesOf(sid).filter((x) => !sent.has(x.id)));
  forPanesShowing(sid, () => { S.chat?.toBottom(); if (P().side === 'git') renderGitPanel(); });
}

/** Barra bajo el diff: comentarios pendientes de mandar y la revisión en curso. */
function renderNoteBar(sid) {
  forPanesShowing(sid, () => {
    const bar = S.view.panel.body?._notes;
    if (!bar) return;
    const n = notesOf(sid).length, r = S.reviews[sid];
    bar.hidden = !n && !r;
    fill(bar,
      r ? h('div', { class: 'hstack nowrap' }, h('span', { class: 'eq' }, h('i'), h('i'), h('i')), h('span', { class: 'help' }, 'Revisando los cambios; puede tardar unos minutos'),
        h('div', { class: 'grow' }), h('button', { class: 'btn small ghost', type: 'button', onclick: () => r.abort() }, 'Cancelar')) : null,
      n ? h('div', { class: 'hstack nowrap' }, ic('message'), h('span', null, plural(n, 'comentario')), h('div', { class: 'grow' }),
        h('button', { class: 'btn small ghost', type: 'button', onclick: () => confirmModal('Descartar comentarios', `Se borran ${n === 1 ? 'el comentario' : `los ${n} comentarios`} sin mandarlos.`, 'Descartar', () => {
          setNotes(sid, []);
          forPanesShowing(sid, () => { if (P().side === 'git') renderGitPanel(); });
        }) }, 'Descartar'),
        h('button', { class: 'btn small primary', type: 'button', onclick: () => sendNotes(sid) }, 'Enviar al agente')) : null);
  });
}

/** Otra instancia de Claude (solo lectura) busca errores en los cambios y deja comentarios en el diff. */
async function startReview(sid, scope) {
  if (S.reviews[sid]) return;
  const ctrl = new AbortController();
  S.reviews[sid] = ctrl;
  renderNoteBar(sid);
  try {
    const r = await rpc('review', { sid, scope }, ctrl.signal);
    const found = r.comments.map((c) => ({ id: crypto.randomUUID(), by: 'rev', sev: c.severity, path: c.path.replace(/^\.\//, ''), side: 'new', from: c.line, to: c.line, text: c.text }));
    setNotes(sid, [...notesOf(sid).filter((x) => x.by !== 'rev'), ...found]);
    const s = session(sid);
    const cost = r.cost ? ` ($${r.cost.toFixed(2)})` : '';
    toast(found.length ? `Revisión lista: ${plural(found.length, 'comentario')}${cost}` : `La revisión no encontró problemas${cost}`);
    if (s) notify('Orquesta: revisión lista', `«${sessTitle(s)}»: ${found.length ? plural(found.length, 'comentario') : 'sin problemas'}`, sid);
  } catch (e) {
    if (e.name !== 'AbortError') toast('Revisión: ' + e.message, 'err');
  } finally {
    delete S.reviews[sid];
    forPanesShowing(sid, () => { if (P().side === 'git') renderGitPanel(); });
  }
}

// ---- pull request de la sesión

const PR_STATE = { open: ['Abierto', 'var(--ok)'], merged: ['Fusionado', 'var(--accent)'], closed: ['Cerrado', 'var(--bad)'] };
const CHECK = { ok: ['✓', 'var(--ok)'], fail: ['✗', 'var(--bad)'], pending: ['●', 'var(--run)'], cancel: ['–', 'var(--weak)'] };
const METHOD = { merge: 'Fusionar (merge commit)', squash: 'Fusionar en un solo commit (squash)', rebase: 'Fusionar con rebase' };

async function loadPr(sid, refresh = false) {
  const c = (S.pr[sid] ||= {});
  if (c.loading) return;
  c.loading = true;
  renderPr(sid);
  try {
    const r = await rpc('pr_status', { sid, refresh });
    c.pr = r.pr;
    c.error = null;
  } catch (e) {
    c.error = e.message;
  }
  c.at = now();
  c.loading = false;
  renderPr(sid);
}

function renderPr(sid) {
  forPanesShowing(sid, () => {
    const box = S.view.panel.body?._pr;
    if (box) { fill(box, prCard(session(sid))); box.hidden = !box.children.length; }
    const b = S.view.panel.body?._prBtn;
    if (b) b.hidden = S.pr[sid]?.pr?.state === 'open';
  });
}

function prCard(s) {
  const c = S.pr[s.id];
  const p = c?.pr, w = s.opts.pr;
  if (!p) return c?.error && w ? h('div', { class: 'help warn' }, `PR #${w.number}: ${c.error}`) : null;
  const sid = s.id;
  const open = p.state === 'open';
  const [label, color] = p.draft && open ? ['Borrador', 'var(--weak)'] : PR_STATE[p.state] || [p.state, 'var(--weak)'];
  const link = (url) => (url ? () => window.open(url, '_blank') : null);
  const count = (k) => p.checks.filter((x) => x.state === k).length;
  const [fail, pend, ok] = [count('fail'), count('pending'), count('ok')];
  const sum = !p.checks.length ? 'Sin pruebas' : fail ? `Fallan ${fail} de ${p.checks.length} pruebas${pend ? `, ${pend} en curso` : ''}` : pend ? `Pruebas en curso (${ok} de ${p.checks.length} listas)` : p.overall === 'cancel' ? 'Pruebas canceladas' : `Pasaron las ${p.checks.length} pruebas`;
  const fold = (key, text, col, kids) => {
    const on = c[key];
    return [h('button', { class: 'pr-line', type: 'button', disabled: !kids.length, onclick: () => { c[key] = !on; renderPr(sid); } },
      h('span', { class: 'dot', vars: { '--c': col } }), h('span', null, text), kids.length ? ic(on ? 'chevU' : 'chevD') : null),
    on ? h('div', { class: 'pr-list' }, kids) : null];
  };
  const checks = [...p.checks].sort((a, b) => 'fpco'.indexOf(a.state[0]) - 'fpco'.indexOf(b.state[0])).map((k) => h('div', { class: 'pr-item' + (k.url ? ' link' : ''), onclick: link(k.url) },
    h('span', { style: `color:${CHECK[k.state][1]}` }, CHECK[k.state][0]), h('span', { class: 'ellipsis' }, k.group ? `${k.group} / ${k.name}` : k.name)));
  const comments = p.comments.map((k) => h('div', { class: 'pr-comment link', onclick: link(k.url) },
    h('div', { class: 'help' }, `${k.author}${k.path ? ` · ${k.path}${k.line ? ':' + k.line : ''}` : ''}${k.kind === 'thread' ? ' · sin resolver' : ''}`),
    h('div', { class: 'dn-text' }, k.texts.map((t) => t.text).join('\n').slice(0, 600))));
  const others = p.comments.length - p.threads;
  const conflict = p.mergeable === 'CONFLICTING';
  const set = async (patch) => { if (await act('pr_set', { sid, ...patch })) renderPr(sid); };
  const doMerge = (m) => confirmModal('Fusionar el PR', [`«${p.title}» se fusiona en «${p.base}» en GitHub.`,
    fail || pend ? ` Ojo: ${sum.toLowerCase()}.` : '', p.threads ? ` Hay ${plural(p.threads, 'comentario')} sin resolver.` : ''].join(''), 'Fusionar', async () => {
    await act('pr_merge', { sid, method: m, head: p.head });
    loadPr(sid, true);
  });
  const mergeBtn = h('button', { class: 'btn small', type: 'button', disabled: conflict || p.draft || !p.canMerge, tip: conflict ? 'Tiene conflictos con la rama de destino' : !p.canMerge ? 'No tienes permiso para fusionar en este repositorio' : METHOD[p.method], onclick: () => doMerge(p.method) }, 'Fusionar');
  return h('div', { class: 'pr-card' },
    h('div', { class: 'hstack nowrap' },
      h('button', { class: 'pr-title ellipsis', type: 'button', tip: `${p.title}\nAbrir en GitHub`, onclick: link(p.url) }, `#${p.number} ${p.title}`),
      h('span', { class: 'badge', style: `color:${color}` }, label),
      ib('refresh', 'Actualizar', () => loadPr(sid, true), c.loading ? 'spin' : '')),
    c.error ? h('div', { class: 'help warn' }, c.error) : null,
    open ? [
      fold('showChecks', sum, fail ? 'var(--bad)' : pend ? 'var(--run)' : ok ? 'var(--ok)' : 'var(--weak)', checks),
      p.comments.length ? fold('showComments', p.threads ? `${plural(p.threads, 'comentario')} de revisión sin resolver${others ? ` y ${others} más` : ''}` : plural(others, 'comentario'), p.threads ? 'var(--warn)' : 'var(--weak)', comments) : null,
      conflict ? h('div', { class: 'help warn' }, `Tiene conflictos con «${p.base}».`) : null,
      h('div', { class: 'hstack' },
        fail || p.threads || others ? h('button', { class: 'btn small primary', type: 'button', tip: 'Le manda los registros de las pruebas fallidas y los comentarios', onclick: async (e) => {
          const b = e.currentTarget;
          b.disabled = true;
          if (await act('pr_fix', { sid })) S.chat?.toBottom();
          b.disabled = false;
        } }, ic('sparkle'), 'Que lo arregle el agente') : null,
        conflict ? h('button', { class: 'btn small primary', type: 'button', onclick: () => sendText(`El PR #${p.number} tiene conflictos con «${p.base}». Trae los últimos cambios (git fetch), fusiona origin/${p.base} en esta rama, resuelve los conflictos conservando la intención de ambos lados, comprueba que funcione y súbelo.`) }, ic('sparkle'), 'Resolver conflictos') : null,
        h('div', { class: 'grow' }),
        mergeBtn,
        p.methods.length > 1 ? ib('chevD', 'Otras formas de fusionar', (e) => { if (!mergeBtn.disabled) popMenu(e.currentTarget, p.methods.map((m) => ({ label: METHOD[m], check: m === p.method, run: () => doMerge(m) })), { align: 'right' }); }) : null),
      w ? fold('showAuto', w.auto_fix || w.auto_merge
        ? `Automático: ${[w.auto_fix ? 'arreglar' : null, w.auto_merge ? 'fusionar' : null].filter(Boolean).join(' y ')}${w.note ? ` · ${w.note}` : ''}`
        : w.note ? `Automático desactivado · ${w.note}` : 'Automático: desactivado', w.auto_fix || w.auto_merge ? 'var(--accent)' : w.note ? 'var(--warn)' : 'var(--weak)', [toggleRow('Arreglar solo', w.auto_fix, (v) => set({ auto_fix: v }), 'Si falla una prueba o alguien con permisos en el repositorio comenta, el agente lo corrige y sube. Gasta uso; se detiene tras 5 intentos'),
        p.canMerge ? toggleRow('Fusionar solo', w.auto_merge, (v) => set({ auto_merge: v }), 'Cuando pasen las pruebas, no queden comentarios ni trabajo sin subir') : null,
        h('div', { class: 'help' }, 'Sigue activo aunque cierres la sesión.')].filter(Boolean)) : null,
    ] : p.state === 'merged' && s.opts.worktree ? h('div', { class: 'help' }, 'Ya puedes eliminar el worktree si no lo necesitas.') : null);
}

// ---- preparación de worktrees

/** Qué copiar y qué ejecutar al crear un worktree de este repositorio. */
async function setupModal(cwd, onSaved) {
  const c = await act('setup_get', { cwd });
  if (!c) return;
  const copyInp = h('textarea', { class: 'inp mono', rows: 4, placeholder: c.include ? 'Vacío: se usa el .worktreeinclude del repositorio' : 'Vacío: no se copia nada' });
  copyInp.value = c.copy ?? (c.include ? '' : c.defaultCopy);
  const cmdInp = h('input', { class: 'inp mono', placeholder: c.suggested || 'npm ci', value: c.setup });
  const m = modal({
    title: 'Preparar los worktrees', width: 560,
    body: h('div', { class: 'vstack' },
      h('div', { class: 'help' }, `Para cada worktree nuevo de ${shortPath(c.repo)}. Se guarda solo en este equipo.`),
      h('div', { class: 'field' }, h('label', null, 'Archivos ignorados por git que se copian'), copyInp,
        h('div', { class: 'help' }, 'Un patrón por línea, como en .gitignore.')),
      h('div', { class: 'field' }, h('label', null, 'Comando al crearlo'), cmdInp,
        c.suggested && !c.setup ? h('div', { class: 'hstack' }, h('button', { class: 'chip', type: 'button', onclick: () => { cmdInp.value = c.suggested; } }, `Usar «${c.suggested}»`)) : null,
        h('div', { class: 'help' }, 'Se ejecuta en segundo plano con bash. $ORQUESTA_REPO es la carpeta original.'))),
    foot: footer('Guardar', async () => {
      const t = copyInp.value.trim();
      const copy = c.include ? t || null : t === c.defaultCopy.trim() ? null : t;
      if (await act('setup_save', { cwd, copy, setup: cmdInp.value }, 'Guardado')) { m.close(); onSaved?.(); }
    }, { onCancel: () => m.close() }),
  });
}

async function setupLog(s) {
  const t = await act('setup_log', { sid: s.id });
  if (t === undefined) return;
  const pre = h('pre', { class: 'setup-log selectable' }, typeof t === 'string' ? t : 'No hay registro.');
  modal({ title: 'Preparación del worktree', width: 760, body: pre });
  pre.scrollTop = pre.scrollHeight;
}

function setupLine(s) {
  const o = s.opts, st = s.setup;
  if (!o.worktree) return null;
  const text = { running: 'Preparando (copia y comando)…', ok: 'Preparado', error: st?.code == null ? 'La preparación se interrumpió' : `La preparación falló (código ${st.code})` }[st?.status];
  return h('div', { class: 'hstack setup-line' },
    h('span', { class: 'help' + (st?.status === 'error' ? ' warn' : '') }, `Worktree aislado de ${shortPath(o.repo)}${text ? ` · ${text}` : ''}`),
    st ? h('button', { class: 'linkbtn', type: 'button', onclick: () => setupLog(s) }, 'Registro') : null,
    st?.status === 'error' ? h('button', { class: 'linkbtn', type: 'button', onclick: () => act('setup_run', { sid: s.id }) }, 'Repetir') : null,
    h('button', { class: 'linkbtn', type: 'button', onclick: () => setupModal(o.repo, () => { if (st?.status !== 'running') confirmModal('Preparar este worktree', 'La configuración se aplica a los worktrees nuevos. ¿Ejecutarla ahora también en este?', 'Ejecutar', () => act('setup_run', { sid: s.id })); }) }, 'Configurar'));
}

async function renderGitPanel(file) {
  const s = session(S.current);
  if (!s || !S.view) return;
  const panel = S.view.panel.body;
  if (!panel) return;
  const o = s.opts;
  const g = S.git[o.cwd];
  if (!g) { fill(panel, h('div', { class: 'empty' }, 'Leyendo el repositorio…')); return; }
  if (!g.isRepo) {
    fill(panel, h('div', { class: 'gp-body' }, h('div', { class: 'help' }, 'Esta carpeta no es un repositorio git.'),
      h('button', { class: 'btn small', onclick: () => sendText('Inicializa un repositorio git en esta carpeta con un .gitignore adecuado y haz el primer commit.') }, 'Pedir al agente que lo inicialice')));
    return;
  }
  const sel = file === undefined ? panel._file ?? null : file;
  panel._file = sel;
  // sin nada pendiente de commit, se muestra lo que ya tiene la rama
  const held = notesOf(s.id).length || panel._diff?.box.querySelector('.dnote.editing') ? panel._scope : null; // no cambiar de vista a mitad de los comentarios
  const scope = panel._scope = g.base ? S.gitScope[s.id] || held || (g.files.length ? 'work' : 'branch') : 'work';
  const list = scope === 'branch' ? g.base.files : g.files;
  const pick = (k) => { S.gitScope[s.id] = k; renderGitPanel(null); };
  const info = h('div', { class: 'gp-info' },
    h('div', { class: 'hstack' }, h('span', { class: 'branch-name' }, g.branch), h('div', { class: 'grow' }), ib('refresh', 'Actualizar', () => { refreshGit(); if (S.pr[s.id]?.pr) loadPr(s.id, true); }),
      g.upstream ? h('span', { class: 'help' }, `↑${g.ahead} ↓${g.behind} · ${g.upstream}`) : h('span', { class: 'help' }, g.remote ? 'sin subir' : 'sin remoto')),
    setupLine(s),
    g.base ? h('div', { class: 'seg-mini gp-scope' },
      h('button', { class: 'seg-btn' + (scope === 'work' ? ' on' : ''), type: 'button', onclick: () => pick('work') }, `Sin commit (${g.files.length})`),
      h('button', { class: 'seg-btn' + (scope === 'branch' ? ' on' : ''), type: 'button', tip: `Todo lo que cambia respecto a ${g.base.name}, con y sin commit`, onclick: () => pick('branch') }, `Desde ${g.base.name} (${plural(g.base.commits, 'commit')})`)) : null);
  const pending = {};
  for (const x of notesOf(s.id)) pending[x.path] = (pending[x.path] || 0) + 1;
  const files = h('div', { class: 'gp-files' },
    h('div', { class: 'gp-file' + (sel == null ? ' on' : ''), onclick: () => renderGitPanel(null) }, h('span', { class: 'gs', style: 'color:var(--weak)' }, '∗'), h('span', { class: 'ellipsis' }, `Todos (${list.length})`)),
    list.map((f) => {
      const [code, color] = GIT_ST[f.status] || ['?', 'var(--weak)'];
      const name = f.path.split('/').pop();
      const dir = f.path.slice(0, f.path.length - name.length);
      return h('div', { class: 'gp-file' + (sel === f.path ? ' on' : ''), tip: f.path, onclick: () => renderGitPanel(f.path) },
        h('span', { class: 'gs', style: `color:${color}` }, code),
        h('span', { class: 'ellipsis' }, name, dir ? h('span', { class: 'gdir' }, ' ' + dir) : null),
        h('span', { class: 'gnum' }, pending[f.path] ? h('span', { class: 'gnote' }, ic('message'), pending[f.path]) : null, f.add > 0 ? h('span', { class: 'gadd' }, `+${f.add}`) : null, f.del > 0 ? h('span', { class: 'gdel' }, ` −${f.del}`) : null));
    }));
  const msg = h('textarea', { class: 'inp', rows: 2, placeholder: 'Mensaje del commit', oninput: () => { S.gitMsg[s.id] = msg.value; } });
  msg.value = S.gitMsg[s.id] || '';
  const setMsg = (v) => { msg.value = v; S.gitMsg[s.id] = v; };
  const busyBtn = (b, fn) => async () => { b.disabled = true; try { await fn(); } finally { b.disabled = false; } };
  const commitBtn = h('button', { class: 'btn small primary', type: 'button' }, 'Commit');
  commitBtn.onclick = busyBtn(commitBtn, async () => {
    const r = await act('git_commit', { cwd: o.cwd, message: msg.value });
    if (r) { toast(`Commit: ${r}`); setMsg(''); refreshGit(); }
  });
  const pushBtn = h('button', { class: 'btn small', type: 'button', disabled: !g.remote }, ic('arrowUp'), 'Push');
  pushBtn.onclick = busyBtn(pushBtn, async () => { if (await act('git_push', { cwd: o.cwd }, 'Rama subida')) { refreshGit(); if (S.pr[s.id]?.pr) loadPr(s.id, true); } });
  const prBtn = h('button', { class: 'btn small', type: 'button', disabled: !g.remote || !g.hasGh, tip: g.hasGh ? 'Sube la rama, crea un pull request con gh y lo sigue aquí' : 'Necesita el CLI gh' }, 'Crear PR');
  prBtn.onclick = busyBtn(prBtn, async () => {
    const url = await act('git_pr', { sid: s.id, cwd: o.cwd, title: msg.value.split('\n')[0] || '', body: msg.value.split('\n').slice(1).join('\n') });
    if (url) { toast('PR creado: ' + url); setMsg(''); refreshGit(); loadPr(s.id, true); }
  });
  const reviewBtn = h('button', { class: 'btn small', type: 'button', disabled: !list.length || !!S.reviews[s.id], tip: 'Otra instancia de Claude, que solo puede leer, busca errores en estos cambios y deja comentarios en el diff. Gasta uso de la cuenta', onclick: () => startReview(s.id, scope) }, ic('eye'), 'Revisar');
  const actions = h('div', { class: 'gp-actions' },
    msg,
    h('div', { class: 'hstack' }, commitBtn,
      h('button', { class: 'btn small ghost', type: 'button', tip: 'El agente revisa los cambios y hace commit con un mensaje descriptivo', onclick: () => sendText('Revisa los cambios sin commit (git status/diff) y haz un commit con un mensaje descriptivo y conciso.') }, ic('sparkle'), 'Que lo haga el agente'),
      h('div', { class: 'grow' }), reviewBtn, pushBtn, prBtn),
    o.worktree ? h('div', { class: 'hstack wt-actions' },
      h('button', { class: 'btn small', type: 'button', tip: `Fusiona «${o.branch}» en la rama actual de ${shortPath(o.repo)}`, onclick: async () => {
        const r = await act('worktree_merge', { sid: s.id });
        if (r) toast(r);
      } }, 'Fusionar en el repo original'),
      h('button', { class: 'btn small danger', type: 'button', onclick: () => confirmModal('Eliminar worktree', `Se cierra la sesión y se borra la carpeta ${o.worktree}. La rama «${o.branch}» se conserva si tiene trabajo sin fusionar.`, 'Eliminar', async () => {
        if (await act('worktree_remove', { sid: s.id }, 'Worktree eliminado')) { S.current = null; renderMain(); scheduleSide(); }
      }) }, 'Eliminar worktree')) : null);
  // el panel se repinta con cada herramienta del agente: el diff solo cambia si su texto cambió, y nunca
  // mientras se escribe un comentario
  const key = `${s.id}|${scope}|${sel ?? ''}`;
  const old = panel._diff?.key === key ? panel._diff : null;
  const focus = document.activeElement, [top, left] = [old?.box.scrollTop, old?.box.scrollLeft];
  const inMsg = panel._msg === focus ? [focus.selectionStart, focus.selectionEnd] : null;
  const cur = panel._diff = old || { key, box: h('div', { class: 'gp-diff' }, h('div', { class: 'empty' }, 'Cargando diff…')) };
  const prBox = h('div', { class: 'gp-pr', hidden: true });
  const notes = h('div', { class: 'gp-notes', hidden: true });
  Object.assign(panel, { _pr: prBox, _notes: notes, _prBtn: prBtn, _msg: msg });
  fill(panel, info, prBox, files, cur.box, notes, actions);
  if (old) { cur.box.scrollTop = top; cur.box.scrollLeft = left; if (cur.box.contains(focus)) focus.focus({ preventScroll: true }); }
  if (inMsg) { msg.focus({ preventScroll: true }); msg.setSelectionRange(...inMsg); }
  renderPr(s.id);
  renderNoteBar(s.id);
  if (g.remote && g.hasGh && now() - (S.pr[s.id]?.at || 0) > 60) loadPr(s.id);
  try {
    const d = await rpc('git_diff', { cwd: o.cwd, path: sel, scope });
    if (panel._diff !== cur || cur.box.querySelector('.dnote.editing')) return;
    if (cur.text === d) { const v = cur.box.querySelector('.diff'); if (v) paintNotes(v, s.id, sel); return; }
    cur.text = d;
    const [y, x] = [cur.box.scrollTop, cur.box.scrollLeft];
    const v = diffView(d, s.id, sel);
    v._sel = sel;
    fill(cur.box, v);
    cur.box.scrollTop = y;
    cur.box.scrollLeft = x;
  } catch (e) {
    cur.text = null;
    fill(cur.box, h('div', { class: 'empty' }, e.message));
  }
}

/** Envía un mensaje a la sesión actual (desde botones). */
async function sendText(text) {
  const sid = S.current;
  if (!sid) return;
  await act('send', { sid, text });
  S.chat?.toBottom();
}

function startRename(el, s) {
  const inp = h('input', { class: 'title-edit', value: s.opts.name || sessTitle(s) });
  el.replaceWith(inp);
  inp.focus();
  inp.select();
  let done = false;
  const finish = async (save) => {
    if (done) return;
    done = true;
    if (save && inp.value.trim() !== (s.opts.name || '')) await setting({ name: inp.value.trim() });
    renderHeader();
    scheduleSide();
  };
  inp.onkeydown = (e) => { if (e.key === 'Enter') finish(true); else if (e.key === 'Escape') { e.stopPropagation(); finish(false); } };
  inp.onblur = () => finish(true);
}

async function setting(patch) {
  const sid = S.current;
  if (!sid) return;
  try {
    const r = await rpc('settings', { sid, patch });
    if (r?.restarted) toast('Ajuste aplicado: la sesión se reanuda con el próximo mensaje');
  } catch (e) {
    toast(e.message, 'err');
  }
}

function tchip({ icon, label, on, color, tip, onClick, dot }) {
  const b = h('button', { class: 'tchip opt-l' + (on ? ' on' : ''), 'aria-label': label, 'aria-pressed': String(!!on), type: 'button', tip, vars: color ? { '--c': color } : null },
    dot ? h('span', { class: 'dot', vars: { '--c': dot } }) : null, icon ? ic(icon) : null, h('span', null, label));
  b.onclick = (e) => onClick(b, e);
  return b;
}
function menuChip(icon, list, value, onPick, tip, opts = {}) {
  const b = h('button', { class: 'tchip', type: 'button', tip, vars: opts.color ? { '--c': opts.color } : null },
    opts.dot ? h('span', { class: 'dot', vars: { '--c': opts.dot } }) : null, icon ? ic(icon) : null,
    h('span', null, opts.label || labelOf(list, value) || '—'), ic('chevD', 'chev'));
  if (opts.danger) b.classList.add('on');
  b.onclick = () => popMenu(b, list.map(([k, l, d]) => ({ label: l, desc: d, check: k === value, run: () => k !== value && onPick(k) })));
  return b;
}

function renderToolbar() {
  const s = session(S.current);
  if (!s || !S.view) return;
  const tb = S.view.toolbar;
  const o = s.opts;
  const a = acc(o.account);
  const acp = isAcpAcc(a);
  const items = [];
  // cuenta: solo las del mismo motor (una conversación no puede pasar de Claude a OpenCode/Codex)
  const same = S.accounts.filter((x) => (acp ? x.id === o.account : !isAcpAcc(x)));
  const accBtn = h('button', { class: 'tchip', type: 'button', tip: acp ? 'Cuenta de esta sesión' : 'Cuenta. Cambiarla reanuda esta misma conversación con la otra cuenta.' },
    h('span', { class: 'dot', vars: { '--c': accColor(o.account) } }), h('span', null, accLabel(o.account)), acp ? null : ic('chevD', 'chev'));
  if (!acp) {
    accBtn.onclick = () => popMenu(accBtn, [{ head: 'Seguir con la cuenta…' }, ...same.map((x) => ({
      label: x.label, dot: x.color, check: x.id === o.account,
      desc: x.usage?.fiveHour?.utilization != null ? `5h ${Math.round(x.usage.fiveHour.utilization * 100)}%` : x.email || '',
      run: () => x.id !== o.account && setting({ account: x.id }),
    }))]);
  }
  items.push(accBtn);
  if (acp) {
    const list = s.configOptions || [];
    if (!list.length) items.push(h('span', { class: 'wait' }, 'Conectando con el agente…'));
    for (const c of list) {
      const opts = (c.options || []).map((x) => [x.value, x.name || x.value, x.description ? '' : '']);
      const icon = c.id === 'model' ? 'sparkle' : c.id === 'mode' ? 'shield' : 'sliders';
      items.push(menuChip(icon, opts, c.currentValue, (v) => setting({ config: { id: c.id, value: v } }), c.name || c.id));
    }
  } else {
    items.push(menuChip('sparkle', MODELS, o.model, (v) => setting({ model: v }), 'Modelo (se cambia en vivo)'));
    items.push(menuChip('zap', EFFORTS, o.effort, (v) => setting({ effort: v }), 'Esfuerzo de razonamiento'));
    if (!o.inbox) items.push(menuChip('shield', MODES, o.permission_mode || 'manual', (v) => setting({ permission_mode: v }), 'Modo de permisos (se cambia en vivo)',
      { danger: o.permission_mode === 'bypassPermissions', color: 'var(--bad)' }));
  }
  const mc = o.inbox ? null : mcpChip(s);
  if (mc) items.push(mc);
  if (o.inbox) items.push(tchip({ icon: 'mail', label: S.outbox ? `Por aprobar (${S.outbox})` : 'Mensajes', on: !!S.outbox, tip: 'Solo tiene acceso al correo y a WhatsApp. Clic: ver lo que está por aprobar', onClick: inboxModal }));
  if (!o.inbox) items.push(tchip({
    icon: 'key', label: 'sudo', on: o.sudo, color: 'var(--bad)', tip: o.sudo ? 'sudo permitido en esta sesión (clic para quitar)' : 'Permitir sudo en esta sesión',
    onClick: () => { if (!o.sudo && !S.sudo) sudoModal(); setting({ sudo: !o.sudo }); },
  }));
  if (!o.inbox) items.push(tchip({
    icon: 'crown', label: 'Jefe', on: o.boss, tip: 'Jefe: crea y dirige sesiones en tus otras cuentas y modelos sin preguntarte. Sin esto, te pide permiso para cada una',
    onClick: () => setting({ boss: !o.boss }),
  }));
  const used = s.ctxTokens || 0, win = Math.max(1, s.ctxWindow || 1000000);
  const frac = used / win;
  // medidor de contexto; en Claude también abre la ventana de contexto y el auto-compactado
  const ctxIn = [acp ? null : ic('layers'), h('span', null, `${fmtTok(used)} / ${fmtTok(win).replace('.0M', 'M')}`),
    h('div', { class: 'bar' + (frac > 0.9 ? ' bad' : frac > 0.75 ? ' warn' : '') }, h('i', { style: `width:${Math.min(100, frac * 100)}%` }))];
  if (acp) items.push(h('span', { class: 'tchip ctx', tip: 'Contexto usado' }, ctxIn));
  else {
    const cur = o.autocompact || 'default';
    const b = h('button', { class: 'tchip ctx', type: 'button', tip: `Contexto usado: ${Math.round(frac * 100)} % · ${labelOf(COMPACT, cur)}. Clic: ventana de contexto y auto-compactado (/compact lo compacta ahora)` },
      ctxIn, cur !== 'default' ? h('span', null, cur === 'auto' ? 'auto' : `≤ ${cur}`) : null, ic('chevD', 'chev'));
    b.onclick = () => popMenu(b, [{ head: 'Ventana de contexto y auto-compactado' },
      ...COMPACT.map(([k, l]) => ({ label: l, check: k === cur, run: () => k !== cur && setting({ autocompact: k }) }))], { align: 'right' });
    items.push(b);
  }
  fill(tb, ...items);
}

async function renderTasks() {
  if (!S.view) return;
  const id = S.current;
  const pane = P();
  let entry = S.kids[id];
  if (!entry || now() - entry.t > 3) {
    try {
      const list = await rpc('children', { id });
      entry = S.kids[id] = { t: now(), list };
    } catch {
      return;
    }
  }
  const i = S.panes.indexOf(pane);
  if (i < 0 || pane.sid !== id || !pane.view) return;
  withPane(i, () => paintTasks(id, entry));
}

const kidItem = (k) => ({ id: k.id, title: k.title, name: k.opts.name, account: k.opts.account, children: k.children, parent: k.opts.parent });

/** Vuelve a leer las tareas de las sesiones a la vista (p. ej. tras borrar alguna). */
function refreshKids() {
  S.kids = {};
  S.panes.forEach((p, i) => { if (p.sid && p.view) withPane(i, renderTasks); });
}

function deleteKidsModal(parent, kids) {
  const busy = (k) => busyStatus(session(k.id)?.status || k.status);
  const sel = new Set(kids.filter((k) => !busy(k)).map((k) => k.id));
  const acp = kids.some((k) => isAcpAcc(acc(k.opts.account)));
  const body = h('div', { class: 'vstack' });
  const render = () => {
    fill(body,
      h('div', { class: 'help' }, 'Las de Claude van a la papelera del sistema.' + (acp ? ' Las de OpenCode/Codex se borran de forma definitiva.' : '')),
      toggleRow('Todas', sel.size === kids.length, (v) => { sel.clear(); if (v) kids.forEach((k) => sel.add(k.id)); render(); }),
      h('div', { class: 'kids-pick' }, kids.map((k) => toggleRow(k.title, sel.has(k.id), (v) => { if (v) sel.add(k.id); else sel.delete(k.id); render(); },
        `${accLabel(k.opts.account)} · ${ago(k.opts.created)}${busy(k) ? ' · está trabajando, se detendrá' : ''}`))));
    if (m) m.el.querySelector('.modal-foot .btn.danger').textContent = sel.size ? `Eliminar ${sel.size}` : 'Eliminar';
  };
  let m = null;
  render();
  m = modal({
    title: 'Eliminar tareas', body, width: 500,
    foot: footer('Eliminar', async () => {
      if (!sel.size) return;
      m.close();
      let n = 0;
      for (const id of sel) if (await act('delete_conv', { id, withChildren: true })) n++;
      if (n) toast(`${plural(n, 'tarea eliminada', 'tareas eliminadas')}`);
      refreshKids();
      loadHistory();
    }, { danger: true, onCancel: () => m.close() }),
  });
  render();
}

function paintTasks(id, entry) {
  const slot = $('.tasks-slot', S.view.top);
  const kids = entry.list;
  if (!kids.length) { fill(slot); return; }
  const live = (k) => session(k.id)?.status || k.status;
  const working = kids.filter((k) => busyStatus(live(k))).length;
  const asking = kids.filter((k) => live(k) === 'permission').length;
  let summary = `${plural(kids.length, 'tarea creada', 'tareas creadas')} por esta sesión`;
  if (working) summary += ` · ${working} trabajando`;
  if (asking) summary += ` · ${asking} piden permiso`;
  const open = S.kidsOpen.has(id);
  const box = h('div', { class: 'tasks' + (open ? '' : ' closed') },
    h('div', { class: 'tasks-head', onclick: () => {
      if (S.kidsOpen.has(id)) S.kidsOpen.delete(id); else S.kidsOpen.add(id);
      store.set('kidsOpen', [...S.kidsOpen]);
      renderTasks();
    } }, ic('chevD', 'chev'), ic('users'), h('span', null, summary), asking ? h('span', { class: 'dot', vars: { '--c': 'var(--warn)' } }) : null,
      h('div', { class: 'grow' }), ib('trash', 'Eliminar varias…', () => deleteKidsModal(id, kids), 'sm')),
    h('div', { class: 'tasks-list' }, kids.map((k) => {
      const it = kidItem(k);
      const model = k.opts.model ? ` · ${k.opts.model.split('/').pop()}` : '';
      return row({
        color: accColor(k.opts.account), title: k.title, status: live(k),
        sub: `${accLabel(k.opts.account)}${model} · ${ago(k.opts.created)}`,
        badge: k.opts.branch ? k.opts.branch.replace(/^orquesta\//, '') : null,
        unread: S.unread.has(k.id),
        onClick: (e) => (e?.ctrlKey ? openInOtherPane(k.id) : select(k.id)),
        onDelete: () => deleteConvModal(it),
        onMenu: (at) => popMenu(at, [
          { label: 'Abrir', icon: 'message', run: () => select(k.id) },
          { label: 'Abrir en el otro panel', icon: 'columns', desc: 'Ctrl+clic', run: () => openInOtherPane(k.id) },
          { label: 'Renombrar…', icon: 'pencil', run: () => renameConvModal(it) },
          '-',
          { label: 'Eliminar…', icon: 'trash', danger: true, run: () => deleteConvModal(it) },
        ], { align: at instanceof Element ? 'right' : 'left' }),
      });
    })));
  fill(slot, box);
}

/** Encargo que una conversación quiere dar a un subagente (ver approve_task en web.rs). */
function taskDetail(i) {
  return h('div', { class: 'vstack tight' },
    h('div', { class: 'help' }, `Carpeta: ${i.cwd}${i.worktree ? ', en un worktree aparte' : ''}. ${i.local ? 'No gasta uso de ninguna cuenta.' : `Usa la cuenta «${i.account}».`}`),
    h('pre', { class: 'block' }, i.prompt));
}

function renderPerms() {
  const s = session(S.current);
  if (!s || !S.view) return;
  const { perms, errLine } = S.view;
  const who = isAcpAcc(acc(s.opts.account)) ? agentName(s) : 'Claude';
  const cards = (s.pending || []).map((p) => {
    const answer = (allow, always) => act('permission', { sid: s.id, req: p.requestId, allow, always });
    const reason = typeof p.reason === 'string' ? p.reason : p.reason?.reason || p.reason?.type || '';
    return h('div', { class: 'perm' },
      h('div', { class: 'perm-title' }, ic(p.own ? 'users' : 'shield'), `${who} quiere ${p.title || `usar ${p.tool}`}`, reason ? h('span', { class: 'reason' }, '· ' + reason) : null),
      p.own ? taskDetail(p.input) : toolDetail(p.tool, p.input),
      h('div', { class: 'perm-actions' },
        h('button', { class: 'btn primary', type: 'button', onclick: () => answer(true, false) }, ic('check'), 'Permitir'),
        (p.suggestions || []).length ? h('button', { class: 'btn', type: 'button', tip: p.own ? 'Convierte esta conversación en Jefe: podrá crear más subagentes, en cualquier cuenta, sin preguntarte' : 'No volver a preguntar por esto', onclick: () => answer(true, true) }, 'Permitir siempre') : null,
        h('button', { class: 'btn danger', type: 'button', onclick: () => denyModal(s.id, p.requestId) }, 'Rechazar'),
        (s.pending || []).length > 1 ? h('span', { class: 'hint' }, `${s.pending.length} pendientes`) : null));
  });
  if (s.sudoWaiting) {
    cards.push(h('div', { class: 'perm' },
      h('div', { class: 'perm-title' }, ic('key'), 'Esta sesión espera la contraseña de sudo'),
      h('div', { class: 'perm-actions' }, h('button', { class: 'btn primary', type: 'button', onclick: () => sudoModal(sessTitle(s)) }, 'Desbloquear sudo'))));
  }
  fill(perms, ...cards);
  const err = s.status === 'error' && s.lastError;
  errLine.hidden = !err;
  errLine.textContent = err || '';
}

// ---------------------------------------------------------------- compositor

function slashItems(q) {
  if (!q.startsWith('/') || /\s/.test(q)) return [];
  const seen = new Set();
  const saved = (S.prompts || []).filter((p) => ('/' + p.name.toLowerCase()).startsWith(q.toLowerCase()))
    .map((p) => ({ label: '/' + p.name, desc: '★ ' + p.text.replace(/\s+/g, ' ').slice(0, 70), insert: p.text, whole: true }));
  return [...saved, ...[...LOCAL_CMDS, ...S.commands].filter(([n]) => n.startsWith(q) && !seen.has(n) && seen.add(n)).slice(0, 50)
    .map(([n, d]) => ({ label: n, desc: d, insert: n + ' ', whole: true }))];
}

/** Archivos de la carpeta de la sesión (para @), con caché de 30 s. */
async function sessionFiles(cwd) {
  const c = S.files[cwd];
  if (c && now() - c.t < 30) return c.list;
  try {
    const list = await rpc('files', { cwd });
    S.files[cwd] = { t: now(), list };
    return list;
  } catch {
    return [];
  }
}
/** Puntaje difuso: letras en orden; mejor si coinciden en el nombre del archivo y seguidas. */
function fuzzy(path, q) {
  if (!q) return 1;
  const p = path.toLowerCase(), name = p.split('/').pop();
  q = q.toLowerCase();
  if (name.startsWith(q)) return 1000 - name.length;
  if (name.includes(q)) return 800 - name.length;
  if (p.includes(q)) return 600 - p.length;
  let i = 0, score = 0, run = 0;
  for (const ch of p) {
    if (ch === q[i]) { i++; run++; score += run; if (i === q.length) return 100 + score - p.length / 10; } else run = 0;
  }
  return -1;
}

function setupComposer(sid) {
  const { ta, slash } = S.view;
  ta.value = S.drafts[sid] || '';
  let sel = 0, items = [], mention = null, seq = 0;
  const autosize = () => { ta.style.height = 'auto'; ta.style.height = Math.min(ta.scrollHeight, innerHeight * 0.4) + 'px'; };
  const paint = () => {
    slash.hidden = !items.length;
    if (!items.length) return;
    sel = Math.min(sel, items.length - 1);
    fill(slash, mention ? h('div', { class: 'slash-head' }, ic('folder'), 'Archivos · Tab o Enter inserta') : null,
      ...items.map((it, i) => h('div', {
        class: 'mi' + (i === sel ? ' active' : ''),
        onmousedown: (e) => { e.preventDefault(); pick(it); },
      }, h('b', null, it.label), h('span', null, it.desc))));
    slash.querySelectorAll('.mi')[sel]?.scrollIntoView({ block: 'nearest' });
  };
  const refresh = async () => {
    const upto = ta.value.slice(0, ta.selectionStart);
    const m = /(^|\s)@([^\s@]*)$/.exec(upto);
    if (m) {
      mention = { start: upto.length - m[2].length - 1, q: m[2] };
      const my = ++seq;
      const cwd = session(sid)?.opts.cwd;
      const list = cwd ? await sessionFiles(cwd) : [];
      if (my !== seq) return;
      items = list.map((p) => [p, fuzzy(p, mention.q)]).filter(([, s]) => s >= 0).sort((a, b) => b[1] - a[1]).slice(0, 40)
        .map(([p]) => { const name = p.split('/').pop(); return { label: name, desc: p.slice(0, p.length - name.length) || './', path: p }; });
    } else {
      mention = null;
      items = slashItems(ta.value);
    }
    paint();
  };
  const pick = (it) => {
    if (it.path != null && mention) {
      const before = ta.value.slice(0, mention.start), after = ta.value.slice(ta.selectionStart);
      ta.value = `${before}@${it.path} ${after.replace(/^\S*/, '')}`;
      const pos = before.length + it.path.length + 2;
      ta.setSelectionRange(pos, pos);
    } else {
      ta.value = it.insert;
    }
    S.drafts[sid] = ta.value;
    sel = 0;
    items = [];
    paint();
    autosize();
    renderComposerState();
    ta.focus();
  };
  S.view.autosize = autosize;
  ta.addEventListener('input', () => { sel = 0; S.drafts[sid] = ta.value; autosize(); refresh(); renderComposerState(); });
  ta.addEventListener('click', refresh);
  ta.addEventListener('blur', () => setTimeout(() => { slash.hidden = true; }, 120));
  ta.addEventListener('focus', refresh);
  ta.addEventListener('paste', (e) => { if (pasteImages(e)) e.preventDefault(); });
  ta.addEventListener('keydown', (e) => {
    if (!slash.hidden && items.length) {
      if (e.key === 'ArrowDown') { e.preventDefault(); sel = (sel + 1) % items.length; paint(); return; }
      if (e.key === 'ArrowUp') { e.preventDefault(); sel = (sel + items.length - 1) % items.length; paint(); return; }
      if ((e.key === 'Tab' || e.key === 'Enter') && !e.shiftKey) { e.preventDefault(); pick(items[sel]); return; }
      if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); slash.hidden = true; items = []; return; }
    }
    if (e.key === 'Enter' && !e.shiftKey && !e.altKey && !e.isComposing) {
      e.preventDefault();
      sendCurrent();
    } else if (e.key === 'Escape' && busyStatus(session(S.current)?.status)) {
      e.preventDefault();
      e.stopPropagation();
      act('interrupt', { sid: S.current });
    } else if (e.key === 'ArrowUp' && !ta.value && S.lastSent?.[sid]) {
      // flecha arriba con el compositor vacío: recuperar el último mensaje enviado
      e.preventDefault();
      ta.value = S.lastSent[sid];
      autosize();
      renderComposerState();
    }
  });
  renderThumbs();
  requestAnimationFrame(autosize);
}

// ---------------------------------------------------------------- dictado por voz
// El micrófono se transcribe en este equipo (whisper.cpp, en el núcleo). El texto aparece mientras hablas: se vuelve a
// transcribir el tramo en curso cada segundo y, en una pausa, el tramo se da por definitivo y empieza otro.

const VOICE_LANGS = [['auto', 'Detectar el idioma'], ['es', 'Español'], ['en', 'Inglés'], ['pt', 'Portugués'], ['fr', 'Francés'], ['de', 'Alemán'], ['it', 'Italiano']];

function micButton(ta, { sid = null, send = null } = {}) {
  ta._dictate = () => (S.dict ? S.dict.finish() : dictate(ta, { sid, send }));
  const b = ib('mic', 'Dictar (Ctrl+M; mantenlo pulsado para hablar y soltar). Clic derecho: micrófono e idioma', () => ta._dictate(), 'sm mic');
  b.addEventListener('contextmenu', async (e) => {
    e.preventDefault();
    const devs = (await navigator.mediaDevices.enumerateDevices()).filter((d) => d.kind === 'audioinput' && d.deviceId !== 'default' && d.deviceId !== 'communications' && d.label);
    const mic = store.get('mic', null), lang = store.get('voiceLang', 'auto');
    popMenu(b, [
      { head: 'Micrófono' },
      { label: 'El del sistema', check: !mic, run: () => store.set('mic', null) },
      ...devs.map((d) => ({ label: d.label, check: mic === d.deviceId, run: () => store.set('mic', d.deviceId) })),
      { head: 'Idioma' },
      ...VOICE_LANGS.map(([k, l]) => ({ label: l, check: lang === k, run: () => store.set('voiceLang', k) })),
    ], { align: 'right' });
  });
  return b;
}

/** Bloques de audio (16 kHz, mono) → WAV en base64. */
function wavBase64(chunks) {
  const n = chunks.reduce((a, c) => a + c.length, 0);
  const v = new DataView(new ArrayBuffer(44 + n * 2));
  const str = (o, s) => { for (let i = 0; i < s.length; i++) v.setUint8(o + i, s.charCodeAt(i)); };
  str(0, 'RIFF'); v.setUint32(4, 36 + n * 2, true); str(8, 'WAVEfmt '); v.setUint32(16, 16, true);
  v.setUint16(20, 1, true); v.setUint16(22, 1, true); v.setUint32(24, 16000, true); v.setUint32(28, 32000, true);
  v.setUint16(32, 2, true); v.setUint16(34, 16, true); str(36, 'data'); v.setUint32(40, n * 2, true);
  let o = 44;
  for (const c of chunks) for (const x of c) { v.setInt16(o, Math.max(-1, Math.min(1, x)) * 32767, true); o += 2; }
  const b = new Uint8Array(v.buffer);
  let s = '';
  for (let i = 0; i < b.length; i += 32768) s += String.fromCharCode(...b.subarray(i, i + 32768));
  return btoa(s);
}

async function dictate(ta, { sid, send }) {
  if (S.dict || S.dictStarting) return;
  S.dictStarting = true;
  let stream, ctx;
  try {
    const st = await rpc('voice_status');
    if (!st.program || !st.model) { voiceModal(st); return; }
    const mic = store.get('mic', null);
    const audio = { channelCount: 1, noiseSuppression: true, autoGainControl: true, echoCancellation: false };
    try {
      stream = await navigator.mediaDevices.getUserMedia({ audio: mic ? { ...audio, deviceId: { exact: mic } } : audio });
    } catch (e) {
      if (!mic) throw e;
      stream = await navigator.mediaDevices.getUserMedia({ audio }); // el elegido está desconectado
      toast('El micrófono elegido no está; uso el del sistema', 'warn');
    }
    ctx = new AudioContext({ sampleRate: 16000 });
    await ctx.audioWorklet.addModule('/rec.js');
  } catch (e) {
    stream?.getTracks().forEach((t) => t.stop());
    ctx?.close();
    toast(e.name === 'NotFoundError' ? 'No encuentro ningún micrófono' : e.name === 'NotAllowedError' ? 'No hay permiso para usar el micrófono' : `Dictado: ${e.message}`, 'err');
    return;
  } finally {
    S.dictStarting = false;
  }
  if (!ta.isConnected) { stream.getTracks().forEach((t) => t.stop()); ctx.close(); return; }

  const orig = ta.value, [a, b] = [ta.selectionStart, ta.selectionEnd];
  const before = orig.slice(0, a), after = orig.slice(b);
  const lang = store.get('voiceLang', 'auto');
  let done = '', seg = [], spoke = false, quiet = 0, fresh = 0, floor = 0.003, peak = 0, total = 0;
  let busy = null, ending = false, over = false, failed = null;
  const levels = [];
  const put = (text) => {
    const l = text && before && !/\s$/.test(before) ? ' ' : '', r = text && after && !/^\s/.test(after) ? ' ' : '';
    const v = text ? before + l + text + r + after : orig;
    if (ta.isConnected) {
      ta.value = v;
      const at = text ? before.length + l.length + text.length : a;
      ta.setSelectionRange(at, text ? at : b);
      ta.dispatchEvent(new Event('input'));
      if (!after) ta.scrollTop = ta.scrollHeight;
    } else if (sid) { // cambió de sesión a medio dictado: queda en su borrador
      S.drafts[sid] = v;
      S.panes.forEach((p, i) => { if (p.sid === sid && p.view) withPane(i, () => { p.view.ta.value = v; p.view.autosize?.(); renderComposerState(); }); });
    }
  };
  const join = (x, y) => (x && y ? `${x} ${y}` : x || y);
  const hear = async (chunks) => {
    const wav = wavBase64(chunks);
    try { return await rpc('voice', { wav, lang }); } catch { return rpc('voice', { wav, lang }); } // un segundo intento: no perder lo dicho
  };
  /** Transcribe el tramo; `last` lo da por definitivo. Siempre de uno en uno. */
  const run = (last) => {
    const chunks = seg;
    if (last) { seg = []; spoke = false; quiet = 0; } else seg = seg.slice();
    fresh = 0;
    const p = (busy || Promise.resolve()).then(() => hear(chunks)).then((t) => {
      if (over === 'cancel') return;
      if (last) done = join(done, t);
      put(last ? done : join(done, t));
    }).catch((e) => { failed = e; }).finally(() => { if (busy === p) busy = null; });
    busy = p;
    return p;
  };

  const cv = h('canvas', { class: 'dict-wave' }), time = h('span', { class: 'dict-time' }, '0:00');
  const note = h('span', { class: 'help ellipsis' }, 'Habla: se está preparando, no se pierde nada');
  const bar = h('div', { class: 'dict-bar' },
    ib('x', 'Cancelar (Esc)', () => d.cancel(), 'sm'), cv, note, time,
    h('button', { class: 'send', type: 'button', tip: send ? 'Terminar (Enter: terminar y enviar)' : 'Terminar (Enter)', onclick: () => d.finish() }, ic('check')));
  const draw = () => {
    const [w, hh] = [cv.clientWidth, cv.clientHeight], k = devicePixelRatio;
    if (cv.width !== w * k) { cv.width = w * k; cv.height = hh * k; }
    const g = cv.getContext('2d');
    g.clearRect(0, 0, cv.width, cv.height);
    g.fillStyle = getComputedStyle(cv).color;
    const n = Math.floor(w / 4), last = levels.slice(-n);
    last.forEach((x, i) => {
      const y = Math.max(2, Math.min(1, x * 7) * hh);
      g.fillRect((n - last.length + i) * 4 * k, ((hh - y) / 2) * k, 2 * k, y * k);
    });
  };

  const src = ctx.createMediaStreamSource(stream), node = new AudioWorkletNode(ctx, 'rec');
  src.connect(node);
  node.port.onmessage = ({ data }) => {
    if (over) return;
    if (!ta.isConnected) { d.finish(); return; }
    let sum = 0;
    for (const x of data) sum += x * x;
    const rms = Math.sqrt(sum / data.length);
    floor = rms < floor ? rms * 0.3 + floor * 0.7 : floor * 0.995 + rms * 0.005; // ruido de fondo
    const voice = rms > Math.max(0.004, floor * 2);
    peak = Math.max(peak, rms);
    total++;
    levels.push(rms);
    if (levels.length > 600) levels.splice(0, 300);
    if (voice) { spoke = true; quiet = 0; } else quiet++;
    seg.push(data);
    if (!spoke && seg.length > 5) seg.shift(); // antes de hablar solo se guarda medio segundo
    if (spoke) fresh++;
    draw();
    time.textContent = `${Math.floor(total / 600)}:${String(Math.floor(total / 10) % 60).padStart(2, '0')}`;
    if (total === 40 && peak < 0.002) { note.textContent = 'No llega sonido: elige otro micrófono con clic derecho en el botón'; note.classList.add('warn'); }
    if (failed && !busy) { d.finish(); return; }
    if (spoke && ((quiet >= 7 && seg.length >= 100) || seg.length >= 600)) run(true);
    else if (spoke && fresh >= 10 && !busy) run(false);
    if (total >= 6000) { toast('El dictado se detuvo a los 10 minutos', 'warn'); d.finish(); }
  };
  stream.getAudioTracks()[0].onended = () => d.finish(); // se desconectó el micrófono

  const box = ta.parentElement;
  const close = () => {
    stream.getTracks().forEach((t) => { t.onended = null; t.stop(); });
    ctx.close();
  };
  const end = () => {
    bar.remove();
    box.classList.remove('dictating');
    ta.readOnly = false;
    if (S.dict === d) S.dict = null;
    if (ta.isConnected) ta.focus();
  };
  const d = S.dict = {
    ta, bar,
    cancel: () => {
      if (over === 'cancel') return;
      over = 'cancel';
      close();
      put('');
      end();
    },
    finish: async (andSend = false) => {
      if (over || ending) return;
      ending = true;
      await new Promise((r) => setTimeout(r, 300)); // que no se corte la última palabra
      if (over) return;
      over = 'finish';
      close();
      bar.classList.add('wait');
      note.classList.remove('warn');
      note.textContent = 'Terminando…';
      if (spoke || peak > 0.002) run(true);
      while (busy) await busy;
      if (over === 'cancel') return;
      end();
      if (failed) toast(`Dictado: ${failed.message}`, 'err');
      else if (!done) toast('No se oyó nada', 'warn');
      else if (andSend && send && ta.isConnected) send();
    },
  };
  ta.readOnly = true;
  box.classList.add('dictating');
  ta.after(bar);
  ta.focus();
  rpc('voice_start').then(() => { if (!over && !note.classList.contains('warn')) note.textContent = send ? 'Enter envía · Esc cancela' : 'Esc cancela'; }).catch((e) => { failed = e; });
}

/** Primer uso: qué falta y botón para descargarlo. */
function voiceModal(st) {
  const body = h('div', { class: 'vstack' });
  let frac = st.downloading ? 0 : null, err = null;
  const mb = Math.round(st.size / 1e6);
  const render = () => fill(body,
    h('div', null, 'El dictado se transcribe en este computador: tu voz no sale de aquí y no gasta uso de ninguna cuenta.'),
    st.program ? null : h('div', { class: 'field' }, h('label', null, '1. Instala whisper.cpp'),
      st.install ? h('div', { class: 'hstack' }, h('code', { class: 'selectable' }, st.install), h('button', { class: 'btn small', type: 'button', onclick: () => copy(st.install) }, ic('copy'), 'Copiar'))
        : h('div', { class: 'help' }, 'Necesitas el comando whisper-server (proyecto whisper.cpp) en el PATH.')),
    st.model ? null : h('div', { class: 'field' }, h('label', null, `${st.program ? '' : '2. '}Descarga el modelo (${mb} MB)`),
      frac == null ? h('div', { class: 'hstack' }, h('button', { class: 'btn small primary', type: 'button', onclick: async () => { err = null; frac = 0; render(); await act('voice_download'); } }, ic('download'), 'Descargar'))
        : h('div', { class: 'help' }, `Descargando… ${Math.round(frac * 100)} %`),
      err ? h('div', { class: 'help warn' }, err) : null),
    st.program && st.model ? h('div', null, 'Todo listo. Pulsa el micrófono o Ctrl+M y habla.') : null);
  S.voiceEvent = async (m) => {
    if (m.progress != null) frac = m.progress;
    else { frac = null; err = m.error; st = { ...st, ...(await rpc('voice_status')) }; }
    render();
  };
  render();
  modal({ title: 'Dictado por voz', body, onClose: () => { S.voiceEvent = null; } });
}

// ---------------------------------------------------------------- imágenes adjuntas

const MAX_SIDE = 1568; // recomendado por la API: más grande no mejora y gasta contexto

function readImage(file) {
  return new Promise((resolve, reject) => {
    const url = URL.createObjectURL(file);
    const img = new Image();
    img.onload = () => {
      const scale = Math.min(1, MAX_SIDE / Math.max(img.width, img.height));
      const keep = scale === 1 && file.size < 3.5e6 && ['image/png', 'image/jpeg', 'image/gif', 'image/webp'].includes(file.type);
      if (keep) {
        const fr = new FileReader();
        fr.onload = () => { URL.revokeObjectURL(url); resolve({ media_type: file.type, data: String(fr.result).split(',')[1], name: file.name || 'imagen' }); };
        fr.onerror = reject;
        fr.readAsDataURL(file);
        return;
      }
      const c = document.createElement('canvas');
      c.width = Math.round(img.width * scale);
      c.height = Math.round(img.height * scale);
      c.getContext('2d').drawImage(img, 0, 0, c.width, c.height);
      const type = file.type === 'image/png' ? 'image/png' : 'image/jpeg';
      const data = c.toDataURL(type, 0.9).split(',')[1];
      URL.revokeObjectURL(url);
      resolve({ media_type: type, data, name: file.name || 'imagen' });
    };
    img.onerror = () => { URL.revokeObjectURL(url); reject(new Error('no se pudo leer la imagen')); };
    img.src = url;
  });
}

const IMG_EXT = /\.(png|jpe?g|gif|webp|bmp)$/i;

/** Rutas de imágenes (p. ej. archivos copiados en Dolphin): las lee el núcleo. */
async function addImagePaths(paths) {
  const cwd = session(S.current)?.opts.cwd || '~';
  const out = [];
  for (const p of paths.filter((x) => IMG_EXT.test(x)).slice(0, 10)) {
    try {
      const f = await rpc('read_file', { cwd, path: p });
      if (f.kind === 'image') out.push(new File([Uint8Array.from(atob(f.data), (c) => c.charCodeAt(0))], p.split('/').pop(), { type: f.mime }));
    } catch (e) { toast(e.message, 'err'); }
  }
  if (out.length) addImages(out);
  return out.length;
}

/** Imagen del portapapeles leída por Electron (respaldo cuando el evento no trae la imagen). */
async function pasteNative(quietIfNone) {
  if (!window.orq?.clipboardImage) return false;
  const r = await window.orq.clipboardImage().catch(() => null);
  if (r?.data) {
    const bytes = Uint8Array.from(atob(r.data), (c) => c.charCodeAt(0));
    await addImages([new File([bytes], 'captura.png', { type: 'image/png' })]);
    return true;
  }
  if (r?.paths?.length && await addImagePaths(r.paths)) return true;
  if (!quietIfNone) toast('No hay ninguna imagen en el portapapeles');
  return false;
}

/** Maneja un evento «paste»: devuelve true si eran imágenes (y entonces no se pega texto). */
function pasteImages(e) {
  if (!S.view) return false;
  const cd = e.clipboardData;
  const imgs = [...(cd?.items || [])].filter((i) => i.kind === 'file' && i.type.startsWith('image/')).map((i) => i.getAsFile()).filter(Boolean);
  for (const f of cd?.files || []) if (f.type.startsWith('image/') && !imgs.some((x) => x.size === f.size && x.name === f.name)) imgs.push(f);
  if (imgs.length) { addImages(imgs); return true; }
  const uris = (cd?.getData('text/uri-list') || '').split(/\r?\n/).filter((l) => l.startsWith('file://'));
  if (uris.length && uris.some((u) => IMG_EXT.test(u))) {
    addImagePaths(uris.map((u) => { try { return decodeURIComponent(new URL(u).pathname); } catch { return ''; } }));
    return true;
  }
  // sin texto ni imagen en el evento: puede ser una captura que Chromium no expone; se pide a Electron
  if (!(cd?.getData('text/plain') || '').length) { pasteNative(true); return true; }
  return false;
}

/** Captura de una región de la pantalla, adjunta al mensaje. */
async function captureScreen() {
  if (!S.view) return;
  const pane = P();
  toast('Selecciona la zona de la pantalla (Esc cancela)');
  let r;
  try { r = await rpc('screenshot'); } catch (e) { toast(e.message, 'err'); return; }
  if (!r?.data) return;
  const bytes = Uint8Array.from(atob(r.data), (c) => c.charCodeAt(0));
  const i = S.panes.indexOf(pane);
  if (i >= 0) withPane(i, () => addImages([new File([bytes], 'captura.png', { type: 'image/png' })]));
}

async function addImages(files) {
  if (!S.view) return;
  for (const f of files.slice(0, 10 - S.attach.length)) {
    try {
      S.attach.push(await readImage(f));
    } catch (e) {
      toast(e.message, 'err');
    }
  }
  renderThumbs();
  renderComposerState();
  S.view.ta.focus();
}

function renderThumbs() {
  if (!S.view) return;
  const box = S.view.thumbs;
  box.hidden = !S.attach.length;
  fill(box, S.attach.map((im, i) => h('div', { class: 'thumb', tip: im.name },
    h('img', { src: `data:${im.media_type};base64,${im.data}`, alt: '' }),
    h('button', { class: 'thumb-x', type: 'button', tip: 'Quitar', onclick: () => { S.attach.splice(i, 1); renderThumbs(); renderComposerState(); } }, ic('x')))));
}

function renderComposerState() {
  const s = session(S.current);
  if (!s || !S.view) return;
  const { ta, hint, btns } = S.view;
  const busy = busyStatus(s.status);
  ta.placeholder = busy ? 'Escribe para encolar un mensaje…' : `Escribe a ${agentName(s)}…`;
  hint.textContent = busy ? 'Esc interrumpe · los mensajes nuevos quedan en cola' : '/ comandos · @ archivos · Shift+Enter nueva línea';
  const can = !!ta.value.trim() || S.attach.length > 0;
  const send = h('button', { class: 'send', type: 'button', tip: busy ? 'Encolar (Enter)' : 'Enviar (Enter)', disabled: !can, onclick: sendCurrent }, ic('arrowUp'));
  fill(btns,
    busy ? h('button', { class: 'stop', type: 'button', tip: 'Interrumpir (Esc)', onclick: () => act('interrupt', { sid: s.id }) }, ic('square')) : null,
    send,
  );
}

async function sendCurrent() {
  const sid = S.current;
  if (!sid || !S.view) return;
  const { ta } = S.view;
  const text = ta.value;
  const images = S.attach.map(({ media_type, data }) => ({ media_type, data }));
  if (!text.trim() && !images.length) return;
  ta.value = '';
  S.drafts[sid] = '';
  S.attach = [];
  renderThumbs();
  S.view.autosize?.();
  S.view.slash.hidden = true;
  renderComposerState();
  if (!images.length && text.trim().startsWith('/') && (await handleLocal(text.trim()))) return;
  (S.lastSent ||= {})[sid] = text;
  try {
    await rpc('send', { sid, text, images });
    S.chat?.toBottom();
  } catch (e) {
    toast(e.message, 'err');
    if (S.current === sid && !ta.value) { ta.value = text; S.view.autosize?.(); renderComposerState(); }
  }
}

async function handleLocal(text) {
  const sp = text.search(/\s/);
  const cmd = sp < 0 ? text : text.slice(0, sp);
  const arg = sp < 0 ? '' : text.slice(sp).trim();
  const s = session(S.current);
  const pick = (list, v) => (list.find(([k, l]) => k.toLowerCase() === v.toLowerCase() || l.toLowerCase() === v.toLowerCase()) || [v])[0];
  const onoff = (v) => (/^(on|si|sí|1|true)$/i.test(v) ? true : /^(off|no|0|false)$/i.test(v) ? false : null);
  switch (cmd) {
    case '/model': if (!arg) return false; await setting({ model: pick(MODELS, arg) }); return true;
    case '/effort': if (!arg) return false; await setting({ effort: pick(EFFORTS, arg) }); return true;
    case '/mode': case '/permissions': if (!arg) return false; await setting({ permission_mode: pick(MODES, arg) }); return true;
    case '/autocompact': await setting({ autocompact: arg || 'default' }); return true;
    case '/account': {
      const a = S.accounts.find((x) => x.id === arg || x.label.toLowerCase() === arg.toLowerCase() || x.email === arg);
      if (!arg) { $('.tchip', S.view.toolbar)?.click(); return true; }
      if (!a) { toast(`Cuenta no encontrada: ${arg}`, 'err'); return true; }
      await setting({ account: a.id });
      return true;
    }
    case '/sudo': {
      const b = onoff(arg) ?? !s?.opts.sudo;
      if (b && !S.sudo) sudoModal();
      await setting({ sudo: b });
      return true;
    }
    case '/jefe': case '/boss': await setting({ boss: onoff(arg) ?? !s?.opts.boss }); return true;
    case '/rename':
      if (arg) await setting({ name: arg });
      else { const t = $('.chat-title', S.view.top); if (t) startRename(t, s); }
      return true;
    case '/usage': refreshUsage(s?.opts.account); toast('Actualizando el uso…'); return true;
    case '/clear': case '/new': {
      const id = await act('clear', { sid: S.current });
      if (id) await select(id);
      return true;
    }
  }
  return false;
}


// ================================================================ MCP, prompts, tareas programadas, uso

// ---- servidores MCP

function mcpModal() {
  const list = JSON.parse(JSON.stringify(S.mcpServers || []));
  const body = h('div', { class: 'vstack' });
  // los valores (claves, tokens) no se muestran: se ven como •••••••• y se conservan si no se cambian
  const MASK = '••••••••';
  const kv = (o, sep) => Object.entries(o || {}).map(([k, v]) => `${k}${sep}${v ? MASK : ''}`).join('\n');
  const keepMasked = (next, prev) => Object.fromEntries(Object.entries(next).map(([k, v]) => [k, v === MASK ? (prev?.[k] ?? '') : v]));
  const parseKv = (s, sep) => Object.fromEntries(s.split('\n').map((l) => l.trim()).filter(Boolean).map((l) => {
    const i = l.indexOf(sep);
    return i < 0 ? [l, ''] : [l.slice(0, i).trim(), l.slice(i + sep.length).trim()];
  }));
  const splitArgs = (s) => (s.match(/"[^"]*"|'[^']*'|\S+/g) || []).map((a) => a.replace(/^["']|["']$/g, ''));
  const render = () => fill(body,
    h('div', { class: 'help' }, 'Servidores MCP que Orquesta da a tus sesiones, en cualquier cuenta (Claude, OpenCode, Codex). Los «por defecto» se activan en las sesiones nuevas; en cada sesión puedes elegir cuáles usar desde la barra (cambiarlos reinicia el proceso, la conversación sigue).'),
    list.length ? null : h('div', { class: 'empty' }, 'Todavía no hay servidores. Añade uno o impórtalos de Claude Code.'),
    list.map((m, i) => {
      const isUrl = m._kind === 'url' || (!m._kind && !!m.url);
      return h('div', { class: 'mcp-card' },
        h('div', { class: 'hstack' },
          h('input', { class: 'inp', style: 'flex:1;min-width:140px', placeholder: 'nombre (p. ej. github)', value: m.name, oninput: (e) => { m.name = e.target.value.trim(); } }),
          h('div', { class: 'seg' }, [['cmd', 'Comando'], ['url', 'URL (http)']].map(([k, l]) => h('button', {
            class: 'opt' + ((k === 'url') === isUrl ? ' on' : ''), type: 'button', onclick: () => { m._kind = k; render(); },
          }, l))),
          ib('trash', 'Quitar', () => { list.splice(i, 1); render(); })),
        isUrl
          ? [h('input', { class: 'inp mono', placeholder: 'https://servidor/mcp', value: m.url, oninput: (e) => { m.url = e.target.value.trim(); } }),
            h('textarea', { class: 'inp mono', rows: 2, placeholder: 'Cabeceras, una por línea: Authorization: Bearer …', value: kv(m.headers, ': '), oninput: (e) => { m.headers = keepMasked(parseKv(e.target.value, ':'), m._h ??= { ...m.headers }); } })]
          : [h('input', { class: 'inp mono', placeholder: 'npx -y @modelcontextprotocol/server-github', value: [m.command, ...(m.args || [])].filter(Boolean).join(' '), oninput: (e) => { const a = splitArgs(e.target.value); m.command = a[0] || ''; m.args = a.slice(1); } }),
            h('textarea', { class: 'inp mono', rows: 2, placeholder: 'Variables, una por línea: GITHUB_TOKEN=…', value: kv(m.env, '='), oninput: (e) => { m.env = keepMasked(parseKv(e.target.value, '='), m._e ??= { ...m.env }); } })],
        toggleRow('Activado por defecto en sesiones nuevas', !!m.default_on, (x) => { m.default_on = x; render(); }));
    }),
    h('div', { class: 'hstack' },
      h('button', { class: 'btn small', type: 'button', onclick: () => { list.push({ name: '', command: '', args: [], env: {}, url: '', headers: {}, default_on: true }); render(); } }, ic('plus'), 'Añadir servidor'),
      h('button', { class: 'btn small ghost', type: 'button', tip: 'Copia los servidores de ~/.claude.json', onclick: async () => {
        const n = await act('mcp_import', {});
        if (n === undefined) return;
        toast(n ? `${n} servidor(es) importado(s)` : 'No había servidores nuevos para importar');
        await reloadAccountsNow();
        list.splice(0, list.length, ...JSON.parse(JSON.stringify(S.mcpServers || [])));
        render();
      } }, ic('download'), 'Importar de Claude Code')),
    h('div', { class: 'help' }, 'Las claves quedan en ~/.config/orquesta/config.json (solo tu usuario puede leerlo).'));
  render();
  const m = modal({
    title: 'Servidores MCP', width: 680, body,
    foot: footer('Guardar', async () => {
      const servers = list.map(({ _kind, _h, _e, ...x }) => (_kind === 'url' ? { ...x, command: '', args: [], env: {} } : _kind === 'cmd' ? { ...x, url: '', headers: {} } : x));
      if (await act('mcp_save', { servers }, 'Servidores MCP guardados')) { await reloadAccountsNow(); m.close(); }
    }, { onCancel: () => m.close() }),
  });
}

/** Chip de la barra de la sesión: qué servidores MCP usa. */
function mcpChip(s) {
  const all = S.mcpServers || [];
  if (!all.length) return null;
  const active = s.opts.mcp ?? all.filter((m) => m.default_on).map((m) => m.name);
  const b = h('button', { class: 'tchip', type: 'button', 'aria-label': 'Servidores MCP', tip: 'Servidores MCP de esta sesión (cambiarlos reinicia el proceso)' },
    ic('plug'), h('span', null, `MCP ${active.length}/${all.length}`), ic('chevD', 'chev'));
  b.onclick = () => popMenu(b, [
    { head: 'Servidores MCP' },
    ...all.map((m) => ({
      label: m.name, check: active.includes(m.name), desc: m.url ? 'http' : m.command.split('/').pop(),
      run: () => setting({ mcp: active.includes(m.name) ? active.filter((x) => x !== m.name) : [...active, m.name] }),
    })),
    '-',
    { label: 'Gestionar servidores…', icon: 'sliders', run: mcpModal },
  ]);
  return b;
}

async function reloadAccountsNow() {
  try {
    const st = await rpc('state');
    Object.assign(S, { mcpServers: st.mcpServers, prompts: st.prompts, schedules: st.schedules, accounts: st.accounts });
  } catch {}
}

// ---- prompts guardados

function promptsMenu(at) {
  const ps = S.prompts || [];
  popMenu(at, [
    ps.length ? { head: 'Prompts guardados' } : null,
    ...ps.map((p) => ({ label: p.name, desc: p.text.slice(0, 40), run: () => insertPrompt(p.text) })),
    ps.length ? '-' : null,
    { label: 'Guardar el mensaje actual como prompt…', icon: 'bookmark', run: () => savePromptModal(S.view?.ta.value || '') },
    { label: 'Gestionar prompts…', icon: 'sliders', run: promptsModal },
  ].filter(Boolean));
}

function insertPrompt(text) {
  const v = S.view;
  if (!v) return;
  v.ta.value = v.ta.value.trim() ? v.ta.value.replace(/\s*$/, '\n\n') + text : text;
  S.drafts[S.current] = v.ta.value;
  v.autosize?.();
  renderComposerState();
  v.ta.focus();
}

function savePromptModal(text, idx) {
  const ps = [...(S.prompts || [])];
  const cur = idx != null ? ps[idx] : { name: '', text };
  const name = h('input', { class: 'inp', placeholder: 'Nombre corto (p. ej. revisar-tests)', value: cur.name, autofocus: true });
  const body = h('textarea', { class: 'inp', rows: 8, value: cur.text, placeholder: 'Texto del prompt' });
  const m = modal({
    title: idx != null ? 'Editar prompt' : 'Guardar prompt', width: 600,
    body: [h('div', { class: 'field' }, h('label', null, 'Nombre'), name), h('div', { class: 'field' }, h('label', null, 'Texto'), body),
      h('div', { class: 'help' }, 'Aparece en el botón de marcador del mensaje y al escribir / seguido de su nombre.')],
    foot: footer('Guardar', async () => {
      if (!name.value.trim() || !body.value.trim()) { toast('Pon nombre y texto', 'err'); return; }
      const p = { name: name.value.trim(), text: body.value };
      if (idx != null) ps[idx] = p; else ps.push(p);
      if (await act('prompts_save', { prompts: ps }, 'Prompt guardado')) { S.prompts = ps; m.close(); }
    }, { onCancel: () => m.close() }),
  });
}

function promptsModal() {
  const body = h('div', { class: 'vstack tight' });
  const render = () => fill(body,
    (S.prompts || []).length ? null : h('div', { class: 'empty' }, 'Sin prompts guardados.'),
    (S.prompts || []).map((p, i) => h('div', { class: 'ck' },
      h('div', { class: 'ck-main' }, h('div', { class: 'ck-text' }, p.name), h('div', { class: 'help ellipsis' }, p.text.slice(0, 120))),
      ib('pencil', 'Editar', () => { m.close(); savePromptModal(p.text, i); }),
      ib('trash', 'Borrar', async () => {
        const ps = S.prompts.filter((_, k) => k !== i);
        if (await act('prompts_save', { prompts: ps })) { S.prompts = ps; render(); }
      }))),
    h('div', null, h('button', { class: 'btn small', onclick: () => { m.close(); savePromptModal(''); } }, ic('plus'), 'Nuevo prompt')));
  render();
  const m = modal({ title: 'Prompts guardados', width: 600, body });
}

// ---- tareas programadas

const WHEN = [['daily', 'Todos los días'], ['weekdays', 'Lunes a viernes'], ['hourly', 'Cada hora'], ['interval', 'Cada N minutos']];
function whenText(s) {
  if (s.when === 'interval') return `cada ${s.every || '?'} min`;
  if (s.when === 'hourly') return `cada hora, minuto ${String(s.time || '0').padStart(2, '0')}`;
  return `${labelOf(WHEN, s.when).toLowerCase()} a las ${s.time || '09:00'}`;
}

function schedulesModal() {
  const body = h('div', { class: 'vstack tight' });
  const render = () => fill(body,
    h('div', { class: 'help' }, 'A la hora indicada Orquesta crea una sesión con la cuenta y carpeta elegidas y le da la instrucción. Necesita que Orquesta esté abierta o en segundo plano. Te avisa cuando termina.'),
    (S.schedules || []).length ? null : h('div', { class: 'empty' }, 'Sin tareas programadas.'),
    (S.schedules || []).map((sc) => h('div', { class: 'ck' },
      h('div', { class: 'ck-main' },
        h('div', { class: 'ck-text' }, h('span', { class: 'dot', vars: { '--c': accColor(sc.account) } }), sc.name),
        h('div', { class: 'help ellipsis' }, `${whenText(sc)} · ${accLabel(sc.account)} · ${sc.inbox ? 'Mensajes' : base(sc.cwd)}${sc.last_run ? ' · última ' + ago(sc.last_run) : ''}`)),
      h('span', { class: 'switch click' + (sc.enabled ? ' on' : ''), tip: sc.enabled ? 'Activa' : 'Pausada', onclick: async () => {
        const r = await act('schedule_save', { schedule: { ...sc, enabled: !sc.enabled } });
        if (r) { S.schedules = r; render(); }
      } }),
      ib('play', 'Ejecutar ahora', async () => { const id = await act('schedule_run', { id: sc.id }, 'Tarea iniciada'); if (id) { m.close(); select(id); } }),
      ib('pencil', 'Editar', () => { m.close(); scheduleEditor(sc); }),
      ib('trash', 'Borrar', async () => { const r = await act('schedule_delete', { id: sc.id }); if (r) { S.schedules = r; render(); } }))),
    h('div', null, h('button', { class: 'btn small', onclick: () => { m.close(); scheduleEditor(); } }, ic('plus'), 'Nueva tarea')));
  render();
  const m = modal({ title: 'Tareas programadas', width: 680, body });
}

function scheduleEditor(sc, preset) {
  const cur = session(S.current);
  const f = sc ? { ...sc } : {
    id: '', name: '', enabled: true, account: cur?.opts.account || S.defaultAccount || S.accounts[0]?.id || '',
    cwd: cur?.opts.repo || cur?.opts.cwd || S.home, prompt: '', model: S.defaults.model, effort: S.defaults.effort,
    permission_mode: 'acceptEdits', worktree: false, when: 'daily', time: '09:00', every: 60, ...preset,
  };
  const body = h('div', { class: 'vstack' });
  const name = h('input', { class: 'inp', value: f.name, placeholder: 'p. ej. Tests nocturnos', oninput: (e) => { f.name = e.target.value; } });
  const prompt = h('textarea', { class: 'inp', rows: 4, value: f.prompt, placeholder: 'Corre todos los tests; si algo falla, arréglalo y deja un resumen.', oninput: (e) => { f.prompt = e.target.value; } });
  const cwd = h('input', { class: 'inp mono', value: f.cwd, oninput: (e) => { f.cwd = e.target.value; } });
  const render = () => {
    const a = acc(f.account);
    fill(body,
      h('div', { class: 'field' }, h('label', null, 'Nombre'), name),
      h('div', { class: 'field' }, h('label', null, 'Cuenta'), h('div', { class: 'seg' }, S.accounts.filter((x) => !f.inbox || !isAcpAcc(x)).map((x) => h('button', {
        class: 'opt' + (f.account === x.id ? ' on' : ''), type: 'button', vars: { '--c': x.color }, onclick: () => { f.account = x.id; render(); },
      }, h('span', { class: 'dot', vars: { '--c': x.color } }), x.label)))),
      f.inbox ? null : h('div', { class: 'field' }, h('label', null, 'Carpeta'), h('div', { class: 'hstack nowrap' }, cwd,
        h('button', { class: 'btn', type: 'button', onclick: async () => { const p = await window.orq?.pickFolder?.(f.cwd); if (p) { f.cwd = p; cwd.value = p; } } }, ic('folderOpen'), 'Elegir…'))),
      h('div', { class: 'field' }, h('label', null, 'Instrucción'), prompt),
      h('div', { class: 'field' }, h('label', null, 'Cuándo'), h('div', { class: 'hstack' },
        dropdown(WHEN, f.when, (v) => { f.when = v; if (v === 'hourly' && f.time.includes(':')) f.time = '0'; if (v !== 'hourly' && !f.time.includes(':')) f.time = '09:00'; render(); }, { icon: 'clock', width: 200 }),
        f.when === 'interval'
          ? [h('input', { class: 'inp', type: 'number', min: '5', style: 'width:90px', value: String(f.every || 60), oninput: (e) => { f.every = +e.target.value || 60; } }), h('span', { class: 'help' }, 'minutos')]
          : f.when === 'hourly'
            ? [h('span', { class: 'help' }, 'en el minuto'), h('input', { class: 'inp', type: 'number', min: '0', max: '59', style: 'width:80px', value: String(parseInt(f.time) || 0), oninput: (e) => { f.time = String(Math.min(59, Math.max(0, +e.target.value || 0))); } })]
            : h('input', { class: 'inp', type: 'time', style: 'width:130px', value: f.time, oninput: (e) => { f.time = e.target.value; } }))),
      a && !isAcpAcc(a) ? h('div', { class: 'grid2' },
        h('div', { class: 'field' }, h('label', null, 'Modelo'), dropdown(MODELS, f.model, (v) => { f.model = v; render(); }, { icon: 'sparkle' })),
        h('div', { class: 'field' }, h('label', null, 'Esfuerzo'), dropdown(EFFORTS, f.effort, (v) => { f.effort = v; render(); }, { icon: 'zap' })),
        f.inbox ? null : h('div', { class: 'field' }, h('label', null, 'Permisos'), dropdown(MODES, f.permission_mode, (v) => { f.permission_mode = v; render(); }, { icon: 'shield' }))) : null,
      a?.auth === 'opencode' ? h('div', { class: 'field' }, h('label', null, 'Modelo'), selectBtn([['', 'Por defecto de opencode'], ...S.ocModels.map((x) => [x, x])], f.model, (v) => { f.model = v; render(); }, 'sparkle')) : null,
      h('div', { class: 'help' }, f.inbox ? 'Lee tu correo y WhatsApp a la hora indicada. Si redacta respuestas, quedan por aprobar en Mensajes.' : 'Sin nadie que apruebe permisos, conviene «Aceptar ediciones» o «Automático».'),
      f.inbox ? null : toggleRow('Aislar en un worktree', f.worktree, (x) => { f.worktree = x; render(); }, 'Cada ejecución en su propia rama (solo repos git)'),
      toggleRow('Activa', f.enabled, (x) => { f.enabled = x; render(); }));
  };
  render();
  const m = modal({
    title: sc ? 'Editar tarea' : 'Nueva tarea programada', width: 640, body,
    foot: footer('Guardar', async () => {
      const r = await act('schedule_save', { schedule: f }, 'Tarea guardada');
      if (r) { S.schedules = r; m.close(); schedulesModal(); }
    }, { onCancel: () => m.close() }),
  });
}

// ---- historial de uso

async function usageModal(a) {
  let pts = [];
  try { pts = await rpc('usage_history', { account: a.id, days: 7 }); } catch {}
  const W = 620, H = 220, L = 34, B = 24;
  const t1 = now(), t0 = t1 - 7 * 86400;
  const x = (t) => L + ((t - t0) / (t1 - t0)) * (W - L - 8);
  const y = (v) => 8 + (1 - v) * (H - B - 8);
  const line = (key, cls) => {
    const p = pts.filter((q) => q[key] != null);
    if (!p.length) return '';
    return `<polyline class="ln ${cls}" points="${p.map((q) => `${x(q.t).toFixed(1)},${y(q[key]).toFixed(1)}`).join(' ')}"/>`;
  };
  let grid = '';
  for (const v of [0, 0.25, 0.5, 0.75, 1]) grid += `<line x1="${L}" x2="${W - 8}" y1="${y(v)}" y2="${y(v)}" class="gl"/><text x="${L - 6}" y="${y(v) + 4}" class="ax" text-anchor="end">${v * 100}%</text>`;
  for (let d = 0; d <= 7; d++) {
    const t = t0 + d * 86400;
    const lbl = new Date(t * 1000).toLocaleDateString('es', { weekday: 'short' });
    grid += `<text x="${x(t)}" y="${H - 6}" class="ax" text-anchor="${x(t) > W - 30 ? 'end' : 'middle'}">${lbl}</text>`;
  }
  const svg = `<svg viewBox="0 0 ${W} ${H}" width="100%" role="img" aria-label="Uso de los últimos 7 días">${grid}${line('s', 's7')}${line('f', 's5')}`
    + `<g class="hov" visibility="hidden"><line class="cross" y1="8" y2="${H - B}"/><circle class="pt s7" r="4.5"/><circle class="pt s5" r="4.5"/></g></svg>`;
  const pctTxt = (v) => (v == null ? '—' : Math.round(v * 100) + ' %');
  const last = (key) => pctTxt(pts.filter((q) => q[key] != null).pop()?.[key]);
  const chart = h('div', { class: 'chart', html: svg });
  const tip = h('div', { class: 'chart-tip', hidden: true });
  chart.append(tip);
  const hov = chart.querySelector('.hov');
  chart.addEventListener('mousemove', (e) => {
    const r = chart.getBoundingClientRect();
    const t = t0 + (((e.clientX - r.left) / r.width * W - L) / (W - L - 8)) * (t1 - t0);
    const p = pts.reduce((a2, q) => (Math.abs(q.t - t) < Math.abs(a2.t - t) ? q : a2), pts[0]);
    if (!p) return;
    hov.setAttribute('visibility', 'visible');
    const ln = hov.querySelector('.cross');
    ln.setAttribute('x1', x(p.t));
    ln.setAttribute('x2', x(p.t));
    for (const [cls, key] of [['s7', 's'], ['s5', 'f']]) {
      const c = hov.querySelector('.' + cls);
      c.setAttribute('visibility', p[key] == null ? 'hidden' : 'inherit');
      if (p[key] != null) { c.setAttribute('cx', x(p.t)); c.setAttribute('cy', y(p[key])); }
    }
    tip.hidden = false;
    fill(tip, new Date(p.t * 1000).toLocaleString('es', { weekday: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit' }), h('br'), `5 h ${pctTxt(p.f)} · semana ${pctTxt(p.s)}`);
    const px = x(p.t) / W * r.width;
    tip.style.left = (px > r.width / 2 ? px - tip.offsetWidth - 10 : px + 10) + 'px';
  });
  chart.addEventListener('mouseleave', () => { hov.setAttribute('visibility', 'hidden'); tip.hidden = true; });
  modal({
    title: `Uso de «${a.label}» (7 días)`, width: 700,
    body: [
      h('div', { class: 'hstack' }, h('span', { class: 'legend', vars: { '--c': 'var(--chart-1)' } }, `Ventana de 5 h: ${last('f')}`), h('span', { class: 'legend', vars: { '--c': 'var(--chart-2)' } }, `Semanal: ${last('s')}`)),
      pts.length ? chart : h('div', { class: 'empty' }, 'Todavía no hay datos: se van guardando mientras usas la cuenta o al actualizar el uso.'),
      h('div', { class: 'help' }, `${plural(pts.length, 'medición', 'mediciones')}. Se guarda como mucho una cada 5 minutos.`),
    ],
  });
}

// ---- búsqueda dentro de las conversaciones

let searchSeq = 0;
async function searchContent(q) {
  const seq = ++searchSeq;
  if (q.trim().length < 3) { S.searchHits = []; renderHist(); return; }
  S.searchHits = null;
  renderHist();
  let hits = [];
  try { hits = await rpc('search', { q }); } catch {}
  if (seq !== searchSeq) return;
  S.searchHits = hits;
  renderHist();
}

// ================================================================ modales

function sudoModal(who) {
  if (modals.some((c) => c.kind === 'sudo')) return;
  const pw = h('input', { class: 'inp', type: 'password', placeholder: 'Contraseña de tu usuario', autofocus: true, autocomplete: 'off' });
  const err = h('div', { class: 'help warn', hidden: true });
  const ok = async () => {
    if (!pw.value) return;
    okBtn.disabled = true;
    okBtn.textContent = 'Comprobando…';
    err.hidden = true;
    try {
      await rpc('sudo_unlock', { pw: pw.value });
      S.sudo = true;
      scheduleSide();
      toast('sudo desbloqueado');
      m.close();
    } catch (e) {
      err.textContent = e.message;
      err.hidden = false;
      okBtn.disabled = false;
      okBtn.textContent = 'Desbloquear';
      pw.select();
    }
  };
  pw.onkeydown = (e) => { if (e.key === 'Enter') ok(); };
  const okBtn = h('button', { class: 'btn primary', type: 'button', onclick: ok }, 'Desbloquear');
  const m = modal({
    title: 'Desbloquear sudo',
    body: [
      who ? h('div', { class: 'strong' }, `«${who}» quiere ejecutar un comando con sudo.`) : null,
      h('div', { class: 'help' }, 'La contraseña se comprueba con sudo y queda solo en memoria mientras Orquesta esté abierta (nunca en disco). Solo la reciben las sesiones con «sudo» activado, a través de SUDO_ASKPASS.'),
      pw, err,
    ],
    foot: [h('button', { class: 'btn ghost', type: 'button', onclick: () => m.close() }, 'Cancelar'), okBtn],
  });
  modals[modals.length - 1].kind = 'sudo';
}

function denyModal(sid, req) {
  const reason = h('textarea', { class: 'inp', rows: 3, placeholder: 'Opcional: el agente lo leerá', autofocus: true });
  const ok = async () => { m.close(); await act('permission', { sid, req, allow: false, always: false, message: reason.value }); };
  reason.onkeydown = (e) => { if (e.key === 'Enter' && (e.ctrlKey || !e.shiftKey)) { e.preventDefault(); ok(); } };
  const m = modal({ title: 'Rechazar', body: [h('div', { class: 'help' }, '¿Por qué? (opcional)'), reason], foot: footer('Rechazar', ok, { danger: true, onCancel: () => m.close() }) });
}

// ================================================================ mensajes (correo y WhatsApp)

const CH = { correo: { name: 'Correo', app: 'Thunderbird', icon: 'mail' }, whatsapp: { name: 'WhatsApp', app: 'ZapZap', icon: 'message' } };
const CH_ST = {
  ok: ['ok', 'Conectado'], sleep: ['ok', 'Listo'], loading: ['warn', 'Abriendo…'], restart: ['warn', 'Hay que reabrirlo'], login: ['warn', 'Falta vincular'],
  setup: ['off', 'Sin conectar'], off: ['off', 'Sin conectar'], changed: ['bad', 'Necesita actualización'], error: ['bad', 'Con error'],
};
const ASK_SUMMARY = 'Resume lo que tengo sin leer de los últimos días en el correo y en WhatsApp: primero lo que necesita respuesta mía o tiene fecha, después lo demás muy breve.';
const ASK_REPLY = 'Revisa lo que tengo sin leer de los últimos días en el correo y en WhatsApp y prepara una respuesta para cada mensaje que la necesite. Si para alguno falta una decisión mía, pregúntamela. Al final dime cuáles dejaste sin responder y por qué.';

function inboxModal() {
  let st = null, showDone = false, busy = {};
  const edits = {}; // lo que se está escribiendo no se pierde al llegar novedades
  const body = h('div', { class: 'vstack inbox' }, h('div', { class: 'empty' }, 'Comprobando conexiones…'));
  const load = async () => {
    const r = await act('inbox_state', {});
    if (!r || !m.el.isConnected) return;
    st = r;
    render();
  };
  const go = async (prompt) => { const id = await act('inbox_start', { prompt }); if (id) { m.close(); select(id); } };
  const save = async (patch) => { const r = await act('inbox_save', { settings: { ...st.settings, ...patch } }); if (r) { st.settings = r; load(); } };
  const connect = async (k) => {
    busy[k] = true; render();
    const r = await act('inbox_connect', { channel: k }, `${CH[k].name} conectado`);
    busy[k] = false; render();
    if (r) load();
  };
  const wake = async (k) => { busy[k] = true; render(); await act('inbox_open', { channel: k }); busy[k] = false; load(); };
  const card = (k) => {
    const c = st[k], [cls, label] = CH_ST[c.state] || CH_ST.error;
    const on = c.on && c.state !== 'setup';
    return h('div', { class: 'mcp-card ch' },
      h('div', { class: 'hstack nowrap' }, ic(CH[k].icon), h('b', null, CH[k].name), h('span', { class: 'help' }, `con ${CH[k].app}`), h('div', { class: 'grow' }),
        h('span', { class: 'stt ' + cls }, busy[k] ? 'Trabajando…' : label)),
      h('div', { class: 'help' }, c.detail),
      h('div', { class: 'hstack' },
        !on ? h('button', { class: 'btn small primary', type: 'button', disabled: !!busy[k], onclick: () => connect(k) }, ic('plug'), c.on ? 'Completar conexión' : 'Conectar') : null,
        on && c.state !== 'ok' ? h('button', { class: 'btn small', type: 'button', disabled: !!busy[k], onclick: () => wake(k) }, ic('refresh'), 'Probar ahora') : null,
        c.on ? h('button', { class: 'btn small ghost', type: 'button', onclick: () => save({ [k === 'correo' ? 'mail' : 'whatsapp']: false }) }, 'Desconectar') : null));
  };
  const send = async (list) => {
    if (await act('inbox_send', { items: list.map((i) => ({ id: i.id, text: edits[i.id] ?? i.text })) })) { list.forEach((i) => delete edits[i.id]); load(); }
  };
  const item = (i) => {
    const sending = i.status === 'sending';
    const ta = h('textarea', { class: 'inp', value: edits[i.id] ?? i.text, disabled: sending, 'data-item': i.id, 'aria-label': `Mensaje para ${i.title}`, oninput: (e) => { edits[i.id] = e.target.value; grow(e.target); } });
    setTimeout(() => grow(ta));
    const all = [...i.to, ...i.cc.map((x) => `cc: ${x}`)].join(', ');
    return h('div', { class: 'mcp-card out' },
      h('div', { class: 'hstack nowrap' }, ic(CH[i.channel].icon), h('b', { class: 'ellipsis', tip: all || i.title }, i.channel === 'correo' ? `Para: ${all}` : i.title), h('div', { class: 'grow' }),
        h('span', { class: 'help nowrap' }, ago(i.created))),
      i.subject ? h('div', { class: 'help ellipsis' }, i.subject) : null,
      i.context ? h('details', null, h('summary', { class: 'help' }, i.kind === 'new' ? 'Detalles' : 'Lo que se responde'), h('div', { class: 'ck-quote' }, i.context)) : null,
      ta,
      i.warn ? h('div', { class: 'help warn' }, ic('alert'), ' ', i.warn) : null,
      i.error ? h('div', { class: 'help bad' }, ic('alert'), ' ', i.error) : null,
      h('div', { class: 'hstack' },
        h('button', { class: 'btn small primary', type: 'button', disabled: sending, onclick: () => send([i]) }, ic('arrowUp'), sending ? 'Enviando…' : i.status === 'pending' ? 'Enviar' : 'Reintentar'),
        h('button', { class: 'btn small ghost', type: 'button', disabled: sending, onclick: async () => { if (await act('inbox_discard', { id: i.id })) load(); } }, 'Descartar'),
        i.sid ? h('button', { class: 'link-btn', type: 'button', onclick: () => { m.close(); select(i.sid); } }, 'Ver conversación') : null));
  };
  const grow = (t) => { t.style.height = 'auto'; t.style.height = Math.min(260, t.scrollHeight + 2) + 'px'; };
  const render = () => {
    if (!st) return;
    const foc = document.activeElement?.dataset?.item, pos = foc ? document.activeElement.selectionStart : 0;
    const top = m.el.querySelector('.modal-body').scrollTop;
    const open = st.items.filter((i) => ['pending', 'sending', 'error', 'unsure'].includes(i.status));
    const done = st.items.filter((i) => ['sent', 'discarded'].includes(i.status));
    const ready = open.filter((i) => i.status === 'pending' && !i.warn); // las que llevan advertencia se aprueban una a una
    const any = st.settings.mail || st.settings.whatsapp;
    const s = st.settings;
    const claude = S.accounts.filter((a) => !isAcpAcc(a));
    fill(body,
      h('div', { class: 'grid2' }, card('correo'), card('whatsapp')),
      any ? h('div', { class: 'hstack' },
        h('button', { class: 'btn small', type: 'button', onclick: () => go(ASK_SUMMARY) }, ic('list'), 'Resumir lo no leído'),
        h('button', { class: 'btn small', type: 'button', onclick: () => go(ASK_REPLY) }, ic('pencil'), 'Preparar respuestas a todo'),
        h('button', { class: 'btn small', type: 'button', onclick: () => go('') }, ic('plus'), 'Conversación nueva'),
        h('button', { class: 'btn small ghost', type: 'button', onclick: () => { m.close(); scheduleEditor(null, { inbox: true, name: 'Resumen de mensajes', prompt: ASK_SUMMARY, account: st.account || S.defaultAccount }); } }, ic('clock'), 'Resumen automático…')) : null,
      any || open.length ? h('section', { class: 'set-sec' },
        h('div', { class: 'hstack' }, h('h3', null, `Por aprobar${open.length ? ` (${open.length})` : ''}`), h('div', { class: 'grow' }),
          ready.length > 1 ? h('button', { class: 'btn small', type: 'button', onclick: () => confirmModal(`Enviar ${ready.length} mensajes`, `Se enviarán a: ${ready.map((i) => i.title).join(', ')}.`, 'Enviar todo', () => send(ready)) }, `Enviar todo (${ready.length})`) : null),
        open.length ? open.map(item) : h('div', { class: 'help' }, 'Aquí aparecen las respuestas que redacta Claude. Nada sale sin que lo apruebes, y puedes editarlas antes.')) : null,
      done.length ? h('section', { class: 'set-sec' },
        h('button', { class: 'link-btn', type: 'button', style: 'align-self:flex-start', onclick: () => { showDone = !showDone; render(); } }, ic(showDone ? 'chevD' : 'chevR'), `Anteriores (${done.length})`),
        showDone ? done.slice(0, 40).map((i) => h('div', { class: 'ck' }, ic(CH[i.channel].icon), h('div', { class: 'ck-main' },
          h('div', { class: 'ck-text' }, i.title), h('div', { class: 'help ellipsis' }, `${i.status === 'sent' ? (i.auto ? 'enviado automáticamente' : 'enviado') : 'descartado'} · ${ago(i.done || i.created)} · ${i.text}`)))) : null) : null,
      any ? h('section', { class: 'set-sec' },
        h('h3', null, 'Preferencias'),
        s.mail ? toggleRow('Enviar las respuestas de correo sin preguntar', s.mail_auto, (v) => save({ mail_auto: v }), 'Solo respuestas. Los correos nuevos y las que irían a una dirección distinta del remitente siempre esperan tu aprobación.') : null,
        s.whatsapp ? toggleRow('Enviar las respuestas de WhatsApp sin preguntar', s.whatsapp_auto, (v) => save({ whatsapp_auto: v }), 'Claude puede equivocarse o ser engañado por lo que le escriban; con esto activado no podrás frenarlo antes.') : null,
        h('div', { class: 'hstack' },
          claude.length > 1 ? [h('span', { class: 'lbl2' }, 'Cuenta'), dropdown(claude.map((a) => [a.id, a.label]), st.account, (v) => save({ account: v }), { icon: 'users' })] : null,
          h('span', { class: 'lbl2' }, 'Modelo'), dropdown([['', 'El predeterminado'], ...MODELS], s.model, (v) => save({ model: v }), { icon: 'sparkle' }))) : null,
      h('div', { class: 'help' }, 'Estas conversaciones solo tienen acceso a tus mensajes: sin archivos, terminal, internet ni otros servidores. Lo que leen se procesa con tu cuenta de Claude. ',
        'WhatsApp no permite oficialmente automatizar cuentas personales: con uso normal el riesgo es bajo, pero podría restringir la tuya. Evita los envíos masivos.'));
    m.el.querySelector('.modal-body').scrollTop = top;
    if (foc) { const t = body.querySelector(`[data-item="${foc}"]`); if (t && !t.disabled) { t.focus(); t.setSelectionRange(pos, pos); } }
  };
  const m = modal({ title: 'Mensajes', width: 760, body, onClose: () => { S.inboxLoad = null; } });
  S.inboxLoad = load;
  load();
}

// ================================================================ diagnóstico

const DG = { ok: ['ok', 'check'], warn: ['warn', 'alert'], fail: ['bad', 'x'], off: ['off', 'more'] };
function diagModal() {
  let res = null, running = false, total = 0;
  let got = {};
  const body = h('div', { class: 'vstack' });
  const list = () => (running ? Object.values(got) : res?.checks || []);
  const report = () => list().map((c) => `[${c.status}] ${c.group} · ${c.name}: ${c.detail}${c.fix ? ` → ${c.fix}` : ''}`).join('\n');
  const doAct = (c) => {
    if (c.act === 'login') { m.close(); loginModal(acc(c.id.replace('cuenta:', ''))); }
    else if (c.act === 'inbox') { m.close(); inboxModal(); }
  };
  const run = async (deep) => {
    running = true; got = {}; total = 0; render();
    const r = await act('diag', { deep });
    running = false;
    if (r) res = S.diag = r;
    render(); scheduleSide();
  };
  const render = () => {
    const l = list(), bad = l.filter((c) => c.status === 'fail').length, warn = l.filter((c) => c.status === 'warn').length;
    const groups = [...new Set(l.map((c) => c.group))];
    const head = running ? ['info', `Revisando… ${l.length}${total ? ` de ${total}` : ''}`]
      : !res ? ['off', 'Aún no se ha revisado']
        : bad ? ['bad', `${bad} ${bad === 1 ? 'cosa no funciona' : 'cosas no funcionan'}${warn ? ` y ${plural(warn, 'aviso')}` : ''}`]
          : warn ? ['warn', `Funciona, con ${plural(warn, 'aviso')}`] : ['ok', 'Todo funciona'];
    fill(body,
      h('div', { class: 'dg-head' },
        h('div', null, h('div', { class: 'dg-sum stt ' + head[0] }, head[1]),
          h('div', { class: 'help' }, !running && res ? `${res.deep ? 'Prueba completa' : 'Revisión rápida'} ${ago(res.at)}` : 'Se revisa sola una vez al día y cuando se actualiza algún programa')),
        h('div', { class: 'grow' }),
        h('button', { class: 'btn small', type: 'button', disabled: running, onclick: () => run(false) }, ic('refresh'), 'Revisar'),
        h('button', { class: 'btn small', type: 'button', disabled: running, tip: 'Además manda un mensaje mínimo con cada cuenta de Claude y abre Thunderbird y ZapZap para leer de verdad (no envía nada)', onclick: () => run(true) }, 'Prueba completa')),
      groups.map((g) => {
        const rows = l.filter((c) => c.group === g).sort((a, b) => a.name.localeCompare(b.name));
        return h('section', { class: 'dg-group' }, h('h3', null, g), rows.map((c) => {
          const [cls, icon] = DG[c.status] || DG.fail;
          return h('div', { class: 'dg-row' }, h('span', { class: 'dg-ic ' + cls }, ic(icon)),
            h('div', { class: 'ck-main' }, h('div', null, h('span', { class: 'dg-name' }, c.name), ' ', h('span', { class: 'help' }, c.detail)),
              c.fix ? h('div', { class: 'help' }, '→ ', c.fix) : null,
              c.broke && c.status === 'fail' ? h('div', { class: 'help bad' }, `Antes funcionaba; falla desde ${ago(c.since)}`) : null),
            c.act && c.status !== 'ok' && !running ? h('button', { class: 'btn small', type: 'button', onclick: () => doAct(c) }, c.act === 'login' ? 'Iniciar sesión' : 'Abrir Mensajes') : null);
        }));
      }),
      l.length && !running ? h('div', { class: 'hstack' }, h('button', { class: 'btn small ghost', type: 'button', onclick: () => copy(report(), 'Informe copiado') }, ic('copy'), 'Copiar informe')) : null);
  };
  const m = modal({ title: 'Diagnóstico', width: 700, body, onClose: () => { S.diagEvent = null; } });
  S.diagEvent = (e) => {
    if (e.state === 'start') { running = true; got = {}; total = e.total; }
    if (e.state === 'one') got[e.check.id] = e.check;
    if (e.state === 'done') { running = false; res = e.result; }
    render();
  };
  render();
  rpc('diag_last').then((r) => {
    if (running) return;
    res = r;
    if (r?.checks) render(); else run(false);
  }).catch(() => {});
}

function settingsModal() {
  const d = { ...S.defaults };
  const body = h('div', { class: 'vstack' });
  const sec = (title, ...kids) => h('section', { class: 'set-sec' }, h('h3', null, title), kids);
  const pic = (cls) => h('span', { class: 'tp ' + cls },
    h('span', { class: 'tp-side' }, h('i', { class: 'a' }), h('i', { class: 's' }), h('i'), h('i', { class: 's' })),
    h('span', { class: 'tp-main' }, h('i', { class: 'u' }), h('i', { class: 't' }), h('i', { class: 's' }), h('i', { class: 'c' })));
  const saveRemote = async (patch) => {
    const r = await act('remote_save', { remote: { ...S.remote, ...patch } });
    if (r) { S.remote = r; render(); }
  };
  const render = () => fill(body,
    sec('Apariencia',
      h('div', { class: 'themes', role: 'radiogroup', 'aria-label': 'Tema' }, THEMES.map(([k, l, icon]) => h('button', {
        class: 'theme-opt' + (themePref === k ? ' on' : ''), type: 'button', role: 'radio', 'aria-checked': String(themePref === k), 'data-theme-pref': k,
        onclick: () => { setTheme(k); render(); body.querySelector(`[data-theme-pref="${k}"]`)?.focus(); },
      }, h('span', { class: 'theme-pic' }, k === 'system' ? [pic('l'), pic('d')] : pic(k === 'light' ? 'l' : 'd')),
      h('span', { class: 'lbl3' }, ic(icon), l)))),
      h('div', { class: 'hstack' },
        h('span', { class: 'lbl2' }, 'Tamaño'),
        h('button', { class: 'btn small', type: 'button', tip: 'Más pequeña (Ctrl −)', onclick: () => window.orq?.zoom?.(-0.5) }, 'A−'),
        h('button', { class: 'btn small', type: 'button', tip: 'Tamaño normal (Ctrl 0)', onclick: () => window.orq?.zoom?.(0) }, 'Normal'),
        h('button', { class: 'btn small', type: 'button', tip: 'Más grande (Ctrl +)', onclick: () => window.orq?.zoom?.(0.5) }, 'A+'),
        h('span', { class: 'help' }, 'o con Ctrl + / Ctrl − / Ctrl 0'))),
    sec('Sesiones nuevas de Claude',
      h('div', { class: 'grid2' },
        h('div', { class: 'field' }, h('label', null, 'Modelo'), dropdown(MODELS, d.model, (v) => { d.model = v; render(); }, { icon: 'sparkle' })),
        h('div', { class: 'field' }, h('label', null, 'Esfuerzo'), dropdown(EFFORTS, d.effort, (v) => { d.effort = v; render(); }, { icon: 'zap' })),
        h('div', { class: 'field' }, h('label', null, 'Permisos'), dropdown(MODES, d.permission_mode, (v) => { d.permission_mode = v; render(); }, { icon: 'shield' })))),
    sec('Herramientas',
      h('div', { class: 'hstack' },
        h('button', { class: 'btn small', type: 'button', onclick: () => { m.close(); mcpModal(); } }, ic('plug'), `Servidores MCP (${(S.mcpServers || []).length})`),
        h('button', { class: 'btn small', type: 'button', onclick: () => { m.close(); promptsModal(); } }, ic('bookmark'), `Prompts (${(S.prompts || []).length})`),
        h('button', { class: 'btn small', type: 'button', onclick: () => { m.close(); schedulesModal(); } }, ic('clock'), `Tareas programadas (${(S.schedules || []).length})`),
        h('button', { class: 'btn small', type: 'button', onclick: () => { m.close(); inboxModal(); } }, ic('mail'), 'Mensajes'),
        h('button', { class: 'btn small', type: 'button', onclick: () => { m.close(); diagModal(); } }, ic('activity'), 'Diagnóstico'))),
    sec('Al cerrar la ventana con sesiones abiertas',
      h('div', { class: 'seg' }, [['ask', 'Preguntar'], ['background', 'Dejarlas en segundo plano'], ['quit', 'Detenerlas']].map(([k, l]) =>
        h('button', { class: 'opt' + (S.closeMode === k ? ' on' : ''), type: 'button', onclick: () => { window.__orqSetCloseMode(k); render(); } }, l))),
      h('div', { class: 'help' }, 'En segundo plano siguen trabajando y te avisan en el escritorio. Al abrir Orquesta las encuentras tal cual.')),
    sec('Acceso desde otras apps (Puente)',
      h('div', { class: 'seg' }, [[true, 'Permitido'], [false, 'Desactivado']].map(([k, l]) =>
        h('button', { class: 'opt' + (!!S.remote?.enabled === k ? ' on' : ''), type: 'button', onclick: () => saveRemote({ enabled: k }) }, l))),
      S.remote?.enabled ? h('div', { class: 'hstack' }, h('span', { class: 'lbl2' }, 'Sudo desde ahí'),
        h('div', { class: 'seg' }, [[false, 'No'], [true, 'Sí']].map(([k, l]) =>
          h('button', { class: 'opt' + (!!S.remote.sudo === k ? ' on' : ''), type: 'button', onclick: () => saveRemote({ sudo: k }) }, l)))) : null,
      h('div', { class: 'help' }, 'Solo apps de este computador con tu usuario, por un socket privado (no abre ningún puerto). '
        + (S.remoteSeen ? `Último uso: ${ago(S.remoteSeen)}. ` : '')
        + (S.service ? 'Orquesta sigue disponible para ellas aunque cierres la ventana; «Salir de Orquesta» lo corta.' : ''))),
    sec('Atajos',
      h('div', { class: 'keys' }, [['Ctrl N', 'Nueva sesión'], ['Ctrl K', 'Buscar'], ['Ctrl P', 'Paleta'], ['Ctrl J', 'La que te necesita'], ['Enter', 'Enviar'], ['Shift Enter', 'Nueva línea'], ['Esc', 'Interrumpir'], ['/', 'Comandos']]
        .map(([k, l]) => h('div', { class: 'key' }, h('span', null, l), kbds(k))))),
  );
  render();
  const m = modal({
    title: 'Ajustes', width: 620, body,
    foot: footer('Guardar', async () => {
      if (await act('defaults', d, 'Guardado')) { S.defaults = d; m.close(); }
    }, { onCancel: () => m.close(), left: h('button', { class: 'btn small danger', type: 'button', onclick: () => { m.close(); quitAll(); } }, ic('logout'), 'Salir de Orquesta') }),
  });
}

async function terminal(body, okMsg) {
  if (await act('terminal', body)) toast(okMsg);
}

function accountModal(a) {
  const isNew = !a;
  const f = {
    kind: a ? (a.auth === 'codex' ? 'codex' : a.auth === 'opencode' ? 'opencode' : 'claude') : 'claude',
    label: a?.label || '', color: a?.color || COLORS[S.accounts.length % COLORS.length], email: a?.email || '',
    method: 'token', token: '', configDir: '',
  };
  const body = h('div', { class: 'vstack' });
  const labelInp = h('input', { class: 'inp', value: f.label, placeholder: 'p. ej. Trabajo', oninput: () => { f.label = labelInp.value; } });
  const emailInp = h('input', { class: 'inp', value: f.email, placeholder: 'tu@correo.com', oninput: () => { f.email = emailInp.value; } });
  const tokenInp = h('input', { class: 'inp mono', type: 'password', placeholder: isNew ? 'sk-ant-oat01-…' : 'Pega un token nuevo para reemplazar el actual (opcional)', oninput: () => { f.token = tokenInp.value; } });
  const dirInp = h('input', { class: 'inp mono', placeholder: '~/.claude-cuenta2', oninput: () => { f.configDir = dirInp.value; } });
  const render = () => {
    const kinds = [['claude', 'Claude'], ['codex', 'ChatGPT · Codex'], ['opencode', 'Otros modelos']];
    const parts = [];
    if (isNew) {
      parts.push(h('div', { class: 'seg' }, kinds.map(([k, l]) => h('button', {
        class: 'opt' + (f.kind === k ? ' on' : ''), type: 'button',
        onclick: () => {
          f.kind = k;
          if (!f.label || ['ChatGPT', 'OpenCode'].includes(f.label)) { f.label = { codex: 'ChatGPT', opencode: 'OpenCode' }[k] || ''; labelInp.value = f.label; }
          render();
        },
      }, l))));
    }
    if (isNew && f.kind === 'opencode') {
      parts.push(h('div', { class: 'help' }, 'ChatGPT (vía OpenCode), DeepSeek, OpenRouter, Groq, Gemini, Mistral, xAI, modelos gratis y locales (Ollama) se conectan como proveedores de OpenCode. Hay una sola cuenta «OpenCode» con todos ellos.'));
      fill(body, ...parts);
      return;
    }
    parts.push(h('div', { class: 'field' }, h('label', null, 'Nombre'), labelInp));
    parts.push(h('div', { class: 'field' }, h('label', null, 'Color'), h('div', { class: 'colors' }, COLORS.map((c) =>
      h('button', { class: 'swatch' + (f.color === c ? ' on' : ''), type: 'button', vars: { '--c': c }, onclick: () => { f.color = c; render(); } })))));
    if (f.kind !== 'opencode') parts.push(h('div', { class: 'field' }, h('label', null, 'Correo (opcional, solo para reconocerla)'), emailInp));
    if (isNew && f.kind === 'codex') {
      parts.push(h('div', { class: 'help' }, 'Codex de OpenAI con tu cuenta ChatGPT (Plus, Pro o Team). Cada cuenta usa su propia carpeta CODEX_HOME, así que puedes añadir varias. Al guardar se abre una terminal para iniciar sesión.'));
      if (!S.hasCodex || !S.hasAdapter) {
        parts.push(h('div', { class: 'hstack' }, h('span', { class: 'help warn' }, !S.hasCodex ? 'Falta el CLI de Codex.' : 'Falta el adaptador codex-acp.'),
          h('button', { class: 'btn small', onclick: () => terminal({ what: 'install_codex' }, 'Sigue la instalación en la terminal') }, ic('download'), 'Instalar en una terminal')));
      }
    } else if (isNew) {
      parts.push(h('div', { class: 'field' }, h('label', null, 'Cómo se conecta'), h('div', { class: 'seg' },
        [['token', 'Token (recomendado)'], ['folder', 'Carpeta propia'], ['login', 'Login de ~/.claude']].map(([k, l]) =>
          h('button', { class: 'opt' + (f.method === k ? ' on' : ''), type: 'button', onclick: () => { f.method = k; render(); } }, l)))));
      if (f.method === 'token') {
        parts.push(h('div', { class: 'help' }, 'Ejecuta ', h('code', null, 'claude setup-token'), ', inicia sesión en el navegador con la cuenta que quieres añadir y pega aquí el token. Dura un año: no tendrás que volver a iniciar sesión.'));
        parts.push(h('div', { class: 'hstack' }, h('button', { class: 'btn small', onclick: () => terminal({ what: 'setup_token' }, 'Copia el token que aparece en la terminal') }, ic('terminal'), 'Abrir terminal con claude setup-token')));
        parts.push(tokenInp);
      } else if (f.method === 'folder') {
        parts.push(dirInp, h('div', { class: 'help' }, 'Carpeta propia (CLAUDE_CONFIG_DIR) con su historial. Inicia sesión una vez con ', h('code', null, 'CLAUDE_CONFIG_DIR=<carpeta> claude auth login'), '.'));
      } else {
        parts.push(h('div', { class: 'help' }, 'Usa la sesión iniciada actualmente en ~/.claude.'));
      }
    } else {
      const desc = { token: 'token de larga duración', carpeta: `carpeta ${a.configDir || ''}`, codex: `Codex · CODEX_HOME ${a.configDir || ''}`, opencode: 'OpenCode (proveedores en el enchufe)' }[a.auth] || 'login de ~/.claude';
      parts.push(h('div', { class: 'help' }, `Autenticación: ${desc}`));
      if (f.kind === 'codex') parts.push(h('div', null, h('button', { class: 'btn small', onclick: () => terminal({ what: 'codex_login', id: a.id }, 'Inicia sesión con tu cuenta ChatGPT en la terminal') }, ic('key'), 'Iniciar sesión con ChatGPT')));
      else if (f.kind === 'claude') parts.push(tokenInp);
    }
    fill(body, ...parts);
  };
  render();
  const save = async () => {
    if (isNew && f.kind === 'opencode') {
      if (!S.accounts.some((x) => x.auth === 'opencode')) {
        await act('account_add', { kind: 'opencode', label: 'OpenCode', color: '#30b0c7', method: 'login' });
      }
      m.close();
      providersModal();
      return;
    }
    if (!f.label.trim()) { toast('Ponle un nombre a la cuenta', 'err'); return; }
    if (isNew) {
      const id = await act('account_add', { ...f });
      if (!id) return;
      m.close();
      if (f.kind === 'codex') terminal({ what: 'codex_login', id }, 'Inicia sesión con tu cuenta ChatGPT en la terminal');
      else verify(id);
    } else {
      const changed = await act('account_edit', { id: a.id, label: f.label, color: f.color, email: f.email, token: f.token });
      if (changed === undefined) return;
      m.close();
      if (changed === true && f.token) verify(a.id);
    }
    reloadAccounts();
  };
  const left = isNew ? null : [
    h('button', { class: 'btn small', onclick: () => verify(a.id) }, 'Verificar'),
    isAcpAcc(a) ? null : h('button', { class: 'btn small', onclick: () => { m.close(); loginModal(a); } }, ic('key'), 'Iniciar sesión'),
    a.isDefault || isAcpAcc(a) ? null : h('button', { class: 'btn small', onclick: async () => { await act('account_default', { id: a.id }, 'Ahora es la cuenta principal'); } }, '★ Principal'),
    h('button', { class: 'btn small danger', onclick: () => { m.close(); confirmModal('Quitar cuenta', `¿Quitar «${a.label}» de Orquesta? No se borran conversaciones; el token guardado por Orquesta sí.`, 'Quitar', () => act('account_delete', { id: a.id })); } }, 'Quitar'),
  ];
  const m = modal({ title: isNew ? 'Añadir cuenta' : 'Editar cuenta', width: 560, body, foot: footer(isNew ? 'Añadir' : 'Guardar', save, { left, onCancel: () => m.close() }) });
}

/**
 * Volver a iniciar sesión en una cuenta de Claude sin salir de Orquesta: el núcleo ejecuta
 * `claude auth login` (o `claude setup-token` si la cuenta usa token) en una terminal integrada.
 * Al terminar guarda el token, verifica la cuenta y avisa con el evento «login».
 */
async function loginModal(a) {
  const token = a.auth === 'token';
  const t = { id: null, el: h('div', { class: 'tview' }) };
  let link = null;
  const linkBox = h('div', { class: 'hstack login-link' });
  const status = h('div', { class: 'help' }, 'Iniciando…');
  const tokInp = h('input', { class: 'inp mono', type: 'password', placeholder: 'sk-ant-oat01-…' });
  const paste = !token ? null : h('div', { class: 'field' }, h('label', null, '¿No se guardó solo? Pega aquí el token que apareció'),
    h('div', { class: 'hstack' }, tokInp, h('button', { class: 'btn small', type: 'button', onclick: async () => {
      if (!tokInp.value.trim()) return;
      if (await act('account_token', { id: a.id, token: tokInp.value }, 'Token guardado')) { m.close(); verify(a.id); }
    } }, 'Guardar')));
  const renderLink = () => fill(linkBox, link ? [
    h('button', { class: 'btn small primary', type: 'button', onclick: () => window.open(link, '_blank') }, ic('globe'), 'Abrir la página de inicio de sesión'),
    h('button', { class: 'btn small', type: 'button', onclick: () => copy(link, 'Enlace copiado') }, ic('copy'), 'Copiar enlace')] : []);
  const body = h('div', { class: 'vstack' },
    h('div', { class: 'help' }, token
      ? 'Se ejecuta claude setup-token: inicia sesión en el navegador con la cuenta «' + a.label + '». Si te da un código, pégalo en la terminal. Al terminar, Orquesta guarda el token nuevo.'
      : 'Se ejecuta claude auth login para «' + a.label + '»' + (a.email ? ` (${a.email})` : '') + '. Inicia sesión en el navegador; si te da un código, pégalo en la terminal (Ctrl+Shift+V).'),
    linkBox,
    h('div', { class: 'login-term' }, t.el),
    status, paste);
  const dispose = () => {
    S.loginDone = null; S.loginTerms = null;
    try { t.ws?.close(); t.ro?.disconnect(); t.term?.dispose(); } catch {}
  };
  const m = modal({
    title: 'Iniciar sesión · ' + a.label, width: 760, body,
    foot: footer('Cerrar', () => m.close(), { cancel: null }),
    onClose: () => { if (t.id) rpc('term_kill', { id: t.id }).catch(() => {}); dispose(); },
  });
  const res = await act('account_login', { id: a.id, cols: 96, rows: 18 });
  if (!res) { m.close(); return; }
  Object.assign(t, { id: res.id, alive: true });
  link = res.link; renderLink();
  status.textContent = 'Esperando a que termines en el navegador…';
  S.loginTerms = async (owner) => {
    if (owner !== 'login:' + a.id) return;
    const list = await rpc('term_list', { owner }).catch(() => []);
    const x = list.find((y) => y.id === t.id);
    if (!x) return;
    t.alive = x.alive;
    if (x.link && x.link !== link) { link = x.link; renderLink(); }
    if (!x.alive) status.textContent = 'Comprobando la cuenta…';
  };
  S.loginDone = (ev) => {
    if (ev.account !== a.id) return;
    if (ev.ok) { toast(`«${a.label}» vuelve a tener sesión`); m.close(); reloadAccounts(); return; }
    status.className = 'help warn';
    status.textContent = 'No se pudo: ' + (ev.error || 'error') + '.';
    fill(linkBox, h('button', { class: 'btn small', type: 'button', onclick: () => { m.close(); loginModal(a); } }, ic('refresh'), 'Reintentar'));
  };
  attachTerm(t);
}

async function verify(id) {
  toast('Verificando la cuenta…');
  if (await act('verify', { id })) toast('Cuenta verificada');
}

function confirmModal(title, text, okLabel, onOk) {
  const m = modal({ title, body: h('div', null, text), foot: footer(okLabel, async () => { m.close(); await onOk(); }, { danger: true, onCancel: () => m.close() }) });
}

function deleteConvModal(it) {
  const acp = isAcpAcc(acc(it.account));
  let withKids = true, withForks = false;
  const forks = it.forks ?? S.history.find((x) => x.id === it.id)?.forks ?? 0;
  const body = h('div', { class: 'vstack' });
  const render = () => fill(body, 
    h('div', { class: 'strong' }, `«${it.name || it.title}»`),
    h('div', { class: acp ? 'help warn' : 'help' }, acp
      ? 'Se borra de forma definitiva con el propio agente (OpenCode/Codex): no se puede deshacer.'
      : 'Se mueve a la papelera del sistema: puedes recuperarla desde ahí.'),
    busyStatus(session(it.id)?.status) ? h('div', { class: 'help warn' }, 'Está trabajando: se detendrá.') : null,
    it.children ? toggleRow(`Eliminar también ${it.children === 1 ? 'la tarea' : `las ${it.children} tareas`} que creó`, withKids, (v) => { withKids = v; render(); }) : null,
    forks ? toggleRow(`Eliminar también ${forks === 1 ? 'su rama' : `sus ${forks} ramas`} (y las ramas de estas)`, withForks, (v) => { withForks = v; render(); },
      withForks ? 'Se borran todas las conversaciones que salieron de esta.'
        : `Las ramas se conservan (cada una tiene su propia copia del historial) y ${it.fork?.from ? `pasan a colgar de «${histTitle(it.fork.from) || it.fork.from_title}»` : 'quedan como conversaciones independientes'}.`) : null,
  );
  render();
  const m = modal({
    title: 'Eliminar conversación', body,
    foot: footer('Eliminar', async () => {
      m.close();
      const pane = S.panes.findIndex((p) => p.sid === it.id);
      if (await act('delete_conv', { id: it.id, withChildren: withKids, withBranches: withForks }, acp ? 'Conversación eliminada' : 'Conversación enviada a la papelera')) {
        S.history = S.history.filter((x) => x.id !== it.id);
        S.sessions = S.sessions.filter((x) => x.id !== it.id);
        if (S.current === it.id) { S.current = null; renderMain(); }
        // si se estaba viendo una tarea, se vuelve a la sesión que la creó
        if (it.parent && pane >= 0 && S.panes[pane] && !S.panes[pane].sid) { setActive(pane); select(it.parent); }
        refreshKids();
        scheduleSide();
        loadHistory();
      }
    }, { danger: true, onCancel: () => m.close() }),
  });
}

function providersModal() {
  const body = h('div', { class: 'vstack tight' });
  const render = () => {
    const models = S.ocModels;
    const free = models.filter((x) => x.endsWith('-free') || x.startsWith('opencode/')).length;
    const local = models.filter(isLocal);
    fill(body, 
      h('div', { class: 'help' }, 'Se abre una terminal con el inicio de sesión de opencode para ese proveedor (cuenta o API key). Al terminar, pulsa «Volver a leer modelos».'),
      h('div', null, PROVIDERS.map(([id, name, desc]) => {
        const on = models.some((x) => x.startsWith(id + '/'));
        return h('div', { class: 'prov' }, h('b', null, name, on ? h('span', { class: 'yes' }, '✓ conectado') : null),
          h('div', { class: 'help' }, desc),
          h('button', { class: 'btn small' + (on ? ' ghost' : ''), type: 'button', onclick: () => terminal({ what: 'provider', provider: id }, `Sigue los pasos en la terminal para conectar ${name}`) }, on ? 'Reconectar' : 'Conectar'));
      })),
      h('div', { class: 'lbl2' }, 'Sin cuenta'),
      h('div', { class: 'help' }, `Modelos gratis de OpenCode Zen: ${free} disponibles (opencode/…-free).`),
      h('div', { class: 'hstack' }, h('span', { class: 'help' }, `En este equipo: ${local.length ? local.join(', ') : 'ninguno'}`),
        h('button', { class: 'btn small', tip: 'Agrega a opencode los modelos de Ollama y los de un servidor de llama.cpp en marcha', onclick: async () => {
          const n = await act('ollama', {});
          if (n !== undefined) { toast(`${plural(n, 'modelo local', 'modelos locales')} en opencode`); loadHistory(true, 0); }
        } }, 'Detectar modelos locales')),
    );
  };
  render();
  const m = modal({
    title: 'Conectar proveedores (OpenCode)', width: 600, body,
    foot: [h('button', { class: 'btn', onclick: async () => { toast('Leyendo modelos de opencode…'); await rpc('history', { full: true, limit: 1 }).catch(() => {}); reloadAccounts(); setTimeout(render, 400); loadHistory(); } }, ic('refresh'), 'Volver a leer modelos'),
      h('button', { class: 'btn primary', onclick: () => m.close() }, 'Listo')],
  });
}

// ---------------------------------------------------------------- nueva sesión

function newSessionModal(accountId, cwd) {
  const def = S.accounts.find((a) => a.id === (accountId || S.defaultAccount)) || S.accounts.find((a) => !isAcpAcc(a)) || S.accounts[0];
  if (!def) { accountModal(); return; }
  const recentCwd = S.history.find((x) => x.cwd)?.cwd || S.home;
  const f = {
    account: def.id, cwd: cwd || recentCwd, listing: null, hidden: false, model: S.defaults.model, effort: S.defaults.effort,
    mode: S.defaults.permission_mode, autocompact: 'default', sudo: false, boss: false, name: '', prompt: '', creating: false,
    worktree: false,
  };
  const applyKind = () => {
    const a = acc(f.account);
    if (a?.auth === 'opencode') { if (!f.model.includes('/')) f.model = ''; if (!['build', 'plan'].includes(f.mode)) f.mode = 'build'; }
    else if (a?.auth === 'codex') { f.model = ''; f.mode = ''; }
    else { if (!MODELS.some(([k]) => k === f.model)) f.model = S.defaults.model; if (!MODES.some(([k]) => k === f.mode)) f.mode = S.defaults.permission_mode; }
  };
  applyKind();

  const accBox = h('div', { class: 'seg' });
  const renderAcc = () => fill(accBox, ...S.accounts.map((a) => {
    const u = a.usage || {};
    const use = u.fiveHour?.utilization != null ? `5h ${Math.round(u.fiveHour.utilization * 100)}% · sem ${Math.round((u.sevenDay?.utilization || 0) * 100)}%` : a.auth === 'opencode' ? 'gratis, locales y más' : a.auth === 'codex' ? 'ChatGPT' : '';
    return h('button', { class: 'opt' + (f.account === a.id ? ' on' : ''), type: 'button', vars: { '--c': a.color }, onclick: () => { f.account = a.id; applyKind(); renderAcc(); renderOpts(); } },
      h('span', { class: 'dot', vars: { '--c': a.color } }), a.label, use ? h('small', null, use) : null);
  }));

  // ---- carpeta
  const pathInp = h('input', { class: 'inp mono', value: f.cwd, spellcheck: false });
  pathInp.onkeydown = (e) => { if (e.key === 'Enter') { e.preventDefault(); browse(pathInp.value); } };
  const quick = h('div', { class: 'hstack' });
  const crumbs = h('div', { class: 'crumbs' });
  const dirs = h('div', { class: 'dirs' });
  const bfoot = h('div', { class: 'browser-foot' });
  const starBtn = h('button', { class: 'ib', type: 'button' }, ic('star'));
  const renderQuick = () => {
    const recents = [];
    for (const x of S.history) {
      if (x.cwd && !recents.includes(x.cwd) && !S.favorites.includes(x.cwd)) recents.push(x.cwd);
      if (recents.length >= 6) break;
    }
    fill(quick, 
      ...S.favorites.map((p) => h('button', { class: 'chip', type: 'button', tip: p, onclick: () => browse(p) }, '★ ', base(p))),
      ...recents.map((p) => h('button', { class: 'chip', type: 'button', tip: p, onclick: () => browse(p) }, base(p))),
    );
    const fav = S.favorites.includes(f.cwd);
    starBtn.classList.toggle('on', fav);
    starBtn.dataset.tip = fav ? 'Quitar de favoritos' : 'Añadir a favoritos';
  };
  starBtn.onclick = async () => {
    const favs = await act('favorite', { path: f.cwd });
    if (favs) { S.favorites = favs; renderQuick(); }
  };
  let newDir = null, cloneUrl = null;
  const renderBrowser = () => {
    const l = f.listing;
    fill(crumbs);
    if (l) {
      const parts = l.path.split('/').filter(Boolean);
      crumbs.append(h('button', { type: 'button', onclick: () => browse('/') }, '/'));
      parts.forEach((p, i) => {
        if (i) crumbs.append(h('span', { class: 'sep' }, '/'));
        crumbs.append(h('button', { type: 'button', onclick: () => browse('/' + parts.slice(0, i + 1).join('/')) }, p));
      });
    }
    fill(dirs, 
      ...(l?.dirs || []).map((d) => h('div', { class: 'dir', onclick: () => browse(d.path), ondblclick: () => browse(d.path) }, ic('folder'), h('span', { class: 'ellipsis' }, d.name), d.git ? h('span', { class: 'git' }, 'git') : null)),
      l && !l.dirs.length ? h('div', { class: 'empty' }, '(sin subcarpetas)') : null,
    );
    const ndInp = newDir != null ? h('input', { class: 'inp mini', placeholder: 'nombre', value: newDir, oninput: (e) => { newDir = e.target.value; } }) : null;
    const clInp = cloneUrl != null ? h('input', { class: 'inp mono mini wide', placeholder: 'https://github.com/usuario/repo', value: cloneUrl, oninput: (e) => { cloneUrl = e.target.value; } }) : null;
    const mk = async () => {
      const p = await act('mkdir', { parent: f.cwd, name: newDir || '' });
      if (p) { newDir = null; browse(p); }
    };
    const cl = async () => {
      const url = cloneUrl || '';
      cloneUrl = null;
      renderBrowser();
      toast('Clonando…');
      const p = await act('clone', { url, parent: f.cwd }, 'Repositorio clonado');
      if (p) browse(p);
    };
    if (ndInp) ndInp.onkeydown = (e) => { if (e.key === 'Enter') { e.preventDefault(); mk(); } else if (e.key === 'Escape') { e.stopPropagation(); newDir = null; renderBrowser(); } };
    if (clInp) clInp.onkeydown = (e) => { if (e.key === 'Enter') { e.preventDefault(); cl(); } else if (e.key === 'Escape') { e.stopPropagation(); cloneUrl = null; renderBrowser(); } };
    fill(bfoot, 
      l?.git ? h('span', { class: 'help git-yes' }, ic('git'), ' repo git') : null,
      h('div', { class: 'grow' }),
      h('label', { class: 'help check-lbl' }, h('input', { type: 'checkbox', checked: f.hidden, onchange: (e) => { f.hidden = e.target.checked; browse(f.cwd); } }), 'ocultas'),
      ndInp ? [ndInp, h('button', { class: 'btn small primary', onclick: mk }, 'Crear')] : h('button', { class: 'btn small', onclick: () => { newDir = ''; cloneUrl = null; renderBrowser(); setTimeout(() => bfoot.querySelector('input.inp')?.focus(), 0); } }, ic('folderPlus'), 'Nueva carpeta'),
      clInp ? [clInp, h('button', { class: 'btn small primary', onclick: cl }, 'Clonar')] : h('button', { class: 'btn small', onclick: () => { cloneUrl = ''; newDir = null; renderBrowser(); setTimeout(() => bfoot.querySelector('input.inp')?.focus(), 0); } }, ic('download'), 'Clonar…'),
    );
  };
  const browse = async (p) => {
    try {
      f.listing = await rpc('ls', { path: p, hidden: f.hidden });
      f.cwd = f.listing.path;
      pathInp.value = f.cwd;
      dirs.scrollTop = 0;
    } catch (e) {
      toast(e.message, 'err');
    }
    renderBrowser();
    renderQuick();
    renderOpts();
  };
  const pickNative = async () => {
    const p = await window.orq?.pickFolder?.(f.cwd);
    if (p) browse(p);
  };

  // ---- opciones
  const optsBox = h('div', { class: 'vstack' });
  const togglesBox = h('div', { class: 'toggles' });
  const renderOpts = () => {
    const a = acc(f.account);
    const parts = [];
    if (a?.auth === 'codex') {
      parts.push(h('div', { class: 'help' }, 'Codex usa el modelo y el modo de su configuración; podrás cambiarlos desde la barra de la sesión una vez abierta.'));
    } else if (a?.auth === 'opencode') {
      const list = [['', 'Por defecto de opencode'], ...S.ocModels.map((x) => [x, x, x.endsWith('-free') ? 'gratis' : isLocal(x) ? 'local' : ''])];
      parts.push(h('div', { class: 'grid2' },
        h('div', { class: 'field' }, h('label', null, 'Modelo'), selectBtn(list, f.model, (v) => { f.model = v; renderOpts(); }, 'sparkle')),
        h('div', { class: 'field' }, h('label', null, 'Modo'), dropdown([['build', 'Build (ejecuta)'], ['plan', 'Plan (solo planifica)']], f.mode, (v) => { f.mode = v; renderOpts(); }, { icon: 'shield' }))));
      parts.push(h('div', { class: 'help' }, 'Modelos gratis (opencode/*-free), locales (ollama/…, llamacpp/…) y los de proveedores conectados con el enchufe.'));
    } else {
      parts.push(h('div', { class: 'grid2' },
        h('div', { class: 'field' }, h('label', null, 'Modelo'), dropdown(MODELS, f.model, (v) => { f.model = v; renderOpts(); }, { icon: 'sparkle' })),
        h('div', { class: 'field' }, h('label', null, 'Esfuerzo'), dropdown(EFFORTS, f.effort, (v) => { f.effort = v; renderOpts(); }, { icon: 'zap' })),
        h('div', { class: 'field' }, h('label', null, 'Permisos'), dropdown(MODES, f.mode, (v) => { f.mode = v; renderOpts(); }, { icon: 'shield' })),
        h('div', { class: 'field' }, h('label', null, 'Contexto'), dropdown(COMPACT, f.autocompact, (v) => { f.autocompact = v; renderOpts(); }, { icon: 'layers' }))));
    }
    fill(togglesBox,
      toggleRow('Permitir sudo', f.sudo, (v) => { f.sudo = v; renderOpts(); }, S.sudo ? 'sudo ya está desbloqueado' : 'Te pedirá la contraseña cuando haga falta'),
      toggleRow('Jefe', f.boss, (v) => { f.boss = v; renderOpts(); }, 'Puede crear y dirigir sesiones en otras cuentas'),
      f.listing?.git || f.listing?.inRepo
        ? h('div', null,
          toggleRow('Aislar en un worktree', f.worktree, (v) => { f.worktree = v; renderOpts(); }, 'Rama y carpeta propias: no choca con otras sesiones en el mismo repo'),
          f.worktree ? h('div', { class: 'ns-prep' }, h('button', { class: 'linkbtn', type: 'button', onclick: () => setupModal(f.cwd) }, 'Preparar: copiar .env, instalar dependencias…')) : null)
        : null);
    fill(optsBox, ...parts);
  };
  const nameInp = h('input', { class: 'inp', placeholder: 'Opcional', oninput: () => { f.name = nameInp.value; } });
  const promptInp = h('textarea', { class: 'inp', rows: 4, placeholder: '¿Qué quieres que haga? Puedes dejarlo vacío y escribirlo después.', oninput: () => { f.prompt = promptInp.value; } });

  const create = async () => {
    if (f.creating) return;
    f.creating = true;
    okBtn.disabled = true;
    try {
      const id = await rpc('create', {
        account: f.account, cwd: f.cwd, model: f.model, effort: f.effort, permission_mode: f.mode,
        autocompact: f.autocompact, sudo: f.sudo, boss: f.boss, name: f.name, worktree: f.worktree,
      });
      m.close();
      await select(id);
      if (f.prompt.trim()) await act('send', { sid: id, text: f.prompt });
    } catch (e) {
      toast(e.message, 'err');
      f.creating = false;
      okBtn.disabled = false;
    }
  };
  const okBtn = h('button', { class: 'btn primary', type: 'button', onclick: create }, 'Crear sesión');
  const body = h('div', { class: 'ns' },
    h('div', { class: 'field full' }, h('label', null, 'Cuenta'), accBox),
    h('div', { class: 'ns-col' },
      h('div', { class: 'field ns-grow ns-prompt' }, h('label', null, 'Instrucción'), promptInp, micButton(promptInp)),
      h('div', { class: 'field' }, h('label', null, 'Nombre'), nameInp)),
    h('div', { class: 'ns-col' },
      h('div', { class: 'field ns-grow' }, h('label', null, 'Carpeta o repositorio'),
        h('div', { class: 'hstack nowrap' }, pathInp, starBtn, h('button', { class: 'btn', type: 'button', tip: 'Elegir con el diálogo del sistema', onclick: pickNative }, ic('folderOpen'), 'Elegir…')),
        quick,
        h('div', { class: 'browser' }, crumbs, dirs, bfoot))),
    h('div', { class: 'full' }, optsBox),
    h('div', { class: 'full' }, togglesBox));
  const m = modal({ title: 'Nueva sesión', width: 920, body, foot: [h('span', { class: 'help left' }, kbds('Ctrl Enter'), 'crea la sesión'), h('button', { class: 'btn ghost', type: 'button', onclick: () => m.close() }, 'Cancelar'), okBtn] });
  m.el.addEventListener('keydown', (e) => { if (e.key === 'Enter' && e.ctrlKey) { e.preventDefault(); create(); } });
  renderAcc();
  renderOpts();
  renderQuick();
  browse(f.cwd);
  setTimeout(() => promptInp.focus(), 40);
}

/** Selector para listas largas (modelos de OpenCode) con filtro. */
function selectBtn(list, value, onPick, icon) {
  const b = h('button', { class: 'select', type: 'button' }, icon ? ic(icon) : null, h('span', null, labelOf(list, value) || '—'), ic('chevD'));
  b.onclick = () => popMenu(b, list.map(([k, l, d]) => ({ label: l, desc: d, check: k === value, run: () => onPick(k) })), { width: b.offsetWidth });
  return b;
}

// ================================================================ arranque

function setupSide() {
  $('#new-btn').append(ic('plus'), 'Nueva sesión', kbds('Ctrl N'));
  $('#new-btn').onclick = () => newSessionModal();
  $('.search-ic').append(ic('search'));
  const search = $('#search');
  search.addEventListener('input', () => {
    S.query = search.value;
    loadHistory(false, 220);
    clearTimeout(search._t);
    search._t = setTimeout(() => searchContent(S.query), 450);
  });
  search.addEventListener('keydown', (e) => { if (e.key === 'Escape') { search.value = ''; S.query = ''; loadHistory(false, 0); search.blur(); } });
  const w = store.get('sideW', 300);
  document.documentElement.style.setProperty('--side-w', w + 'px');
  document.documentElement.style.setProperty('--panel-w', store.get('panelW', PANEL_W) + 'px');
  const grip = $('#side-resize');
  grip.addEventListener('mousedown', (e) => {
    e.preventDefault();
    grip.classList.add('drag');
    const move = (ev) => {
      const nw = Math.min(520, Math.max(240, ev.clientX));
      document.documentElement.style.setProperty('--side-w', nw + 'px');
    };
    const up = (ev) => {
      grip.classList.remove('drag');
      removeEventListener('mousemove', move);
      removeEventListener('mouseup', up);
      store.set('sideW', Math.min(520, Math.max(240, ev.clientX)));
    };
    addEventListener('mousemove', move);
    addEventListener('mouseup', up);
  });
}

document.addEventListener('keydown', (e) => {
  if (e.key === 'Escape') {
    if (pop) { closePop(); e.preventDefault(); return; }
    if (modals.length) { modals[modals.length - 1](); e.preventDefault(); return; }
  }
  const inTerm = !!e.target.closest?.('.xterm');
  if (e.altKey && !e.ctrlKey && !inTerm && S.panes.length > 1 && (e.key === 'ArrowLeft' || e.key === 'ArrowRight')) {
    e.preventDefault();
    setActive(e.key === 'ArrowLeft' ? 0 : 1);
    (S.view?.ta || S.panes[S.active].el.querySelector('button'))?.focus();
    return;
  }
  if (e.ctrlKey && e.shiftKey && !e.altKey && !inTerm && e.key.toLowerCase() === 's' && S.current && !modals.length) {
    e.preventDefault();
    captureScreen();
    return;
  }
  if (e.ctrlKey && !e.shiftKey && !e.altKey) {
    const k = e.key.toLowerCase();
    if (k === 't') { e.preventDefault(); if (S.current) toggleTerm(); return; }
    if (k === 'm' && !inTerm) {
      e.preventDefault();
      if (e.repeat) return;
      const t = S.dict?.ta || (document.activeElement?._dictate ? document.activeElement : modals.length ? null : S.view?.ta);
      if (!t) return;
      if (!S.dict) S.dictKey = performance.now();
      t._dictate();
      return;
    }
    if (inTerm) return; // el resto de atajos con Ctrl son de la shell (Ctrl+D, Ctrl+P, Ctrl+K…)
    if (k === 'd') { e.preventDefault(); toggleSplit(); }
    else if (k === 'n') { e.preventDefault(); if (!modals.length) newSessionModal(); }
    else if (k === 'k') { e.preventDefault(); $('#search').focus(); $('#search').select(); }
    else if (k === 'p') { e.preventDefault(); if (!modals.length) palette(); }
    else if (k === 'j') { e.preventDefault(); nextAttention(); }
    else if (k === 'g') { e.preventDefault(); if (S.current) toggleSide('git'); }
    else if (k === 'e') { e.preventDefault(); if (S.current) toggleSide('files'); }
    else if (k === 'b') { e.preventDefault(); if (S.current) toggleSide('preview'); }
    else if (k === 'f') { e.preventDefault(); if (S.current) openFind(); }
    else if (/^[1-9]$/.test(k)) {
      const ids = new Set(S.sessions.map((s) => s.id));
      const roots = S.sessions.filter((s) => pass(s.opts.account) && !(s.opts.parent && ids.has(s.opts.parent)));
      const s = roots[+k - 1];
      if (s) { e.preventDefault(); select(s.id); }
    }
  }
});

// Ctrl+M mantenido: dicta mientras se pulsa. Una pulsación corta lo deja encendido.
document.addEventListener('keyup', (e) => {
  if (!S.dictKey || !(e.key.toLowerCase() === 'm' || e.key === 'Control')) return;
  const held = performance.now() - S.dictKey > 700;
  S.dictKey = 0;
  if (held) S.dict?.finish();
});
document.addEventListener('keydown', (e) => {
  const d = S.dict;
  if (!d || pop || !(e.target === d.ta || e.target === document.body || d.bar.contains(e.target))) return;
  if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); d.cancel(); }
  else if (e.key === 'Enter' && !e.shiftKey && !e.ctrlKey) { e.preventDefault(); e.stopPropagation(); d.finish(true); }
}, true);

// Pegar una imagen con el foco fuera del compositor (p. ej. tras hacer clic en el chat): va al mensaje.
document.addEventListener('paste', (e) => {
  const t = e.target;
  if (t.closest?.('.xterm') || t.closest?.('.modal') || /^(INPUT|TEXTAREA)$/.test(t.tagName) || t.isContentEditable) return;
  if (pasteImages(e)) { e.preventDefault(); S.view?.ta?.focus(); }
});

function nextAttention() {
  const list = attentionList();
  if (!list.length) { toast('Nada pendiente: todas tus sesiones están al día'); return; }
  const i = list.findIndex(({ s }) => s.id === S.current);
  select(list[(i + 1) % list.length].s.id);
}

function viewImage(src) {
  const m = modal({ title: 'Imagen', width: 1100, body: h('img', { src, alt: '', class: 'img-full' }) });
  return m;
}

/** Paleta (Ctrl+P): saltar a cualquier sesión, conversación o acción escribiendo. */
function palette() {
  closePop();
  const inp = h('input', { class: 'pal-inp', placeholder: 'Ir a una sesión, conversación o acción…', autofocus: true, spellcheck: false });
  const list = h('div', { class: 'pal-list' });
  const cur = session(S.current);
  const actions = [
    { label: 'Nueva sesión', icon: 'plus', desc: 'Ctrl N', run: () => newSessionModal() },
    cur ? { label: 'Archivos del proyecto', icon: 'folder', desc: 'Ctrl E', run: () => toggleSide('files', true) } : null,
    cur ? { label: 'Panel de cambios (git)', icon: 'git', desc: 'Ctrl G', run: () => toggleSide('git', true) } : null,
    cur ? { label: 'Puntos de restauración', icon: 'history', run: () => toggleSide('ckpt', true) } : null,
    cur ? { label: 'Ramas y marcadores de esta conversación', icon: 'branch', run: () => toggleSide('branches', true) } : null,
    cur && !isAcpAcc(acc(cur.opts.account)) ? { label: 'Respaldar aquí (marcador en el último mensaje)', icon: 'bookmark', run: () => markModal(cur.id) } : null,
    cur ? { label: 'Vista previa web', icon: 'globe', desc: 'Ctrl B', run: () => toggleSide('preview', true) } : null,
    cur ? { label: 'Terminal integrada', icon: 'terminal', desc: 'Ctrl T', run: () => toggleTerm(true) } : null,
    { label: S.panes.length > 1 ? 'Unir la vista (un solo panel)' : 'Dividir la vista en dos', icon: 'columns', desc: 'Ctrl D', run: () => toggleSplit() },
    cur ? { label: 'Abrir terminal en la carpeta de la sesión', icon: 'terminal', run: () => act('open_in', { what: 'terminal', cwd: cur.opts.cwd }) } : null,
    cur ? { label: 'Abrir la carpeta en el editor', icon: 'pencil', run: () => act('open_in', { what: 'editor', cwd: cur.opts.cwd }) } : null,
    cur ? { label: (cur.opts.boss ? 'Desactivar' : 'Activar') + ' modo jefe', icon: 'crown', run: () => setting({ boss: !cur.opts.boss }) } : null,
    { label: 'Siguiente sesión que te necesita', icon: 'bell', desc: 'Ctrl J', run: nextAttention },
    { label: 'Actualizar el uso de las cuentas', icon: 'refresh', run: () => refreshUsage() },
    { label: S.sudo ? 'Bloquear sudo' : 'Desbloquear sudo', icon: S.sudo ? 'lock' : 'unlock', run: () => (S.sudo ? act('sudo_lock', {}, 'sudo bloqueado') : sudoModal()) },
    { label: 'Añadir cuenta', icon: 'plus', run: () => accountModal() },
    { label: 'Conectar proveedores (OpenCode)', icon: 'plug', run: providersModal },
    { label: 'Ajustes', icon: 'sliders', run: settingsModal },
    ...THEMES.map(([k, l, icon]) => ({ label: 'Tema: ' + l.toLowerCase(), icon, desc: themePref === k ? 'actual' : '', run: () => setTheme(k) })),
    { label: 'Mensajes (correo y WhatsApp)', icon: 'mail', run: inboxModal },
    { label: 'Diagnóstico: comprobar que todo funcione', icon: 'activity', run: diagModal },
    { label: 'Servidores MCP', icon: 'plug', run: mcpModal },
    { label: 'Prompts guardados', icon: 'bookmark', run: promptsModal },
    { label: 'Tareas programadas', icon: 'clock', run: schedulesModal },
    { label: 'Nueva tarea programada', icon: 'plus', run: () => scheduleEditor() },
    { label: 'Cerrar la ventana (sesiones en segundo plano)', icon: 'x', run: () => window.orq?.hide?.() },
    { label: 'Salir de Orquesta (detiene todas las sesiones)', icon: 'logout', danger: true, run: quitAll },
  ].filter(Boolean).map((a) => ({ ...a, kind: 'Acciones' }));
  const all = () => [
    ...S.sessions.map((s) => ({ kind: 'Abiertas', label: sessTitle(s), desc: `${accLabel(s.opts.account)} · ${base(s.opts.cwd)}`, dot: accColor(s.opts.account), run: () => select(s.id), alt: () => openInOtherPane(s.id) })),
    ...actions,
    ...S.history.filter((x) => !session(x.id)).map((x) => ({ kind: 'Historial', label: x.name || x.title, desc: `${base(x.cwd)} · ${ago(x.mtime)}`, dot: accColor(x.account), run: () => select(x.id), alt: () => openInOtherPane(x.id) })),
  ];
  let sel = 0, shown = [];
  const render = () => {
    const q = inp.value.trim();
    shown = all().map((it) => [it, q ? fuzzy(`${it.label} ${it.desc || ''}`, q) : 1]).filter(([, s]) => s >= 0)
      .sort((a, b) => (q ? b[1] - a[1] : 0)).slice(0, 60).map(([it]) => it);
    sel = Math.min(sel, Math.max(0, shown.length - 1));
    let kind = null;
    const rows = [];
    shown.forEach((it, i) => {
      if (!q && it.kind !== kind) { kind = it.kind; rows.push(h('div', { class: 'pal-kind' }, kind)); }
      rows.push(h('div', { class: 'pal-item' + (i === sel ? ' on' : '') + (it.danger ? ' danger' : ''), onmousemove: () => { if (sel !== i) { sel = i; render(); } }, onclick: () => go(it) },
        it.dot ? h('span', { class: 'dot', vars: { '--c': it.dot } }) : it.icon ? ic(it.icon) : null,
        h('span', { class: 'ellipsis' }, it.label), it.desc ? (/^Ctrl /.test(it.desc) ? kbds(it.desc) : h('span', { class: 'pal-desc ellipsis' }, it.desc)) : null));
    });
    if (!shown.length) rows.push(h('div', { class: 'empty' }, 'Sin resultados'));
    fill(list, ...rows);
    list.querySelector('.pal-item.on')?.scrollIntoView({ block: 'nearest' });
  };
  const go = (it, other) => { m.close(); (other && it.alt ? it.alt : it.run)(); };
  inp.addEventListener('input', () => { sel = 0; render(); });
  inp.addEventListener('keydown', (e) => {
    if (e.key === 'ArrowDown') { e.preventDefault(); sel = Math.min(shown.length - 1, sel + 1); render(); }
    else if (e.key === 'ArrowUp') { e.preventDefault(); sel = Math.max(0, sel - 1); render(); }
    else if (e.key === 'Enter') { e.preventDefault(); if (shown[sel]) go(shown[sel], e.ctrlKey); }
  });
  const m = modal({ title: 'Ir a…', width: 640, body: [inp, list],
    foot: [h('span', null, kbds('↑ ↓'), 'moverse'), h('span', null, kbds('Enter'), 'abrir'), h('span', null, kbds('Ctrl Enter'), 'en el otro panel')] });
  m.el.classList.add('palette');
  render();
}

async function quitAll() {
  const busy = S.sessions.filter((s) => busyStatus(s.status)).length;
  const bridge = S.service && S.remote?.enabled ? ' Puente tampoco podrá usarla hasta que vuelvas a abrirla.' : '';
  const doIt = async () => { await rpc('quit').catch(() => {}); window.orq?.quit?.(); };
  if (busy) confirmModal('Salir de Orquesta', `Hay ${plural(busy, 'sesión trabajando', 'sesiones trabajando')}: se detendrán. Las conversaciones se conservan.${bridge}`, 'Salir', doIt);
  else if (bridge) confirmModal('Salir de Orquesta', bridge.trim(), 'Salir', doIt);
  else doIt();
}

// Botones «Copiar» de los bloques de código.
document.addEventListener('click', (e) => {
  const b = e.target.closest?.('.code-copy');
  if (!b) return;
  const code = b.parentElement.querySelector('pre')?.innerText || '';
  copy(code, 'Código copiado');
  b.textContent = 'Copiado';
  setTimeout(() => { b.textContent = 'Copiar'; }, 1200);
});

// Cerrar con sesiones trabajando: la ventana (Electron) pregunta.
// Cierre de la ventana (lo pregunta Electron): cuántas sesiones hay y qué prefiere el usuario.
window.__orqCloseInfo = () => ({
  live: S.sessions.filter((s) => s.running).length,
  busy: S.sessions.filter((s) => busyStatus(s.status)).length,
  mode: S.closeMode,
  service: !!S.service,
});
window.__orqStopAll = () => Promise.all(S.sessions.filter((s) => s.running).map((s) => rpc('close', { sid: s.id }).catch(() => {}))).then(() => true);
window.__orqSetCloseMode = (m) => { S.closeMode = m; store.set('closeMode', m); };

window.orq?.onOpenSession?.((sid) => select(sid));

// La hora relativa del historial y los reinicios de uso se refrescan cada minuto.
setInterval(scheduleSide, 60_000);

setupSide();
layoutPanes();
renderMain();
connect();

// Ganchos de depuración (consola de desarrollo / pruebas automáticas).
window.__orq = { S, select, newSessionModal, accountModal, settingsModal, providersModal, sudoModal, inboxModal, diagModal, rpc, toast };
