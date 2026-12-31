const page = location.pathname.slice(1) || 'newtab';
const root = h('main'); document.body.append(root);
const NAV = [['settings', 'gear', 'Settings'], ['import', 'folder', 'Import'], ['passwords', 'key', 'Passwords'], ['bookmarks', 'star', 'Bookmarks'], ['history', 'clock', 'History'], ['downloads', 'dl', 'Downloads'], ['extensions', 'puzzle', 'Extensions']];
const act = (label, f, cls = '') => h('button', { class: 'act ' + cls, onclick: f }, label);
function frame(title, ...kids) {
  document.title = title;
  const main = h('div', {}, h('h1', {}, title), ...kids);
  root.replaceChildren(h('div', { class: 'wrap' }, h('nav', {}, NAV.map(([p, i, l]) => h('a', { href: '/' + p, class: p === page ? 'on' : '' }, icon(i), l))), main));
  return main;
}
const set = (k, v) => { S[k] = v; applyTheme(S); send('set', { k, v }); };
const opt = (label, d, ctl) => h('div', {}, h('div', {}, label, d && h('div', { class: 'd' }, d)), ctl);
const sw = k => h('input', { type: 'checkbox', class: 'sw', checked: S[k], 'aria-label': k, onchange: e => set(k, e.target.checked) });
const pick = (k, opts, f = v => v) => h('select', { onchange: e => set(k, f(e.target.value)) }, opts.map(([v, l]) => h('option', { value: v, selected: String(S[k]) === String(v) }, l)));
const fmtDay = t => new Date(t * 1000).toLocaleDateString(undefined, { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' });
const fmtTime = t => new Date(t * 1000).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });

