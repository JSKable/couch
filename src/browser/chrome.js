// Runs in every page and frame that Chrome opens for Couch, in a separate JavaScript world:
// the page cannot see these variables or call `couch`. `couchBar` and CSS are put in front.
(function main() {
  if (globalThis.couchDoc === document) return;
  globalThis.couchDoc = document;
  const say = m => couch(JSON.stringify(m)), top = window === window.top;
  const NAMES = {
    ArrowUp: 'up', ArrowDown: 'down', ArrowLeft: 'left', ArrowRight: 'right', Enter: 'enter', Select: 'select',
    Escape: 'escape', BrowserBack: 'back', GoBack: 'back', PageUp: 'pageup', PageDown: 'pagedown', ContextMenu: 'menu', F10: 'f10',
  };
  // Whether Couch's bar or keyboard is open, and whether it is taking an address.
  // `relay` is on when arrows go through Couch to the page, so typing changes nothing.
  let keep = false, address = false, relay = false, typing = false;

  // Decides who gets a key: Couch, or the page. Registered before any script of the page.
  const key = e => {
    // Keys Couch sends say "left side of the keyboard", which these keys never do.
    if (!e.isTrusted || (e.location === 1 && NAMES[e.key]) || (e.location === 1 && e.key === 'Backspace')) return;
    const down = e.type === 'keydown', n = NAMES[e.key], mod = e.ctrlKey || e.altKey || e.metaKey;
    const take = m => { e.preventDefault(); e.stopImmediatePropagation(); if (m) say(m) };
    if (n && !mod) {
      const back = n === 'escape' || n === 'back';
      if (!keep && typing) {
        if (back) { typing = down; return take() }
        if (n !== 'menu' && n !== 'f10') return;
      }
      return take({ nav: n, down });
    }
    const text = e.key.length === 1 || [...e.key].length === 1;
    if (address) return take(!down || mod ? null : e.key === 'Backspace' ? { back: null } : text ? { text: e.key } : null);
    if (down && !mod && text && !relay) typing = true;
  };
  if (globalThis.couchKey) for (const t of ['keydown', 'keyup']) removeEventListener(t, globalThis.couchKey, true);
  globalThis.couchKey = key;
  for (const t of ['keydown', 'keyup']) addEventListener(t, key, true);
  globalThis.couchKeep = (k, a, r) => { if ((k && !keep) || r) typing = false; keep = k; address = a; relay = r };
  // Tells Couch which JavaScript world this is, so it can call back into it.
  say({ hello: top });
  if (!top) return;

  // Sites change both without loading a new page.
  let seen = '';
  const about = () => { const m = [document.title, location.href]; if (seen !== m.join()) { seen = m.join(); say({ page: m }) } };
  addEventListener('DOMContentLoaded', about);
  setInterval(() => { if (document.readyState !== 'loading') about() }, 1000);
  // A pop-up can put its real page into a blank window without running this script again.
  const watch = setInterval(() => { if (globalThis.couchDoc !== document) { clearInterval(watch); main() } }, 200);

  const size = () => say({ size: [innerWidth, innerHeight] });
  const focus = () => setTimeout(() => say({ focus: document.hasFocus() }));
  addEventListener('focus', focus); addEventListener('blur', focus);

  const host = document.createElement('div'), sheet = new CSSStyleSheet(), hide = new CSSStyleSheet();
  const shadow = host.attachShadow({ mode: 'closed' }), root = document.createElement('div'), cursor = document.createElement('div');
  sheet.replaceSync(CSS_TEXT);
  hide.replaceSync('*{cursor:none!important}');
  shadow.adoptedStyleSheets = [sheet];
  root.className = 'root'; cursor.className = 'cursor';
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg'), arrow = document.createElementNS('http://www.w3.org/2000/svg', 'path');
  svg.setAttribute('viewBox', '0 0 24 26');
  arrow.setAttribute('d', 'M2 2V21L7 16.5 10.3 24 13.8 22.5 10.6 15.3H17Z');
  arrow.setAttribute('fill', '#fff'); arrow.setAttribute('stroke', '#0a101a'); arrow.setAttribute('stroke-width', '1.6');
  svg.append(arrow); cursor.append(svg);
  shadow.append(root, cursor);
  const draw = couchBar(root, say);

  // A popover sits above everything else, fullscreen video included, if it was opened last.
  const raise = () => { try { host.hidePopover() } catch {} try { host.showPopover() } catch {} };
  let zoom = 1;
  const fit = () => {
    host.style.cssText = `all:initial!important;position:fixed!important;inset:0!important;width:100vw!important;height:100vh!important;` +
      `border:0!important;margin:0!important;padding:0!important;background:none!important;overflow:hidden!important;pointer-events:none!important;zoom:${1 / zoom}!important`;
    host.style.setProperty('--u', innerHeight / 1080 + 'px');
  };
  const start = () => {
    if (!document.documentElement) return;
    host.popover = 'manual';
    fit();
    document.documentElement.append(host);
    raise();
    size();
  };
  if (document.documentElement) start(); else new MutationObserver((_, o) => { if (document.documentElement) { o.disconnect(); start() } }).observe(document, { childList: true });
  // Some sites rebuild the whole page and drop what they do not know.
  addEventListener('DOMContentLoaded', () => { if (!host.isConnected) start(); else raise() });
  addEventListener('resize', () => { fit(); size() });
  document.addEventListener('toggle', e => { if (e.target !== host && e.newState === 'open') raise() }, true);
  document.addEventListener('fullscreenchange', () => { raise(); say({ full: !!document.fullscreenElement }) });

  let at = [0, 0], ours = false;
  const system = show => {
    const on = document.adoptedStyleSheets.includes(hide);
    if (show && on) document.adoptedStyleSheets = document.adoptedStyleSheets.filter(s => s !== hide);
    if (!show && !on) document.adoptedStyleSheets = [...document.adoptedStyleSheets, hide];
  };
  // A real mouse takes over from the drawn pointer.
  addEventListener('mousemove', e => {
    if (e.isTrusted && Math.hypot(e.clientX - at[0], e.clientY - at[1]) > 3 && (e.movementX || e.movementY) && !ours) { cursor.style.display = 'none'; system(true) }
  }, true);
  globalThis.couchCursor = (x, y, show) => {
    at = [x, y]; ours = true; clearTimeout(globalThis.couchTimer); globalThis.couchTimer = setTimeout(() => ours = false, 300);
    cursor.style.display = show ? 'block' : 'none';
    cursor.style.transform = `translate(${x}px,${y}px)`;
    system(false);
    if (!host.isConnected) start();
  };
  globalThis.couchDraw = s => {
    root.style.display = s.show ? 'block' : 'none';
    root.style.pointerEvents = s.mode === 'Page' ? 'none' : 'auto';
    draw(s);
    if (s.zoom !== zoom) { zoom = s.zoom; document.documentElement.style.zoom = zoom; fit() }
    if (s.show && !host.isConnected) start();
    // Keeps the text box in sight while the keyboard covers the lower half.
    root.style.inset = 'auto 0 0 0';
    const f = s.mode === 'Keys' && document.activeElement;
    if (f && f !== document.body) {
      const limit = innerHeight - 500 * innerHeight / 1080;
      if (f.getBoundingClientRect().bottom > limit) f.scrollIntoView({ block: 'center' });
      const r = f.getBoundingClientRect();
      if (r.bottom > limit) scrollBy(0, r.bottom - limit + 40);
      if (f.getBoundingClientRect().bottom > limit) root.style.inset = '0 0 auto 0';
    }
  };
})();
