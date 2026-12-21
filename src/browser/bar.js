// Draws the bar and on-screen keyboard. Builds elements one by one, because pages may
// forbid setting HTML from text.
function couchBar(root, say) {
  const el = (c, t) => { const e = document.createElement('div'); e.className = c; if (t != null) e.textContent = t; return e };
  // Only a real mouse may press these.
  const press = (e, m) => { e.onclick = v => { if (v.isTrusted) say(m) }; return e };
  return s => {
    root.replaceChildren();
    const bar = el('bar');
    root.append(bar);
    if (s.mode === 'Bar') {
      s.items.forEach((t, i) => bar.append(press(el('i' + (i === s.bar ? ' on' : ''), t), { item: i })));
    } else if (s.mode === 'Address') {
      const a = el('addr', s.address ? s.address + '▏' : 'Address or search words');
      if (!s.address) a.style.color = '#a3adbd';
      bar.append(a);
    } else {
      const n = el('info'), b = document.createElement('b');
      b.textContent = s.note || (s.loading ? 'Loading…' : s.title);
      n.append(b, s.host);
      const h = el('hint');
      for (const [k, t] of s.hints) { const i = document.createElement('i'); i.textContent = k; h.append(i, t) }
      bar.append(n, h);
    }
    if (s.mode !== 'Keys' && s.mode !== 'Address') return;
    const kb = el('kb');
    s.rows.forEach((row, r) => {
      const l = el('r');
      row.forEach((k, c) => {
        const e = el('k' + (k.w > 1 ? ' w' : '') + (k.lit ? ' lit' : '') + (r === s.row && c === s.col ? ' on' : ''), k.t);
        e.style.flex = `${k.w} 0 calc(${k.w - 1}*10*var(--u))`;
        l.append(press(e, { key: [r, c] }));
      });
      kb.append(l);
    });
    root.append(kb);
  };
}
