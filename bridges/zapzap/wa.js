async function (key, op, args) {
  /* Operaciones del puente sobre WhatsApp Web, con sus propios módulos internos. No son una API pública: pueden
     cambiar sin aviso; el diagnóstico de Orquesta comprueba que sigan ahí (op «status» → missing).
     Leer no marca nada como visto. */
  const box = (window.__orquesta ??= {});
  const need = {
    WAWebCollections: ["Chat", "Contact", "Msg"],
    WAWebStreamModel: ["Stream"],
    WAWebUserPrefsMeUser: ["getMaybeMePnUser"],
    WAWebFrontendContactGetters: ["getFormattedName"],
    WAWebChatLoadMessages: ["loadEarlierMsgs"],
    WAWebSendTextMsgChatAction: ["sendTextMsgToChat", "createTextMsgData"],
    WAWebUpdateUnreadChatAction: ["sendSeen"],
  };
  const mod = n => {
    try {
      return window.require(n);
    } catch (_) {
      return null;
    }
  };
  const missing = () => {
    if (typeof window.require !== "function") return ["require"];
    const out = [];
    for (const [n, fns] of Object.entries(need)) {
      const m = mod(n);
      for (const f of fns) if (!m || m[f] == null) out.push(`${n}.${f}`);
    }
    return out;
  };
  const M = n => {
    const m = mod(n);
    if (!m) throw new Error(`WhatsApp cambió por dentro (falta ${n}): hay que actualizar el puente`);
    return m;
  };
  const ser = w => (w == null ? "" : typeof w === "string" ? w : w._serialized || String(w));
  const clip = (s, n) => (s && s.length > n ? s.slice(0, n) + "…" : s || "");
  const all = () => M("WAWebCollections").Chat.getModelsArray();
  const isGroup = c => c.id.server === "g.us";
  const person = wid => {
    if (!wid) return "";
    const c = M("WAWebCollections").Contact.get(wid);
    let n = "";
    try {
      n = c && M("WAWebFrontendContactGetters").getFormattedName(c);
    } catch (_) {}
    return n || c?.pushname || wid.user || "";
  };
  const name = c => c.formattedTitle || c.name || person(c.id);
  const real = c => ["c.us", "lid", "g.us"].includes(c.id.server);
  const text = m => {
    const cap = m.caption ? ` ${m.caption}` : "";
    switch (m.type) {
      case "chat": return m.body || "";
      case "image": return `[imagen]${cap}`;
      case "video": case "gif": return `[video]${cap}`;
      case "document": return `[documento${m.filename ? ` ${m.filename}` : ""}]${cap}`;
      case "ptt": case "audio": return `[audio${m.duration ? ` de ${m.duration} s` : ""}]`;
      case "sticker": return "[sticker]";
      case "location": return `[ubicación]${m.loc ? ` ${m.loc}` : ""}`;
      case "vcard": case "multi_vcard": return `[contacto${m.vcardFormattedName ? ` ${m.vcardFormattedName}` : ""}]`;
      case "poll_creation": return `[encuesta] ${m.pollName || ""}`;
      case "call_log": return "[llamada]";
      case "revoked": return "[mensaje eliminado]";
      default: return `[${m.type}]`;
    }
  };
  const talk = m => !["e2e_notification", "notification", "notification_template", "gp2", "protocol", "pinned_message", "ciphertext"].includes(m.type);
  const msg = m => {
    const o = { id: String(m.id), t: m.t, mine: !!m.id.fromMe, from: m.id.fromMe ? "yo" : person(m.author || m.from), text: clip(text(m), 4000) };
    const q = m.quotedMsg;
    if (q) o.quoted = clip(q.type === "chat" ? q.body : text(q), 200);
    return o;
  };
  const last = c => c.msgs.getModelsArray().filter(talk).pop();
  const card = c => {
    const l = last(c);
    return {
      chat: ser(c.id), name: name(c), group: isGroup(c), unread: Math.max(0, c.unreadCount || 0), t: c.t, archived: !!c.archive,
      readonly: !!c.isReadOnly, last: l ? { mine: !!l.id.fromMe, from: isGroup(c) && !l.id.fromMe ? person(l.author) : undefined, text: clip(text(l), 160) } : null,
    };
  };
  const chat = id => {
    const c = all().find(c => ser(c.id) === id);
    if (!c) throw new Error("no encontré ese chat");
    return c;
  };
  const fold = s => (s || "").normalize("NFD").replace(/[\u0300-\u036f]/g, "").toLowerCase();
  const sleep = ms => new Promise(r => setTimeout(r, ms));

  const ops = {
    async status() {
      const gone = missing();
      const mode = mod("WAWebStreamModel")?.Stream?.mode;
      const me = mod("WAWebUserPrefsMeUser")?.getMaybeMePnUser?.();
      const o = { missing: gone, mode, state: !me ? (document.readyState === "complete" && mode && mode !== "SYNCING" ? "login" : "loading") : mode === "MAIN" ? "ready" : "syncing" };
      if (o.state === "ready" && !gone.length) {
        const cs = all().filter(c => real(c) && !c.archive);
        o.chats = cs.length;
        o.unread = cs.filter(c => c.unreadCount > 0).length;
      }
      return o;
    },
    async chats({ unread, query, limit = 30, archived }) {
      let l = all().filter(real);
      if (!archived && !query) l = l.filter(c => !c.archive);
      if (unread) l = l.filter(c => c.unreadCount > 0);
      if (query) l = l.filter(c => fold(name(c)).includes(fold(query)));
      l.sort((a, b) => (b.t || 0) - (a.t || 0));
      return { total: l.length, chats: l.slice(0, limit).map(card) };
    },
    async read({ chat: id, limit = 40 }) {
      const c = chat(id);
      for (let i = 0; i < 8; i++) {
        const n = c.msgs.getModelsArray().filter(talk).length;
        if (n >= limit) break;
        await M("WAWebChatLoadMessages").loadEarlierMsgs({ chat: c });
        if (c.msgs.getModelsArray().filter(talk).length === n) break;
      }
      return { ...card(c), messages: c.msgs.getModelsArray().filter(talk).slice(-limit).map(msg) };
    },
    async search({ query, chat: id, limit = 30 }) {
      const r = await M("WAWebCollections").Msg.search(query, 1, limit, id ? chat(id).id : undefined);
      return (r.messages || []).filter(talk).map(m => {
        const c = all().find(c => ser(c.id) === ser(m.id.remote));
        return { chat: ser(m.id.remote), name: c ? name(c) : "", ...msg(m) };
      });
    },
    async resolve({ chat: id }) {
      const c = chat(id);
      return { chat: ser(c.id), name: name(c), group: isGroup(c), readonly: !!c.isReadOnly };
    },
    /** `dry`: solo arma el mensaje, sin enviarlo (diagnóstico). */
    async send({ chat: id, text: body, dry }) {
      const c = chat(id);
      if (c.isReadOnly) throw new Error("en ese chat no puedes escribir");
      if (mod("WAWebStreamModel")?.Stream?.mode !== "MAIN") throw new Error("WhatsApp no está conectado");
      const S = M("WAWebSendTextMsgChatAction");
      if (dry) {
        const d = await S.createTextMsgData(c, body, {});
        return { body: d?.body, type: d?.type, to: ser(d?.to) === ser(c.id) };
      }
      const before = new Set(c.msgs.getModelsArray().map(m => String(m.id)));
      await S.sendTextMsgToChat(c, body, {});
      for (let i = 0; i < 60; i++) {
        const m = c.msgs.getModelsArray().filter(m => m.id.fromMe && !before.has(String(m.id))).pop();
        if (m && m.ack >= 1) return { id: String(m.id), sent: true };
        await sleep(250);
      }
      return { sent: false };
    },
    async seen({ chat: id }) {
      await M("WAWebUpdateUnreadChatAction").sendSeen(chat(id));
      return {};
    },
  };

  let out;
  try {
    out = { ok: await ops[op](args || {}) };
  } catch (e) {
    out = { error: String(e?.message || e) };
  }
  box[key] = JSON.stringify(out);
}
