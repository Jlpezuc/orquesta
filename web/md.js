// Markdown → HTML seguro. Nunca deja pasar HTML crudo: todo el texto se escapa y
// solo se generan las etiquetas de abajo. Enlaces solo http(s) y mailto.

const ESC = { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' };
export const esc = (s) => String(s).replace(/[&<>"']/g, (c) => ESC[c]);

const safeUrl = (u) => /^(https?:\/\/|mailto:)/i.test(u);

function inline(src) {
  const codes = [];
  let s = src.replace(/(`+)([^`]|[^`][\s\S]*?[^`])\1(?!`)/g, (_, _t, c) => {
    codes.push(c.replace(/^ (.*) $/, '$1'));
    return `\u0000${codes.length - 1}\u0000`;
  });
  s = esc(s);
  // Los enlaces se apartan para que el énfasis no toque sus URLs.
  const links = [];
  const keep = (html) => {
    links.push(html);
    return `\u0001${links.length - 1}\u0001`;
  };
  s = s.replace(/!?\[([^\]]+)\]\(([^)\s]+)(?:\s+&quot;[^&]*&quot;)?\)/g, (m, text, url) => {
    const raw = url.replace(/&amp;/g, '&');
    return safeUrl(raw) ? keep(`<a href="${url}" target="_blank" rel="noopener noreferrer">${text}</a>`) : m;
  });
  s = s.replace(/(^|[\s(（])(https?:\/\/[^\s<)]*[^\s<).,;:!?'"*_])/g, (_, pre, url) =>
    pre + keep(`<a href="${url}" target="_blank" rel="noopener noreferrer">${url}</a>`),
  );
  s = s.replace(/\*\*(?=\S)([\s\S]*?\S)\*\*/g, '<strong>$1</strong>');
  s = s.replace(/(^|[^\w])__(?=\S)([\s\S]*?\S)__(?!\w)/g, '$1<strong>$2</strong>');
  s = s.replace(/(^|[^*\w])\*(?=[^\s*])([^*]*?[^\s*])\*(?![*\w])/g, '$1<em>$2</em>');
  s = s.replace(/(^|[^\w])_(?=[^\s_])([^_]*?[^\s_])_(?!\w)/g, '$1<em>$2</em>');
  s = s.replace(/~~(?=\S)([\s\S]*?\S)~~/g, '<del>$1</del>');
  s = s.replace(/ {2,}\n|\\\n/g, '<br>');
  s = s.replace(/\u0001(\d+)\u0001/g, (_, i) => links[+i]);
  return s.replace(/\u0000(\d+)\u0000/g, (_, i) => `<code>${esc(codes[+i])}</code>`);
}

const RE = {
  fence: /^(\s*)(`{3,}|~{3,})\s*([\w+#.-]*)/,
  heading: /^\s{0,3}(#{1,6})\s+(.*?)\s*#*\s*$/,
  hr: /^\s{0,3}([-*_])(\s*\1){2,}\s*$/,
  quote: /^\s{0,3}>\s?/,
  item: /^(\s*)([-*+]|\d{1,9}[.)])\s+(.*)$/,
  tableSep: /^\s*\|?\s*:?-{2,}:?\s*(\|\s*:?-{2,}:?\s*)*\|?\s*$/,
};

const splitRow = (line) => {
  let t = line.trim();
  if (t.startsWith('|')) t = t.slice(1);
  if (t.endsWith('|') && !t.endsWith('\\|')) t = t.slice(0, -1);
  return t.split(/(?<!\\)\|/).map((c) => c.trim().replace(/\\\|/g, '|'));
};

const isBlockStart = (line) =>
  RE.fence.test(line) || RE.heading.test(line) || RE.hr.test(line) || RE.quote.test(line) || RE.item.test(line);

function codeBlock(lang, body) {
  const l = lang ? `<span class="code-lang">${esc(lang)}</span>` : '<span class="code-lang"></span>';
  const cls = lang ? ` class="language-${esc(lang.toLowerCase())}"` : '';
  return `<div class="code">${l}<button class="code-copy" type="button" title="Copiar">Copiar</button><pre><code${cls}>${esc(body)}</code></pre></div>`;
}

function blocks(lines, tight) {
  const out = [];
  let i = 0;
  let para = [];
  const flush = () => {
    if (!para.length) return;
    const text = inline(para.join('\n').trim());
    out.push(tight ? text : `<p>${text}</p>`);
    para = [];
  };
  while (i < lines.length) {
    const line = lines[i];
    let m;
    if ((m = RE.fence.exec(line))) {
      flush();
      const fence = m[2];
      const indent = m[1].length;
      const body = [];
      i++;
      while (i < lines.length && !lines[i].trim().startsWith(fence)) {
        body.push(lines[i].slice(Math.min(indent, lines[i].length - lines[i].trimStart().length)));
        i++;
      }
      i++;
      out.push(codeBlock(m[3], body.join('\n')));
      continue;
    }
    if (!line.trim()) {
      flush();
      i++;
      continue;
    }
    if ((m = RE.heading.exec(line))) {
      flush();
      const n = Math.min(m[1].length, 6);
      out.push(`<h${n}>${inline(m[2])}</h${n}>`);
      i++;
      continue;
    }
    if (RE.hr.test(line) && !(para.length && /^\s*-+\s*$/.test(line))) {
      flush();
      out.push('<hr>');
      i++;
      continue;
    }
    if (RE.quote.test(line)) {
      flush();
      const q = [];
      while (i < lines.length && lines[i].trim() && RE.quote.test(lines[i])) q.push(lines[i++].replace(RE.quote, ''));
      out.push(`<blockquote>${blocks(q, false)}</blockquote>`);
      continue;
    }
    if (line.includes('|') && i + 1 < lines.length && RE.tableSep.test(lines[i + 1])) {
      flush();
      const head = splitRow(line);
      const aligns = splitRow(lines[i + 1]).map((c) =>
        c.startsWith(':') && c.endsWith(':') ? 'center' : c.endsWith(':') ? 'right' : '',
      );
      i += 2;
      const rows = [];
      while (i < lines.length && lines[i].includes('|') && lines[i].trim()) rows.push(splitRow(lines[i++]));
      const cell = (tag, c, k) => `<${tag}${aligns[k] ? ` style="text-align:${aligns[k]}"` : ''}>${inline(c)}</${tag}>`;
      out.push(
        `<div class="table"><table><thead><tr>${head.map((c, k) => cell('th', c, k)).join('')}</tr></thead><tbody>` +
          rows.map((r) => `<tr>${head.map((_, k) => cell('td', r[k] ?? '', k)).join('')}</tr>`).join('') +
          '</tbody></table></div>',
      );
      continue;
    }
    if ((m = RE.item.exec(line))) {
      flush();
      const base = m[1].length;
      const ordered = /\d/.test(m[2]);
      const start = ordered ? parseInt(m[2], 10) : 1;
      const items = [];
      let loose = false;
      while (i < lines.length) {
        const mm = RE.item.exec(lines[i]);
        if (!mm || mm[1].length !== base || /\d/.test(mm[2]) !== ordered) break;
        const content = [mm[3]];
        const pad = mm[1].length + mm[2].length + 1;
        i++;
        while (i < lines.length) {
          const l = lines[i];
          const ind = l.length - l.trimStart().length;
          if (!l.trim()) {
            const next = lines[i + 1];
            if (next !== undefined && next.trim() && next.length - next.trimStart().length > base) {
              loose = loose || !RE.item.test(next);
              content.push('');
              i++;
              continue;
            }
            break;
          }
          if (ind > base) {
            content.push(l.slice(Math.min(ind, pad)));
            i++;
            continue;
          }
          if (!isBlockStart(l) && content[content.length - 1] !== '') {
            content.push(l.trim()); // continuación perezosa
            i++;
            continue;
          }
          break;
        }
        items.push(content);
      }
      const tag = ordered ? 'ol' : 'ul';
      const st = ordered && start !== 1 ? ` start="${start}"` : '';
      const lis = items.map((c) => {
        let first = c[0];
        let box = '';
        const t = /^\[([ xX])\]\s+/.exec(first);
        if (t) {
          box = `<span class="task ${t[1] === ' ' ? '' : 'done'}"></span>`;
          c = [first.slice(t[0].length), ...c.slice(1)];
        }
        return `<li${box ? ' class="task-item"' : ''}>${box}${blocks(c, !loose)}</li>`;
      });
      out.push(`<${tag}${st}>${lis.join('')}</${tag}>`);
      continue;
    }
    para.push(line);
    i++;
    if (i < lines.length && isBlockStart(lines[i]) && !RE.hr.test(lines[i])) flush();
  }
  flush();
  return out.join(tight ? '\n' : '');
}

export function md(text) {
  return blocks(String(text).replace(/\r\n?/g, '\n').split('\n'), false);
}