const views = {
  async newtab() {
    document.title = 'New tab';
    const { sites, blocked, wallpaper } = await ask('q.newtab');
    const clock = h('div', { class: 'clock' }), tick = () => { clock.textContent = new Date().toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' }).replace(/\s?[ap]m/i, ''); };
    tick(); setInterval(tick, 5000);
    const q = h('input', { placeholder: 'Search or type an address', 'aria-label': 'Search', spellcheck: false });
    const el = h('div', { class: 'sea' + (wallpaper ? ' photo' : '') },
      h('div', { class: 'sky' }, S.clock && clock, h('form', { class: 'ask', onsubmit: e => { e.preventDefault(); if (q.value.trim()) send('go', { text: q.value }); } }, icon('search', 18), q)),
      h('div', { class: 'water' }, h('div', { class: 'sites' }, sites.map(s => h('a', { class: 'site', href: s.url, title: s.url }, h('span', {}, favicon(s.url, 32)), h('span', {}, s.title.split(/ [-|–—·] /)[0] || hostOf(s.url))))),
        h('div', { class: 'tally' }, blocked ? `${blocked.toLocaleString()} ads and trackers blocked so far` : '')));
    if (wallpaper) el.style.backgroundImage = `url("/wallpaper?${encodeURIComponent(wallpaper)}")`;
    root.replaceChildren(el);
  },
  async settings() {
    const i = await ask('q.about');
    const theme = Object.entries(THEMES).map(([k, t]) => { const p = h('i', { style: `background:linear-gradient(${t.sky});--w:linear-gradient(${t.sea})` }); return h('button', { class: 'theme', 'aria-pressed': String(S.theme === k), onclick: () => { set('theme', k); set('accent', ''); views.settings(); } }, p, h('b', {}, t.name)); });
    const accent = h('input', { type: 'color', value: S.accent || THEMES[S.theme].accent, 'aria-label': 'Accent colour', onchange: e => set('accent', e.target.value) });
    const rules = h('textarea', { spellcheck: false, placeholder: '||example.com^\nexample.com##.annoying-banner', 'aria-label': 'Your own blocking rules' }); rules.value = S.customRules;
    const panels = () => h('div', { class: 'set' }, S.panels.map((p, n) => h('div', {}, h('div', { class: 'row' }, favicon(p.url), p.name), act('Remove', () => { set('panels', S.panels.filter((_, k) => k !== n)); views.settings(); }))),
      (() => { const n = h('input', { type: 'text', placeholder: 'Name' }), u = h('input', { type: 'url', placeholder: 'https://' }); return h('div', {}, h('div', { class: 'row' }, n, u), act('Add', () => { if (n.value && /^https?:\/\/\S+$/.test(u.value)) { set('panels', [...S.panels, { name: n.value, url: u.value }]); views.settings(); } else u.focus(); })); })());
    frame('Settings',
      h('h2', {}, 'Look'), h('div', { class: 'themes' }, theme), h('div', { style: 'height:14px' }),
      h('div', { class: 'set' }, opt('Accent colour', '', accent), opt('Corners', 'From square to round', h('input', { type: 'range', min: 0, max: 18, value: S.radius, 'aria-label': 'Corner radius', oninput: e => { S.radius = +e.target.value; applyTheme(S); }, onchange: e => set('radius', +e.target.value) })),
        opt('Size', '', pick('density', [['cozy', 'Cosy'], ['compact', 'Compact']])), opt('Bookmarks bar', '', sw('bookmarksBar')), opt('Clock on the new tab page', '', sw('clock')),
        opt('New tab photo', S.wallpaper ? 'Using your own picture' : 'Use a picture instead of the horizon', h('div', { class: 'row' }, S.wallpaper && act('Remove', () => { set('wallpaper', ''); views.settings(); }), act('Choose picture', async () => { const r = await ask('wallpaper.pick'); if (r.ok) { S.wallpaper = r.name; views.settings(); } })))),
      h('h2', {}, 'Search and startup'),
      h('div', { class: 'set' }, opt('Search engine', '', pick('engine', i.engines)), opt('Reopen my tabs when I start Slipway', '', sw('restore')), opt('Default browser', i.isDefault ? 'Slipway is your default browser' : 'Opens Windows settings, where you can choose Slipway', act('Set as default', () => send('default')))),
      h('h2', {}, 'Privacy'),
      h('div', { class: 'set' }, opt('Block ads and trackers', `Filter lists last updated ${i.lists}`, sw('shields')), opt('Hide cookie banners', 'Also blocks the consent pop-ups themselves', sw('hideBanners')), opt('Block third-party cookies', 'Stops companies following you from site to site. Changing this takes effect the next time you start Slipway', sw('blockCookies')), opt('Protect against fingerprinting', 'Slightly changes what sites can measure about your PC, differently on each site', sw('fingerprint')), opt('Always use a secure connection', 'Tries https first, and falls back only if the site doesn’t have it', sw('httpsUpgrade')), opt('Skip tracking redirects', 'Goes straight to the real page instead of bouncing through a tracker', sw('debounce')),
        opt('Remove tracking tags from links', 'Strips things like utm_source and fbclid', sw('stripTracking')), opt('Ask sites not to sell my data', 'Sends the Global Privacy Control signal', sw('gpc')),
        h('div', { style: 'display:block' }, h('div', { style: 'margin-bottom:8px' }, 'Your own blocking rules', h('div', { class: 'd' }, 'One per line, in the same format uBlock Origin uses')), rules, h('div', { style: 'margin-top:8px' }, act('Save rules', () => set('customRules', rules.value)))),
        opt('Clear browsing data', 'History, cookies and cached files. You’ll be signed out of sites. Bookmarks and passwords stay.', act('Clear', async e => { const b = e.target; if (b.dataset.sure) { b.disabled = true; await ask('clear'); b.textContent = 'Cleared'; } else { b.dataset.sure = 1; b.textContent = 'Click again to clear'; } }))),
      h('h2', { id: 'gaming' }, 'Gaming and memory'),
      h('div', { class: 'set' }, opt('Game mode', 'When a game is fullscreen, background tabs pause and Slipway gives way to it. Tabs playing sound keep going.', sw('gameMode')), opt('Put unused tabs to sleep after', '', pick('sleepMins', [[5, '5 minutes'], [20, '20 minutes'], [60, '1 hour'], [0, 'Never']], Number)),
        opt('Memory limit', 'Unloads the tabs you haven’t used for longest', pick('ramCapMb', [[0, 'Off'], [1024, '1 GB'], [2048, '2 GB'], [4096, '4 GB'], [8192, '8 GB']], Number)), opt('Pop out videos when I change tabs', '', sw('autoPip'))),
      h('h2', {}, 'Side panel'), panels(),
      h('h2', {}, 'About'), h('div', { class: 'set' }, opt(`Slipway ${i.version}`, `Chromium engine ${i.engine}, kept up to date by Windows`, act('Check for updates', async e => { e.target.disabled = true; const r = await ask('update.check'); e.target.textContent = r.msg; }))));
    if (location.hash) document.querySelector(location.hash)?.scrollIntoView();
  },
  async history(q = '') {
    const box = h('input', { type: 'search', placeholder: 'Search history', value: q }), list = h('div');
    let before = 9e15, day = '';
    const more = async (fresh) => { if (fresh) { before = 9e15; day = ''; list.replaceChildren(); }
      const { items } = await ask('q.history', { q: box.value, before });
      for (const x of items) { const d = fmtDay(x.last); if (d !== day) { day = d; list.append(h('h2', {}, d), h('div', { class: 'list' })); }
        const row = h('a', { class: 'li', href: x.url, title: x.url }, h('time', {}, fmtTime(x.last)), favicon(x.url), h('span', { class: 'g' }, x.title || x.url, h('span', { class: 'u' }, hostOf(x.url))), h('button', { title: 'Remove from history', onclick: e => { e.preventDefault(); send('history.forget', { url: x.url }); row.remove(); } }, icon('stop', 13))); list.lastChild.append(row); }
      if (items.length) before = items.at(-1).last; else if (!list.children.length) list.append(h('p', { class: 'dim' }, box.value ? 'Nothing matches that.' : 'Pages you visit will show up here.'));
      btn.hidden = items.length < 150; };
    const btn = act('Show older', () => more());
    let t; box.oninput = () => { clearTimeout(t); t = setTimeout(() => more(true), 180); };
    frame('History', box, list, h('p', {}, btn)); more(true); box.focus();
  },
  async bookmarks() {
    const { roots } = await ask('q.bookmarks');
    const row = b => { const name = h('span', { class: 'g' }, b.title || b.url, b.url && h('span', { class: 'u' }, hostOf(b.url)));
      const el = h(b.url ? 'a' : 'div', { class: 'li', href: b.url }, b.url ? favicon(b.url) : icon('folder'), name, b.id > 2 && h('button', { title: 'Rename', onclick: e => { e.preventDefault(); const f = h('input', { type: 'text', value: b.title, class: 'g' }); name.replaceWith(f); f.focus(); f.select(); f.onclick = e => e.preventDefault(); const ok = () => { send('bookmark.rename', { id: b.id, title: f.value }); b.title = f.value; f.onblur = null; el.replaceWith(row(b)); }; f.onblur = ok; f.onkeydown = e => { if (e.key === 'Enter') ok(); }; } }, icon('gear', 14)),
        b.id > 2 && h('button', { title: 'Delete', onclick: async e => { e.preventDefault(); if (!b.url && b.kids.length && !e.currentTarget.dataset.sure) { e.currentTarget.dataset.sure = 1; name.append(h('span', { class: 'u' }, 'Deletes everything inside. Click again to confirm.')); return; } send('bookmark.delete', { id: b.id }); el.nextElementSibling?.classList.contains('in') && el.nextElementSibling.remove(); el.remove(); } }, icon('trash', 14)));
      return el; };
    const tree = l => l.flatMap(b => b.url ? row(b) : [row(b), h('div', { class: 'in' }, tree(b.kids))]);
    const f = h('input', { type: 'search', placeholder: 'Filter bookmarks' }), list = h('div', { class: 'list' }, tree(roots));
    f.oninput = () => { const q = f.value.toLowerCase(); list.querySelectorAll('a.li').forEach(a => a.hidden = !(a.textContent + a.href).toLowerCase().includes(q)); list.querySelectorAll('a.li').forEach(a => a.style.display = a.hidden ? 'none' : ''); };
    frame('Bookmarks', f, list);
  },
  async downloads() {
    const { items } = await ask('q.downloads');
    frame('Downloads', items.length ? h('div', { class: 'list' }, items.map(d => h('div', { class: 'li' }, h('time', {}, fmtTime(d.at)), icon('dl'), h('span', { class: 'g', title: d.path }, d.path.split(/[\\/]/).pop(), h('span', { class: 'u' }, d.state === 'done' ? hostOf(d.url) : d.state === 'active' ? 'Downloading' : 'Didn’t finish')), d.state === 'done' && h('button', { title: 'Show in folder', onclick: () => send('download.show', { id: d.id }) }, icon('folder'))))) : h('p', { class: 'dim' }, 'Files you download will show up here.'));
  },
  async passwords() {
    const { items } = await ask('q.passwords');
    const f = h('input', { type: 'search', placeholder: `Search ${items.length} saved login${items.length === 1 ? '' : 's'}` }), list = h('div', { class: 'list' });
    const draw = () => list.replaceChildren(...items.filter(x => (x.host + x.user).toLowerCase().includes(f.value.toLowerCase())).map(x => { const secret = h('code', {}, '••••••••');
      const show = async () => { if (secret.dataset.on) { delete secret.dataset.on; secret.textContent = '••••••••'; return; } const r = await ask('login.reveal', { cred: x.id }); if (r.pw !== undefined) { secret.textContent = r.pw; secret.dataset.on = 1; setTimeout(() => { delete secret.dataset.on; secret.textContent = '••••••••'; }, 30000); } };
      const del = h('button', { title: 'Delete', onclick: () => { if (del.dataset.sure) { send('login.delete', { cred: x.id }); items.splice(items.indexOf(x), 1); draw(); } else { del.dataset.sure = 1; del.title = 'Click again to delete'; del.style.color = '#ff6b5e'; } } }, icon('trash', 14));
      return h('div', { class: 'li' }, favicon(x.origin), h('span', { class: 'g' }, x.host, h('span', { class: 'u' }, x.user)), secret, h('button', { title: 'Show password', onclick: show }, icon('eye')), h('button', { title: 'Copy password', onclick: async e => { const b = e.currentTarget; const r = await ask('login.copy', { cred: x.id }); if (r.ok) { b.replaceChildren('✓'); setTimeout(() => b.replaceChildren(icon('copy')), 1200); } } }, icon('copy')), del); }));
    f.oninput = draw; draw();
    frame('Passwords', items.length ? [f, list] : h('p', { class: 'dim' }, 'Nothing saved yet. Slipway offers to save a password when you sign in to a site, or you can ', h('a', { href: '/import' }, 'import them from Brave'), '.'),
      h('h2', {}, 'Options'), h('div', { class: 'set' }, opt('Offer to save passwords', '', sw('savePasswords')), opt('Ask for Windows Hello before showing a password', 'Your PIN, fingerprint or face. Passwords are always encrypted to your Windows account.', sw('vaultLock'))));
  },
  async extensions() {
    const { items } = await ask('q.extensions');
    frame('Extensions', items.length ? h('div', { class: 'list' }, items.map(x => { const row = h('div', { class: 'li' }, extIcon(x.id, 20), h('span', { class: 'g' }, x.name), x.popup && act(x.small ? 'Open' : 'Options', () => send('ext.open', { ext: x.id })), h('input', { type: 'checkbox', class: 'sw', checked: x.enabled, 'aria-label': 'On', onchange: e => send('ext.enable', { ext: x.id, on: e.target.checked }) }), h('button', { title: 'Remove', onclick: () => { send('ext.remove', { ext: x.id }); row.remove(); } }, icon('trash', 14))); return row; })) : h('p', { class: 'dim' }, 'No extensions yet.'),
      h('div', { class: 'row', style: 'margin-top:18px' }, h('a', { class: 'act', href: '/import' }, 'Bring over from Brave'), act('Load from a folder', async () => { const r = await ask('ext.load'); if (r.err) alertNote(r.err); else if (r.ok) views.extensions(); })),
      h('p', { class: 'dim', style: 'margin-top:18px' }, 'Click an extension’s button in the toolbar to open it. The puzzle piece shows all of them and lets you choose which get a button. Extensions don’t update themselves, so import again to refresh them.'));
  },
  async import(into) {
    const { profiles, installed } = await ask('q.import');
    const body = h('div');
    const prof = h('select', { 'aria-label': 'Brave profile' }, profiles.map(p => h('option', { value: p.dir }, p.name)));
    const checks = [['bookmarks', 'Bookmarks', 'Folders stay as they are. Site icons come too.'], ['history', 'History', 'Makes the address bar suggest your usual sites straight away']].map(([k, l, d]) => [k, h('input', { type: 'checkbox', class: 'sw', checked: true, 'aria-label': l }), l, d]);
    const exts = h('div', { class: 'set' }), out = h('div');
    const loadExt = async () => { const { items } = await ask('q.braveext', { profile: prof.value }); exts.replaceChildren(...(items.length ? items.map(x => { const b = act(x.ok ? 'Add' : 'Too old to run', async () => { b.disabled = true; b.textContent = 'Adding'; const r = await ask('ext.import', { profile: prof.value, ext: x.id }); b.textContent = r.err ? 'Didn’t work' : 'Added'; if (r.err) b.title = r.err; }); b.disabled = !x.ok; return h('div', {}, x.name, b); }) : [h('div', { class: 'dim' }, 'No extensions in this profile.')])); };
    prof.onchange = loadExt;
    const go = act('Import', async () => { go.disabled = true; go.textContent = 'Importing'; const r = await ask('import.brave', { profile: prof.value, what: checks.filter(c => c[1].checked).map(c => c[0]) }); go.disabled = false; go.textContent = 'Import again';
      out.replaceChildren(h('div', { class: 'note' }, r.lines.map(l => h('div', {}, l)))); }, 'go');
    const pwOut = h('div');
    const pw = act('Choose the exported file', async () => { const r = await ask('import.csv'); if (r.none) return; if (r.err) return pwOut.replaceChildren(h('div', { class: 'note' }, r.err));
      const d = act('Delete the file', async () => { const k = await ask('import.csv.delete'); note.replaceChildren(k.ok ? 'The exported file is deleted.' : 'That file couldn’t be deleted. Please delete it yourself.'); }, 'go');
      const note = h('div', {}, h('p', { style: 'margin:8px 0 12px' }, 'The exported file is still on your PC, and anyone who opens it can read every password in it.'), d);
      pwOut.replaceChildren(h('div', { class: 'note' }, h('b', {}, `${r.added} password${r.added === 1 ? '' : 's'} imported`, r.updated ? `, ${r.updated} updated` : '', r.skipped ? `, ${r.skipped} skipped (no web address or empty)` : ''), note)); }, 'go');
    body.append(
      ...(profiles.length ? [h('h2', {}, 'Bookmarks and history'), h('div', { class: 'set' }, profiles.length > 1 ? opt('Brave profile', '', prof) : '', ...checks.map(([, c, l, d]) => opt(l, d, c)), h('div', {}, h('span', { class: 'dim' }, 'Nothing in Brave is changed.'), go)), out] : [h('p', { class: 'note' }, 'Brave wasn’t found on this PC, so only the password file option will work.')]),
      h('h2', {}, 'Passwords'), h('div', { class: 'set' }, h('div', { style: 'display:block' }, h('ol', {}, h('li', {}, 'In Brave, open ', h('code', { style: 'user-select:all' }, 'brave://password-manager/settings')), h('li', {}, 'Next to “Export passwords”, choose Download file and save it'), h('li', {}, 'Choose that file here')), h('p', { class: 'dim', style: 'margin:12px 0' }, 'They’re encrypted to your Windows account as they’re imported.'), pw, pwOut)),
      ...(profiles.length ? [h('h2', {}, 'Extensions'), exts] : []),
      h('p', { class: 'dim', style: 'margin-top:26px' }, 'Saved cards and signed-in sessions can’t be moved between browsers, so you’ll need to sign in to sites again.'));
    if (profiles.length) loadExt();
    if (into) into.replaceChildren(body); else frame('Import from Brave', body);
  },
  async welcome() {
    document.title = 'Welcome';
    const steps = [
      () => [h('h1', {}, 'Welcome to Slipway'), h('p', { class: 'dim', style: 'margin-bottom:26px' }, 'Pick a look. You can change everything later in Settings.'), h('div', { class: 'themes' }, Object.entries(THEMES).map(([k, t]) => h('button', { class: 'theme', 'aria-pressed': String(S.theme === k), onclick: () => { set('theme', k); draw(); } }, h('i', { style: `background:linear-gradient(${t.sky});--w:linear-gradient(${t.sea})` }), h('b', {}, t.name)))),
        h('h2', {}, 'Search with'), pick('engine', eng)],
      () => { const b = h('div'); views.import(b); return [h('h1', {}, 'Bring your things over'), b]; },
      () => [h('h1', {}, 'You’re ready'), h('p', { class: 'dim', style: 'margin-bottom:26px' }, 'Ads and trackers are already being blocked. If you’d like links from other apps to open here, make Slipway your default browser.'), act('Set as default', () => send('default'))],
    ];
    const eng = (await ask('q.about')).engines; let n = 0;
    const draw = () => { root.replaceChildren(h('div', { class: 'hello' }, steps[n](), h('div', { class: 'row', style: 'margin-top:36px' }, n > 0 && act('Back', () => { n--; draw(); }), act(n < 2 ? 'Next' : 'Start browsing', () => { if (n < 2) { n++; draw(); scrollTo(0, 0); } else { set('welcomed', true); send('go', { text: 'slipway://newtab' }); } }, 'go')))); };
    draw();
  },
};
const alertNote = m => root.querySelector('h1')?.after(h('div', { class: 'note' }, m));
addEventListener('hashchange', () => document.querySelector(location.hash || 'h1')?.scrollIntoView());
let started = false;
on.settings = () => { if (!started) { started = true; (views[page] ?? views.newtab)(); } };
send('ready');
