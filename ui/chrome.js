const $ = s => document.querySelector(s);
let st = { tabs: [], marks: [] }, editing = false, sugg = [], sel = -1, typed = '';
const cur = () => st.tabs.find(t => t.active);
const popup = (kind, el, data = {}, right = false) => { const r = el.getBoundingClientRect(); send('popup', { kind, data, right, x: right ? r.right : r.left, y: r.bottom + 5, w: r.width }); };

// --- toolbar
const btn = (ic, title, f, cls = 'b') => h('button', { class: cls, title, 'aria-label': title, onclick: f }, icon(ic));
const back = btn('back', 'Back (Alt+Left)', () => send('back')), fwd = btn('fwd', 'Forward (Alt+Right)', () => send('forward'));
const reload = btn('reload', 'Reload (Ctrl+R)', () => send(cur()?.loading ? 'stop' : 'reload'));
const input = h('input', { spellcheck: false, autocomplete: 'off', placeholder: 'Search or type an address', 'aria-label': 'Address bar' });
const shield = h('button', { title: 'Shields', 'aria-label': 'Shields', onclick: () => popup('shield', shield) });
const key = btn('key', 'Saved logins for this site', () => popup('logins', key, {}, true), '');
const star = btn('star', 'Bookmark this page (Ctrl+D)', () => popup('bookmark', star, {}, true), 'star');
const pip = btn('pip', 'Pop out video (Alt+P)', () => send('pip'), '');
const omni = h('div', { id: 'omni' }, shield, input, key, pip, star);
const extBox = h('div', { id: 'exts' }), puzzle = btn('puzzle', 'Extensions', () => { const r = puzzle.getBoundingClientRect(); popup('exts', puzzle, { x: r.right, y: r.bottom + 5 }, true); });
function extEl(x) {
  const el = h('button', { class: 'b', title: x.name, 'aria-label': x.name, onclick: () => { const r = el.getBoundingClientRect(); send('ext.open', { ext: x.id, x: r.right, y: r.bottom + 5 }); } }, extIcon(x.id, 18));
  el.oncontextmenu = () => { const r = puzzle.getBoundingClientRect(); popup('exts', puzzle, { x: r.right, y: r.bottom + 5 }, true); };
  return el;
}
let extSig = '';
function drawExts() {
  const all = (st.exts ?? []).filter(x => x.enabled), l = all.filter(x => x.popup && !(S.extHidden ?? []).includes(x.id)).slice(0, 8), sig = JSON.stringify(l);
  puzzle.style.display = (st.exts ?? []).length ? '' : 'none';
  if (sig !== extSig) { extSig = sig; extBox.replaceChildren(...l.map(extEl)); }
}
const side = btn('panel', 'Side panel', () => popup('panels', side, {}, true)), dl = btn('dl', 'Downloads (Ctrl+J)', () => send('downloads.show')), perf = btn('game', 'Gaming and memory', () => popup('perf', perf, {}, true)), upd = btn('up', 'Update Slipway', () => popup('update', upd, {}, true)), menu = btn('menu', 'Menu', () => popup('menu', menu, {}, true));
$('#bar').append(back, fwd, reload, omni, extBox, puzzle, side, perf, dl, upd, menu);
$('#new').append(icon('plus')); $('#new').onclick = () => send('tab.new');
const maxB = h('button', { title: 'Maximise', 'aria-label': 'Maximise', onclick: () => send('win.max') });
$('#caps').append(h('button', { title: 'Minimise', 'aria-label': 'Minimise', onclick: () => send('win.min') }, icon('min')), maxB, h('button', { title: 'Close', 'aria-label': 'Close', onclick: () => send('win.close') }, icon('stop')));

