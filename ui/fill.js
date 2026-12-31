// Filled in by the app: (host, user, password). Runs once, in the page the person chose to fill.
((host, user, pw) => {
  if (location.host !== host || window !== window.top) return false;
  const all = []; const walk = r => { for (const el of r.querySelectorAll('*')) { if (el instanceof HTMLInputElement) all.push(el); if (el.shadowRoot) walk(el.shadowRoot); } }; walk(document);
  const vis = el => { const r = el.getBoundingClientRect(); return r.width > 20 && r.height > 8 && !el.disabled && !el.readOnly; };
  const put = (el, v) => { el.focus(); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(el, v); for (const t of ['input', 'change']) el.dispatchEvent(new Event(t, { bubbles: true })); };
  const p = all.find(el => el.type === 'password' && vis(el) && !/new-password/.test(el.autocomplete));
  const texts = all.filter(el => ['text', 'email', 'tel'].includes(el.type) && vis(el));
  const before = p ? texts.filter(t => all.indexOf(t) < all.indexOf(p) && t.form === p.form) : texts;
  const named = l => l.filter(el => el.type === 'email' || /user|email|login|account|ident/i.test(`${el.autocomplete} ${el.name} ${el.id}`));
  const u = named(before).pop() || (p ? before.pop() : null);
  if (u && user) put(u, user);
  if (p) put(p, pw);
  return !!(u || p);
})
