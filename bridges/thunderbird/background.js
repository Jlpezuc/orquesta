/* Puente de correo de Orquesta. Habla con `orquesta` por mensajería nativa: {id, op, args} → {id, ok | error}.
   No guarda nada ni accede a la red; Orquesta decide qué se envía (su bandeja de salida). */
"use strict";

const HOST = "orquesta_correo";
const PROTOCOL = 1;
const MAX_TEXT = 60000;

const clip = (s, n) => (s && s.length > n ? s.slice(0, n) + "\n[… recortado]" : s || "");
const address = s => {
  const m = /<([^<>]+)>\s*$/.exec(s || "");
  return (m ? m[1] : s || "").trim().toLowerCase();
};

async function mine() {
  const set = new Set();
  for (const a of await messenger.accounts.list(false)) for (const i of a.identities) set.add(i.email.toLowerCase());
  return set;
}

async function accountList() {
  const all = await messenger.accounts.list(false);
  return all.filter(a => a.identities.length || !["none", "local", "nntp", "rss"].includes(a.type));
}

function header(m) {
  return {
    id: m.id,
    mid: m.headerMessageId,
    account: m.folder?.accountId,
    folder: m.folder?.path,
    folderUse: m.folder?.specialUse || [],
    from: m.author,
    to: m.recipients,
    cc: m.ccList,
    subject: m.subject,
    date: +new Date(m.date),
    read: m.read,
    flagged: m.flagged,
    junk: m.junk,
  };
}

/** Todas las páginas de una búsqueda, o lo que dé tiempo hasta `deadline`. */
async function collect(q, deadline) {
  const late = Symbol("tarde");
  const race = p => Promise.race([p, new Promise(r => setTimeout(r, Math.max(0, deadline - Date.now()), late))]);
  const id = await messenger.messages.query({ ...q, returnMessageListId: true, messagesPerPage: 100 });
  const messages = [];
  while (true) {
    const page = await race(messenger.messages.continueList(id));
    if (page === late) {
      messenger.messages.abortList(id).catch(() => {});
      return { messages, whole: false };
    }
    messages.push(...page.messages);
    if (!page.id) return { messages, whole: true };
  }
}

function tidy(list, box) {
  const seen = new Set();
  return list
    .filter(m => box !== "all" || !(m.folder?.specialUse || []).some(u => ["trash", "junk"].includes(u)))
    .filter(m => !seen.has(m.headerMessageId) && seen.add(m.headerMessageId))
    .sort((a, b) => new Date(b.date) - new Date(a.date));
}

/** Busca un mensaje por su Message-ID (el id numérico cambia cada vez que se abre Thunderbird). */
async function find({ mid, account }) {
  if (!mid) throw new Error("falta el mensaje");
  const q = { headerMessageId: mid };
  if (account) q.accountId = account;
  const l = await messenger.messages.query(q);
  if (l.id) messenger.messages.abortList(l.id).catch(() => {});
  if (!l.messages.length) throw new Error("ese correo ya no está en Thunderbird");
  return l.messages.find(m => (m.folder?.specialUse || []).includes("inbox")) || l.messages[0];
}

async function textOf(id) {
  const parts = await messenger.messages.listInlineTextParts(id);
  const plain = parts.filter(p => p.contentType === "text/plain" && p.content.trim());
  if (plain.length) return plain.map(p => p.content).join("\n");
  const out = [];
  for (const p of parts) out.push(p.contentType === "text/html" ? await messenger.messengerUtilities.convertToPlainText(p.content) : p.content);
  return out.join("\n");
}