// --- address bar
const showUrl = () => { if (!editing) input.value = cur()?.display ?? ''; };
const closeSugg = () => { sugg = []; sel = -1; send('popup.hide', { kind: 'suggest' }); };
input.onfocus = () => { editing = true; setTimeout(() => input.select()); };
input.onblur = () => { editing = false; closeSugg(); showUrl(); };
input.oninput = () => {
  typed = input.value; sel = -1;
  if (!typed.trim()) return closeSugg();
  const r = omni.getBoundingClientRect();
  send('suggest', { q: typed, x: r.left, y: r.bottom + 4, w: r.width });
};
input.onkeydown = e => {
  if ((e.key === 'ArrowDown' || e.key === 'ArrowUp') && sugg.length) {
    e.preventDefault();
    const n = sugg.length; sel = e.key === 'ArrowDown' ? (sel + 2) % (n + 1) - 1 : (sel + n + 1) % (n + 1) - 1;
    input.value = sel < 0 ? typed : sugg[sel].url ? sugg[sel].display : typed;
    send('popup.sel', { i: sel });
  } else if (e.key === 'Enter' && input.value.trim()) {
    const s = sugg[sel];
    if (s?.tab) send('tab.activate', { id: s.tab }); else send('go', { text: s?.url ?? input.value, newtab: e.altKey });
    editing = false; closeSugg(); send('focus.page');
  } else if (e.key === 'Escape') { if (sugg.length) { closeSugg(); input.value = typed; } else { editing = false; showUrl(); send('focus.page'); } }
};
document.addEventListener('contextmenu', e => { if (e.target !== input) e.preventDefault(); });
on.sugg = m => { sugg = editing ? m.items : []; if (!editing) closeSugg(); };
on.focus = m => { if (m.clear) input.value = ''; input.focus(); input.select(); };

// --- tabs
let dragging = null, drawn = '', pressed = false;
$('#tabs').addEventListener('pointerdown', e => { pressed = e.button !== 0 || !!e.target.closest('.x'); }, true);
addEventListener('pointerup', () => setTimeout(() => { if (pressed) { pressed = false; render(); } }));
function tabEl(t) {
  const el = h('div', { class: 'tab', role: 'tab', title: t.title || t.display, 'aria-selected': String(t.active) },
    t.loading ? h('span', { class: 'spin' }) : favicon(t.url), h('span', { class: 't' }, t.title || t.display || 'New tab'),
    (t.audio || t.muted) && h('button', { class: 'x', style: 'opacity:1', title: t.muted ? 'Unmute tab' : 'Mute tab', onpointerdown: e => e.stopPropagation(), onclick: e => { e.stopPropagation(); send('tab.mute', { id: t.id }); } }, icon(t.muted ? 'mute' : 'sound', 14)),
    h('button', { class: 'x', title: 'Close (Ctrl+W)', 'aria-label': 'Close tab', onpointerdown: e => e.stopPropagation(), onclick: e => { e.stopPropagation(); send('tab.close', { id: t.id }); } }, icon('stop', 12)));
  el.classList.toggle('on', t.active); el.classList.toggle('asleep', t.asleep);
  el.onauxclick = e => { if (e.button === 1) send('tab.close', { id: t.id }); };
  el.oncontextmenu = e => send('popup', { kind: 'tabmenu', data: { id: t.id }, x: e.clientX, y: e.clientY });
  el.onpointerdown = e => {
    if (e.button) return;
    if (!t.active) send('tab.activate', { id: t.id });
    dragging = { id: t.id, x: e.clientX, from: st.tabs.findIndex(k => k.id === t.id), to: null, w: el.offsetWidth };
  };
  return el;
}
addEventListener('pointermove', e => {
  if (!dragging) return;
  const dx = e.clientX - dragging.x;
  if (dragging.to === null && Math.abs(dx) < 6) return;
  const els = [...$('#tabs').children], { from, w } = dragging;
  if (dragging.to === null) $('#tabs').setPointerCapture?.(e.pointerId);
  const to = Math.max(0, Math.min(els.length - 1, from + Math.round(dx / w))); dragging.to = to;
  els.forEach((el, i) => {
    el.classList.toggle('drag', i === from);
    const shift = i === from ? Math.max(-from * w, Math.min((els.length - 1 - from) * w, dx)) : i > from && i <= to ? -w : i < from && i >= to ? w : 0;
    el.style.transform = shift ? `translateX(${shift}px)` : '';
  });
});
const drop = () => { const d = dragging; dragging = null; if (d && d.to !== null) { if (d.to !== d.from) send('tab.move', { id: d.id, to: d.to }); drawn = ''; render(); } };
addEventListener('pointerup', drop); addEventListener('pointercancel', drop);

