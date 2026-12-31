// Runs in every page before its own code. Hides ad containers, and notices login forms.
(() => {
  const w = window.chrome && window.chrome.webview;
  if (!w) return;
  if (location.origin === 'https://slipway.localhost' && window === window.top) return;
  const post = w.postMessage.bind(w), listen = w.addEventListener.bind(w);
  try { delete window.chrome.webview; } catch (e) {}
  if (window !== window.top) return;
  // --- hide generic ad containers
  let sheet; try { sheet = new CSSStyleSheet(); } catch (e) {}
  listen('message', e => {
    const m = e.data;
    if (!m || !m.css || !sheet) return;
    for (const s of m.css) try { sheet.insertRule(s + '{display:none!important}'); } catch (e) {}
    if (!document.adoptedStyleSheets.includes(sheet)) document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
  });
  const seen = new Set(); let c = [], i = [], timer = 0;
  const flush = () => { timer = 0; if (c.length || i.length) { post({ t: 'css', c: c.splice(0, 3000), i: i.splice(0, 3000) }); if (c.length || i.length) timer = setTimeout(flush, 50); } };
  const note = el => {
    if (el.id && typeof el.id === 'string' && !seen.has('#' + el.id)) { seen.add('#' + el.id); i.push(el.id); }
    if (el.classList) for (const k of el.classList) if (!seen.has(k)) { seen.add(k); c.push(k); }
  };
  const scan = root => { note(root); if (root.querySelectorAll) for (const el of root.querySelectorAll('[id],[class]')) note(el); if (!timer) timer = setTimeout(flush, 20); };
  const start = () => { scan(document.documentElement); new MutationObserver(l => { if (seen.size > 20000) return; for (const m of l) if (m.type === 'attributes') { note(m.target); if (!timer) timer = setTimeout(flush, 100); } else for (const n of m.addedNodes) if (n.nodeType === 1) scan(n); }).observe(document.documentElement, { childList: true, subtree: true, attributes: true, attributeFilter: ['class', 'id'] }); };
  if (document.documentElement) start(); else new MutationObserver((_, o) => { if (document.documentElement) { o.disconnect(); start(); } }).observe(document, { childList: true });
  // --- logins
  const shown = el => { const r = el.getBoundingClientRect(); return r.width > 20 && r.height > 8 && !el.disabled; };
  const isUser = el => el instanceof HTMLInputElement && ['text', 'email', 'tel', ''].includes(el.type) && (/user|email|webauthn/.test(el.autocomplete) || el.type === 'email' || /user|email|login|account|ident/i.test(el.name + ' ' + el.id));
  const isPw = el => el instanceof HTMLInputElement && el.type === 'password' && !/new-password|one-time/.test(el.autocomplete);
  const offer = el => { const r = el.getBoundingClientRect(); post({ t: 'field', x: r.left, y: r.bottom, w: r.width }); };
  let target = null;
  const deep = e => e.composedPath()[0];
  addEventListener('focusin', e => { const el = deep(e); if ((isPw(el) || isUser(el)) && shown(el)) { target = el; offer(el); } else if (target) { target = null; post({ t: 'field' }); } }, true);
  addEventListener('focusout', () => setTimeout(() => { if (target && !document.hasFocus()) return; if (target && document.activeElement !== target && !target.getRootNode().contains?.(document.activeElement)) { target = null; post({ t: 'field' }); } }, 120), true);
  addEventListener('input', e => { if (e.isTrusted && deep(e) === target) post({ t: 'field' }); }, true);
  addEventListener('scroll', () => { if (target) post({ t: 'field' }); }, { capture: true, passive: true });
  let last = '';
  const capture = () => {
    const inputs = []; const walk = d => { for (const el of d.querySelectorAll('*')) { if (el instanceof HTMLInputElement) inputs.push(el); if (el.shadowRoot) walk(el.shadowRoot); } }; walk(document);
    const pws = inputs.filter(p => p.type === 'password' && p.value && !/one-time/.test(p.autocomplete));
    const pw = pws.find(p => /new-password/.test(p.autocomplete)) || pws[pws.length > 1 ? 1 : 0];
    const all = pw && pw.form ? inputs.filter(x => x.form === pw.form) : inputs, before = pw ? all.slice(0, all.indexOf(pws[0])) : all;
    const user = (before.filter(isUser).pop() || pw && before.filter(x => ['text', 'email', 'tel'].includes(x.type) && shown(x)).pop() || {}).value || '';
    const k = user + '\n' + (pw ? pw.value : '');
    if (k !== last && (pw || user)) { last = k; post(pw ? { t: 'cred', u: user, p: pw.value } : { t: 'user', u: user }); }
  };
  addEventListener('submit', capture, true);
  addEventListener('keydown', e => { if (e.key === 'Enter' && e.isTrusted) capture(); }, true);
  addEventListener('click', e => { if (e.isTrusted && deep(e).closest?.('button,[type=submit],[role=button]')) capture(); }, true);
})();