async function recipients(m, all) {
  const me = await mine();
  const full = await messenger.messages.getFull(m.id, { decodeContent: false }).catch(() => ({ headers: {} }));
  const replyTo = full.headers?.["reply-to"] || [];
  let to = replyTo.length ? replyTo : [m.author];
  // responder a un mensaje propio: sigue la conversación con los mismos destinatarios
  if (me.has(address(m.author)) && m.recipients.length) to = m.recipients;
  if (!all) return { to, cc: [], from: m.author, replyTo };
  const seen = new Set(to.map(address));
  const keep = l => l.filter(x => !me.has(address(x)) && !seen.has(address(x)) && seen.add(address(x)));
  return { to: [...to, ...keep(m.recipients)], cc: keep(m.ccList), from: m.author, replyTo };
}

function withText(details, text) {
  if (details.isPlainText) return { plainTextBody: text + "\n\n" + (details.plainTextBody || "") };
  const doc = new DOMParser().parseFromString(details.body || "<html><body></body></html>", "text/html");
  const box = doc.createElement("div");
  for (const line of text.split("\n")) {
    const p = doc.createElement("div");
    if (line) p.textContent = line;
    else p.appendChild(doc.createElement("br"));
    box.appendChild(p);
  }
  box.appendChild(doc.createElement("br"));
  doc.body.insertBefore(box, doc.body.firstChild);
  return { body: "<!DOCTYPE html>" + doc.documentElement.outerHTML };
}

/** Envía (o guarda como borrador) una ventana de redacción y la cierra pase lo que pase. */
async function finish(tab, draft, change) {
  const close = async () => {
    await messenger.compose.setComposeDetails(tab.id, { isModified: false }).catch(() => {});
    await messenger.tabs.remove(tab.id).catch(() => {});
  };
  try {
    if (change) await messenger.compose.setComposeDetails(tab.id, await change());
    if (draft) {
      await messenger.compose.saveMessage(tab.id, { mode: "draft" });
      await close();
      return { mode: "draft" };
    }
    const r = await messenger.compose.sendMessage(tab.id, { mode: "sendNow" });
    return { mode: r.mode, mid: r.headerMessageId };
  } catch (e) {
    await close();
    throw e;
  }
}