// --- bookmarks bar
function markEl(b) {
  const el = h('button', { class: 'mk', title: b.url ? `${b.title}\n${b.url}` : b.title }, b.url ? favicon(b.url) : icon('folder'), h('span', {}, b.title || (b.url ? '' : 'Folder')));
  if (!b.title) el.lastChild.remove();
  el.onclick = e => b.url ? send('go', { text: b.url, newtab: e.ctrlKey }) : popup('folder', el, { id: b.id });
  el.onauxclick = e => { if (e.button === 1 && b.url) send('go', { text: b.url, newtab: true, background: true }); };
  el.oncontextmenu = e => send('popup', { kind: 'markmenu', data: { id: b.id, title: b.title, url: b.url }, x: e.clientX, y: e.clientY });
  return el;
}
function render() {
  if (dragging?.to != null) return;
  const t = cur();
  // Rebuild tabs only when something visible changed, and never between a press and its release.
  const sig = JSON.stringify(st.tabs.map(({ blocked, shields, logins, marked, back, forward, ...k }) => k));
  if (sig !== drawn && !pressed) { drawn = sig; $('#tabs').replaceChildren(...st.tabs.map(tabEl)); fit(); }
  back.disabled = !t?.back; fwd.disabled = !t?.forward;
  reload.replaceChildren(icon(t?.loading ? 'stop' : 'reload')); reload.title = t?.loading ? 'Stop' : 'Reload (Ctrl+R)';
  const web = /^https?:/.test(t?.display ?? '');
  shield.replaceChildren(icon(t?.insecure ? 'warn' : web ? 'shield' : 'search'), ...(web && t.shields && t.blocked ? [String(t.blocked)] : []), ...(t?.insecure ? ['Not secure'] : []));
  shield.className = t?.insecure ? 'bad' : web && t.shields ? 'lit' : ''; shield.disabled = !web;
  shield.title = t?.insecure ? 'This connection isn’t encrypted' : web ? (t.shields ? `${t.blocked} ads and trackers blocked` : 'Shields are off here') : 'Search';
  star.hidden = pip.hidden = !web; star.className = 'star' + (t?.marked ? ' lit' : ''); pip.style.display = star.style.display = web ? '' : 'none';
  key.style.display = t?.logins ? '' : 'none';
  maxB.replaceChildren(icon(st.max ? 'restore' : 'max')); maxB.title = st.max ? 'Restore' : 'Maximise';
  $('#chips').replaceChildren(...[st.private && h('div', { class: 'chip' }, icon('incog'), 'Private'), st.gaming && h('div', { class: 'chip', title: 'Background tabs are paused while you play' }, icon('game'), 'Game mode'),
    st.update && h('button', { class: 'chip hot', title: 'Closes Slipway, updates it and opens it again', ...click(() => send('update.install')) }, `Update to ${st.update}`)].filter(Boolean));
  document.documentElement.classList.toggle('private', !!st.private);
  upd.classList.toggle('ready', !!st.update); upd.title = st.update ? `Version ${st.update} is ready to install` : 'Update Slipway';
  drawExts(); showUrl();
}
function fit() { const els = [...$('#tabs').children]; els.forEach(e => e.classList.toggle('tiny', e.offsetWidth < 64)); }
addEventListener('resize', fit);
on.state = m => { st = { ...st, ...m }; render(); };
on.marks = m => { $('#marks').replaceChildren(...m.marks.map(markEl)); };
on.settings = m => { drawExts(); const t = THEMES[m.settings.theme] ?? THEMES.dusk; document.documentElement.classList.toggle('marks', m.settings.bookmarksBar); send('frame', { color: st.private ? '#241a33' : t.frame, dark: t.dark }); };
send('ready');
