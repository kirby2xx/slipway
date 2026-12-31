const box = document.getElementById('box');
let fixed = 0;
const done = (c, d) => { send('popup.hide'); if (c) send(c, d); };
const item = (ic, label, c, d = {}, k) => h('button', { class: 'it', onclick: () => done(c, d) }, typeof ic === 'string' ? icon(ic) : ic, h('span', { class: 'g' }, label), k && h('span', { class: 'k' }, k));
const hr = () => h('hr');
const set = (k, v) => send('set', { k, v });
const sw = (label, on, f) => h('label', { class: 'row' }, label, h('input', { type: 'checkbox', class: 'sw', checked: on, onchange: e => f(e.target.checked) }));
const mb = n => n >= 1024 ? (n / 1024).toFixed(1) + ' GB' : Math.round(n) + ' MB';
const kinds = {
  suggest: d => [d.w, d.items.map((x, i) => h('button', { class: 'it' + (i === d.sel ? ' sel' : ''), tabIndex: -1, onpointerdown: e => { e.preventDefault(); x.tab ? done('tab.activate', { id: x.tab }) : done('go', { text: x.url ?? x.title, newtab: e.button === 1 }); } },
    x.search ? icon('search') : favicon(x.url), h('span', { class: 'g' }, x.title || x.display), h('span', { class: 'u' }, x.tab ? 'Switch to tab' : x.search ? x.search : x.display)))],
  menu: d => [280, [item('plus', 'New tab', 'tab.new', {}, 'Ctrl+T'), item('max', 'New window', 'win.new', {}, 'Ctrl+N'), item('incog', 'New private window', 'win.private', {}, 'Ctrl+Shift+N'), hr(),
    item('star', 'Bookmarks', 'open', { page: 'bookmarks' }, 'Ctrl+Shift+O'), item('clock', 'History', 'open', { page: 'history' }, 'Ctrl+H'), item('dl', 'Downloads', 'open', { page: 'downloads' }), item('key', 'Passwords', 'open', { page: 'passwords' }), item('puzzle', 'Extensions', 'open', { page: 'extensions' }), hr(),
    h('div', { class: 'it' }, icon('search'), h('span', { class: 'g' }, 'Zoom'), h('button', { class: 'act', onclick: () => send('zoom', { d: -1 }) }, '−'), h('button', { class: 'act', id: 'zoom', title: 'Reset zoom', onclick: () => send('zoom', { d: 0 }) }, d.zoom + '%'), h('button', { class: 'act', onclick: () => send('zoom', { d: 1 }) }, '+')),
    item('copy', 'Print', 'print', {}, 'Ctrl+P'), item('ext', 'Developer tools', 'devtools', {}, 'F12'), hr(), item('folder', 'Import from Brave', 'open', { page: 'import' }), h('button', { class: 'it', onclick: () => send('update.again') }, icon('up'), h('span', { class: 'g' }, 'Check for updates')), item('gear', 'Settings', 'open', { page: 'settings' }, 'Ctrl+,')]],
  shield: d => [300, h('div', { class: 'pad' }, h('h2', {}, d.host), d.insecure && h('p', {}, 'This page isn’t encrypted. Don’t type passwords or card numbers here.'),
    d.on ? h('div', {}, h('div', { class: 'big' }, String(d.blocked)), h('div', { class: 'dim' }, 'ads and trackers blocked on this page')) : h('div', { class: 'dim' }, 'Nothing is being blocked on this site.'),
    sw('Block ads and trackers here', d.on, v => done('shield.site', { host: d.host, on: v })), h('div', { class: 'dim' }, 'If a page looks broken, turn this off. The page reloads.'))],
  logins: d => [Math.max(260, d.w ?? 0), [...d.items.map(x => h('button', { class: 'it', onpointerdown: e => { e.preventDefault(); done('login.fill', { id: x.id }); } }, icon('key'), h('span', { class: 'g' }, x.user || '(no username)'), h('span', { class: 'u' }, x.host))), hr(), item('gear', 'Manage passwords', 'open', { page: 'passwords' })]],
  save: d => [320, h('div', { class: 'pad' }, h('h2', {}, d.update ? 'Update saved password?' : 'Save this password?'), h('div', {}, h('div', {}, d.user || '(no username)'), h('div', { class: 'dim' }, d.host)),
    h('div', { class: 'row' }, h('button', { class: 'act', onclick: () => done('login.never') }, 'Never for this site'), h('button', { class: 'act go', autofocus: true, onclick: () => done('login.save') }, d.update ? 'Update' : 'Save')))],
  bookmark: d => { const name = h('input', { type: 'text', value: d.title, 'aria-label': 'Name' }), where = h('select', { 'aria-label': 'Folder' }, d.folders.map(f => h('option', { value: f.id, selected: f.id === d.parent }, f.title)));
    const save = () => done('bookmark.save', { id: d.id, title: name.value, parent: +where.value }); name.onkeydown = e => { if (e.key === 'Enter') save(); };
    return [300, h('div', { class: 'pad' }, h('h2', {}, 'Bookmark added'), name, where, h('div', { class: 'row' }, h('button', { class: 'act', onclick: () => done('bookmark.delete', { id: d.id }) }, 'Remove'), h('button', { class: 'act go', onclick: save }, 'Done')))]; },
  folder: d => { const at = (list, up) => { const kids = list.map(b => b.url ? h('button', { class: 'it', title: b.url, onclick: e => done('go', { text: b.url, newtab: e.ctrlKey }), onauxclick: e => { if (e.button === 1) done('go', { text: b.url, newtab: true, background: true }); } }, favicon(b.url), h('span', { class: 'g' }, b.title || b.url)) : h('button', { class: 'it', onclick: () => put(300, at(b.kids, () => put(300, at(list, up)))) }, icon('folder'), h('span', { class: 'g' }, b.title), icon('fwd', 12)));
      return [up && h('button', { class: 'it', onclick: up }, icon('back'), 'Back'), up && hr(), kids.length ? kids : h('div', { class: 'it dim' }, 'This folder is empty')]; }; return [300, at(d.kids)]; },
  tabmenu: d => [270, [item('reload', 'Reload', 'tab.reload', d), item('copy', 'Duplicate', 'tab.dup', d), item(d.muted ? 'sound' : 'mute', d.muted ? 'Unmute' : 'Mute', 'tab.mute', d), item('moon', 'Put to sleep', 'tab.sleep', d), hr(), item('back', 'Reopen closed tab', 'tab.reopen', {}, 'Ctrl+Shift+T'), item('stop', 'Close other tabs', 'tab.others', d), item('fwd', 'Close tabs to the right', 'tab.right', d), item('stop', 'Close', 'tab.close', d, 'Ctrl+W')]],
  markmenu: d => [220, [d.url && item('plus', 'Open in new tab', 'go', { text: d.url, newtab: true }), item('gear', 'Edit in bookmarks', 'open', { page: 'bookmarks' }), item('trash', 'Delete', 'bookmark.delete', { id: d.id })]],
  panels: d => [260, [...d.panels.map(p => item(favicon(p.url), p.name, 'panel.open', { url: p.url })), hr(), d.web && item('panel', 'Open this page in the panel', 'panel.open', { url: d.web }), d.open && item('stop', 'Close side panel', 'panel.close'), item('gear', 'Choose what’s here', 'open', { page: 'settings#gaming' })]],
  update: d => [290, h('div', { class: 'pad' }, h('h2', {}, d.ready ? `Version ${d.ready} is ready` : d.checking ? 'Checking for updates' : d.msg || 'Updates'), h('div', { class: 'dim' }, `You have version ${d.version}.`, d.ready ? ' Slipway will close, update and open again with your tabs.' : ''),
    d.ready ? h('button', { class: 'act go', autofocus: true, onclick: () => done('update.install') }, 'Update and restart') : h('button', { class: 'act', disabled: d.checking, onclick: () => send('update.again') }, d.checking ? 'Checking' : 'Check again'))],
  exts: d => { const hidden = new Set(d.hidden);
    return [300, [...d.items.map(x => { const pin = h('button', { class: 'pin', onclick: e => { e.stopPropagation(); hidden.has(x.id) ? hidden.delete(x.id) : hidden.add(x.id); set('extHidden', [...hidden]); mark(); } }, icon('star', 14));
      const mark = () => { const on = !hidden.has(x.id); pin.classList.toggle('lit', on); pin.title = on ? 'Hide from toolbar' : 'Show on toolbar'; }; mark();
      const usable = x.enabled && x.popup;
      return h('div', { class: 'xt' }, h('button', { class: 'it', disabled: !usable, onclick: () => done('ext.open', { ext: x.id, x: d.x, y: d.y }) }, extIcon(x.id), h('span', { class: 'g' }, x.name), !usable && h('span', { class: 'k' }, x.enabled ? 'Runs by itself' : 'Off')), usable && pin); }), hr(), item('gear', 'Manage extensions', 'open', { page: 'extensions' })]]; },
  perf: d => [310, h('div', { class: 'pad' }, h('div', {}, h('div', { class: 'big' }, mb(d.ram)), h('div', { class: 'dim' }, `memory in use, ${d.awake} tab${d.awake === 1 ? '' : 's'} awake, ${d.asleep} asleep`)),
    h('div', {}, h('div', { class: 'row' }, 'Memory limit', h('span', { id: 'cap', class: 'dim' }, d.cap ? mb(d.cap) : 'Off')), h('input', { type: 'range', min: 0, max: 16, step: 1, value: d.cap / 512, 'aria-label': 'Memory limit', oninput: e => { document.getElementById('cap').textContent = +e.target.value ? mb(e.target.value * 512) : 'Off'; }, onchange: e => set('ramCapMb', e.target.value * 512) }), h('div', { class: 'dim' }, 'Over the limit, the tabs you haven’t used for longest are unloaded.')),
    sw('Game mode when a game is fullscreen', d.auto, v => set('gameMode', v)), sw('Game mode now', d.now, v => send('game', { on: v })), h('button', { class: 'act', onclick: () => done('sleep.all') }, 'Put all other tabs to sleep'))],
};
function put(w, kids) { fixed = w; box.style.width = w + 'px'; box.replaceChildren(...[kids].flat(9).filter(Boolean)); size(); }
const size = () => send('popup.size', { w: fixed, h: Math.min(Math.ceil(box.getBoundingClientRect().height), 640) });
new ResizeObserver(() => { document.body.style.overflowY = box.offsetHeight > 640 ? 'auto' : 'hidden'; if (fixed) size(); }).observe(box);
on.popup = m => { scrollTo(0, 0); put(...kinds[m.kind](m.data)); if (m.focus) (box.querySelector('[autofocus],input[type=text]') ?? box.querySelector('button'))?.focus(); };
on.sel = m => [...box.children].forEach((e, i) => e.classList.toggle('sel', i === m.i));
on.zoom = m => { const z = document.getElementById('zoom'); if (z) z.textContent = m.zoom + '%'; };
addEventListener('keydown', e => { if (e.key === 'Escape') done(); const l = [...box.querySelectorAll('.it')], i = l.indexOf(document.activeElement); if (e.key === 'ArrowDown') { l[(i + 1) % l.length]?.focus(); e.preventDefault(); } if (e.key === 'ArrowUp') { l.at(i - 1)?.focus(); e.preventDefault(); } });
addEventListener('contextmenu', e => { if (e.target.type !== 'text') e.preventDefault(); });
send('ready');