const ops = {
  async status() {
    const list = await accountList();
    const { version, name } = await messenger.runtime.getBrowserInfo();
    return {
      protocol: PROTOCOL,
      extension: messenger.runtime.getManifest().version,
      app: `${name} ${version}`,
      accounts: list.map(a => ({ id: a.id, name: a.name, type: a.type, identities: a.identities.map(i => ({ id: i.id, email: i.email, name: i.name })) })),
    };
  },

  async unread() {
    const out = [];
    for (const a of await accountList()) {
      let unread = 0, total = 0;
      for (const f of await messenger.folders.query({ accountId: a.id, specialUse: ["inbox"] })) {
        const i = await messenger.folders.getFolderInfo(f.id);
        unread += i.unreadMessageCount || 0;
        total += i.totalMessageCount || 0;
      }
      out.push({ account: a.id, name: a.name, unread, total });
    }
    return out;
  },

  async list({ account, box = "inbox", unread, from, to, subject, text, since, until, flagged, limit = 30 }) {
    const accounts = account ? [account] : (await accountList()).map(a => a.id);
    const bases = [];
    for (const accountId of accounts) {
      const q = { accountId };
      if (box !== "all") {
        const f = await messenger.folders.query({ accountId, specialUse: [box] });
        if (!f.length) continue;
        q.folderId = f.map(x => x.id);
      }
      if (typeof unread === "boolean") q.unread = unread;
      if (flagged) q.flagged = true;
      if (from) q.author = from;
      if (to) q.recipients = to;
      if (subject) q.subject = subject;
      if (until) q.toDate = new Date(until);
      bases.push(q);
    }
    // Un buzón puede tener decenas de miles: se busca de lo reciente hacia atrás hasta reunir `limit`.
    const end = until ? +new Date(until) : Date.now() + 864e5;
    const starts = since ? [+new Date(since)] : [3, 14, 60, 365, 1500].map(d => end - d * 864e5).concat(0);
    let deadline = Date.now() + 40000;
    let best = { messages: [], from: end, done: false };
    for (const start of starts) {
      const got = [];
      let whole = true;
      for (const q of bases) {
        const dated = start ? { ...q, fromDate: new Date(start) } : q;
        // con texto: aquí por asunto y remitente, que es inmediato; el contenido se mira después
        const each = !text ? [dated] : [subject ? null : { ...dated, subject: text }, from ? null : { ...dated, author: text }].filter(Boolean);
        for (const x of each) {
          const r = await collect(x, deadline);
          got.push(...r.messages);
          whole &&= r.whole;
        }
      }
      const messages = tidy(got, box);
      if (whole || messages.length > best.messages.length) best = { messages, from: whole ? start : best.from, done: whole && start === starts.at(-1) };
      if (!whole || messages.length >= limit) break;
    }
    let bodyFrom;
    if (text) {
      // leer cada contenido puede exigir descargarlo: solo lo reciente y con un tope de tiempo
      deadline = Date.now() + 25000;
      const found = [...best.messages];
      for (const start of starts) {
        let whole = true;
        for (const q of bases) {
          const r = await collect({ ...q, ...(start && { fromDate: new Date(start) }), fullText: text }, deadline);
          found.push(...r.messages);
          whole &&= r.whole;
        }
        if (!whole) break;
        bodyFrom = start;
      }
      best.messages = tidy(found, box);
    }
    // `complete`: no hay nada más que coincida; si no, `total` es solo lo encontrado desde `from`
    return { total: best.messages.length, from: best.from, complete: best.done, bodyFrom, messages: best.messages.slice(0, limit).map(header) };
  },

  async read(args) {
    const m = await find(args);
    const atts = await messenger.messages.listAttachments(m.id).catch(() => []);
    return { ...header(m), text: clip(await textOf(m.id), MAX_TEXT), attachments: atts.map(a => ({ name: a.name, size: a.size, type: a.contentType })) };
  },

  async recipients(args) {
    return recipients(await find(args), !!args.all);
  },

  /** `to` y `cc` son los que aprobó el usuario: se imponen a los que calcule Thunderbird. */
  async reply(args) {
    const m = await find(args);
    const tab = await messenger.compose.beginReply(m.id, args.all ? "replyToAll" : "replyToSender");
    const r = await finish(tab, args.draft, async () => {
      const d = await messenger.compose.getComposeDetails(tab.id);
      return { ...withText(d, args.text), to: args.to, cc: args.cc || [], bcc: [] };
    });
    if (!args.draft) messenger.messages.update(m.id, { read: true }).catch(() => {});
    return r;
  },

  async compose({ identity, to, cc, subject, text, draft }) {
    const details = { to, cc: cc || [], subject: subject || "", isPlainText: true, plainTextBody: text };
    if (identity) details.identityId = identity;
    return finish(await messenger.compose.beginNew(details), draft);
  },

  async mark({ mids, read = true, account }) {
    let n = 0;
    for (const mid of mids) {
      const m = await find({ mid, account });
      await messenger.messages.update(m.id, { read });
      n++;
    }
    return { changed: n };
  },
};

let wait = 1000;
function connect() {
  const port = messenger.runtime.connectNative(HOST);
  const born = Date.now();
  port.onMessage.addListener(async ({ id, op, args }) => {
    let out;
    try {
      if (!Object.hasOwn(ops, op)) throw new Error("operación desconocida: " + op);
      out = { id, ok: await ops[op](args || {}) };
    } catch (e) {
      out = { id, error: String(e?.message || e) };
    }
    try {
      port.postMessage(out);
    } catch (_) {}
  });
  port.onDisconnect.addListener(() => {
    // Orquesta no está instalado o se actualizó: se reintenta cada vez más espaciado
    wait = Date.now() - born > 60000 ? 1000 : Math.min(wait * 2, 300000);
    setTimeout(connect, wait);
  });
}
connect();
