// Theme, icons and the bridge to the app. Used by the toolbar, popups and Slipway's own pages.
const THEMES = {
  dusk:  { name: 'Dusk',  dark: true,  frame: '#1b2433', bar: '#273348', field: '#1d2738', card: '#222d40', text: '#edf0f6', dim: '#9aa8bf', line: '#3a4860', accent: '#ff8157', sky: ['#1a2338', '#48456a', '#d9785a'], sea: ['#2b3350', '#151d2c'] },
  fog:   { name: 'Fog',   dark: false, frame: '#d7dfe2', bar: '#f4f7f7', field: '#e4eaeb', card: '#ffffff', text: '#1a282e', dim: '#566870', line: '#c9d3d6', accent: '#0b7285', sky: ['#cfdde2', '#e2eaea', '#f6efe2'], sea: ['#b9ccd2', '#d9e3e5'] },
  abyss: { name: 'Abyss', dark: true,  frame: '#000000', bar: '#101316', field: '#1a1e22', card: '#121518', text: '#f0f3f5', dim: '#8d979f', line: '#282e34', accent: '#53b4ff', sky: ['#000000', '#04101c', '#0d3557'], sea: ['#061a2c', '#000000'] },
  kelp:  { name: 'Kelp',  dark: true,  frame: '#12231c', bar: '#1d362b', field: '#14281f', card: '#193025', text: '#ecf3e6', dim: '#98b0a0', line: '#2f4d3f', accent: '#cfe460', sky: ['#10241f', '#1f5146', '#a9bf63'], sea: ['#1a4238', '#0c1914'] },
  flare: { name: 'Flare', dark: true,  frame: '#351320', bar: '#4e1e2c', field: '#391622', card: '#451a27', text: '#fdeee6', dim: '#d0a2a0', line: '#6b3140', accent: '#ffb545', sky: ['#33122a', '#93304a', '#ffa552'], sea: ['#6b2440', '#240c17'] },
};
const PATHS = {
  back: 'M10 3 5 8l5 5', fwd: 'm6 3 5 5-5 5', reload: 'M13 8a5 5 0 1 1-1.6-3.7M13 2v3h-3', stop: 'm4 4 8 8M12 4l-8 8', plus: 'M8 3v10M3 8h10', menu: 'M3 4.5h10M3 8h10M3 11.5h10',
  shield: 'M8 1.8 13 3.6v4c0 3.2-2.1 5.4-5 6.6-2.9-1.2-5-3.4-5-6.6v-4z', star: 'm8 2 1.8 3.8 4.2.6-3 2.9.7 4.1L8 11.5l-3.7 1.9.7-4.1-3-2.9 4.2-.6z', key: 'M10.5 9a3.2 3.2 0 1 0-3-2.1L2.5 12v1.8h2.2v-1.6h1.6v-1.6h1.2l.9-.9c.6.2 1.4.3 2.1.3zM11 5.4h.01',
  pip: 'M2.5 3.5h11v9h-11zM8.5 8h5v4.5h-5z', dl: 'M8 2.5v7.5M4.8 7 8 10.2 11.2 7M3 13.2h10', panel: 'M2.5 3h11v10h-11zM9.8 3v10', game: 'M5 6.8v2.4M3.8 8h2.4M10.4 7.2h.01M12 8.8h.01M4.7 4h6.6c2 0 3 2.2 3.2 5.6.1 1.7-.6 2.4-1.5 2.4-1.4 0-1.7-2-3-2H6c-1.3 0-1.6 2-3 2-.9 0-1.6-.7-1.5-2.4C1.700 6.2 2.700 4 4.7 4z',
  mute: 'M7.5 3 4.500 5.800H2.500v4.400h2L7.500 13zM10.500 6.300l3 3.400M13.500 6.300l-3 3.400', sound: 'M7.500 3 4.500 5.800H2.500v4.400h2L7.500 13zM10 6a3 3 0 0 1 0 4M11.800 4.200a5.500 5.500 0 0 1 0 7.600', folder: 'M2 4h4l1.500 1.500H14v7H2z', globe: 'M8 2a6 6 0 1 0 0 12A6 6 0 0 0 8 2zM2 8h12M8 2c2.200 2 2.200 10 0 12M8 2c-2.200 2-2.200 10 0 12',
  search: 'M7 2.500a4.500 4.500 0 1 0 0 9 4.500 4.500 0 0 0 0-9zM10.300 10.300 14 14', gear: 'M8 5.800a2.200 2.200 0 1 0 0 4.400 2.200 2.200 0 0 0 0-4.400zM8 1.800v2M8 12.200v2M1.800 8h2M12.200 8h2M3.600 3.600 5 5M11 11l1.400 1.400M12.400 3.600 11 5M5 11l-1.400 1.400', clock: 'M8 2a6 6 0 1 0 0 12A6 6 0 0 0 8 2zM8 4.800V8l2.200 1.500', lock: 'M4 7h8v6.500H4zM5.500 7V5a2.500 2.500 0 0 1 5 0v2', warn: 'M8 2.500 14.200 13.500H1.800zM8 6.500v3.500M8 11.800h.01',
  min: 'M3 8h10', max: 'M3.500 3.500h9v9h-9z', restore: 'M3.500 5.500h7v7h-7zM5.500 5.500v-2h7v7h-2', trash: 'M3 4.500h10M6 4.500V3h4v1.500M4.500 4.500l.5 9h6l.5-9', moon: 'M13 9.500A5.500 5.500 0 1 1 6.500 3a4.500 4.500 0 0 0 6.500 6.500z', puzzle: 'M3 5h3a1.500 1.500 0 1 1 3 0h3.500v3.200a1.500 1.500 0 1 0 0 2.600V13.500H3z', eye: 'M1.500 8S4 3.800 8 3.800 14.500 8 14.500 8 12 12.200 8 12.200 1.500 8 1.500 8zM8 6.200a1.800 1.800 0 1 0 0 3.600 1.800 1.800 0 0 0 0-3.600z', copy: 'M5.500 5.500h8v8h-8zM3.500 10.500h-1v-8h8v1', incog: 'M2 8h12M4 8l1-4.500h6L12 8M4.800 9.800a1.700 1.700 0 1 0 0 3.400 1.700 1.700 0 0 0 0-3.400zM11.200 9.800a1.700 1.700 0 1 0 0 3.400 1.700 1.700 0 0 0 0-3.400zM6.500 11.300h3', up: 'M8 2a6 6 0 1 0 0 12A6 6 0 0 0 8 2zM8 11V5.500M5.600 7.800 8 5.400l2.400 2.400', ext: 'M6 3H3v10h10v-3M9 3h4v4M13 3 7.500 8.500',
};
function icon(name, size = 16) {
  const s = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  for (const [k, v] of Object.entries({ viewBox: '0 0 16 16', width: size, height: size, fill: 'none', stroke: 'currentColor', 'stroke-width': 1.4, 'stroke-linecap': 'round', 'stroke-linejoin': 'round', 'aria-hidden': 'true' })) s.setAttribute(k, v);
  const p = document.createElementNS('http://www.w3.org/2000/svg', 'path');
  p.setAttribute('d', PATHS[name]); s.append(p);
  return s;
}
// Builds elements from data. Text always goes in as text, never as HTML.
function h(tag, props = {}, ...kids) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (v === undefined || v === null || v === false) continue;
    if (k.startsWith('on')) el.addEventListener(k.slice(2), v);
    else if (k === 'class') el.className = v;
    else if (k === 'style') el.style.cssText = v;
    else if (k in el && k !== 'list' && !k.startsWith('aria')) el[k] = v;
    else el.setAttribute(k, v);
  }
  el.append(...kids.flat(9).filter(k => k !== null && k !== undefined && k !== false));
  return el;
}
const hostOf = u => { try { return new URL(u).host } catch { return '' } };
function favicon(url, size = 16) {
  const wrap = h('span', { class: 'fav', style: `width:${size}px;height:${size}px` });
  const host = hostOf(url);
  if (!host || host === 'slipway.localhost') { wrap.append(icon('globe', size)); return wrap; }
  const img = h('img', { src: `/icon?h=${encodeURIComponent(hostOf(url).replace(/:\d+$/, ''))}`, width: size, height: size, alt: '', draggable: false });
  img.onerror = () => { const l = host.replace(/^www\./, '')[0].toUpperCase(); wrap.replaceChildren(h('i', { style: `font-size:${size * .62}px` }, l)); };
  wrap.append(img);
  return wrap;
}
function extIcon(id, size = 16) {
  const wrap = h('span', { class: 'fav', style: `width:${size}px;height:${size}px` });
  const img = h('img', { src: `/exticon?id=${id}`, width: size, height: size, alt: '', draggable: false });
  img.onerror = () => wrap.replaceChildren(icon('puzzle', size)); wrap.append(img);
  return wrap;
}
// --- bridge
const app = window.chrome.webview;
const send = (c, data = {}) => app.postMessage({ ...data, c });
let asks = 0; const waiting = new Map();
const ask = (c, data = {}) => new Promise(r => { const id = ++asks; waiting.set(id, r); send(c, { ...data, id }); });
const on = {};
app.addEventListener('message', e => {
  const m = e.data;
  if (m.re) { waiting.get(m.re)?.(m.data); waiting.delete(m.re); return; }
  if (m.t === 'settings') applyTheme(m.settings);
  on[m.t]?.(m);
});
// --- theme
function lum(hex) { const c = [1, 3, 5].map(i => parseInt(hex.slice(i, i + 2), 16) / 255).map(v => v <= .04 ? v / 12.92 : ((v + .055) / 1.055) ** 2.4); return .2126 * c[0] + .7152 * c[1] + .0722 * c[2]; }
let S = {};
function applyTheme(s) {
  S = s;
  const t = THEMES[s.theme] ?? THEMES.dusk;
  const accent = /^#[0-9a-f]{6}$/i.test(s.accent) ? s.accent : t.accent;
  const r = document.documentElement;
  for (const k of ['frame', 'bar', 'field', 'card', 'text', 'dim', 'line']) r.style.setProperty('--' + k, t[k]);
  r.style.setProperty('--accent', accent);
  r.style.setProperty('--on-accent', lum(accent) > .3 ? '#14181d' : '#ffffff');
  r.style.setProperty('--r', s.radius + 'px');
  t.sky.forEach((c, i) => r.style.setProperty('--sky' + i, c));
  t.sea.forEach((c, i) => r.style.setProperty('--sea' + i, c));
  r.style.colorScheme = t.dark ? 'dark' : 'light';
  r.dataset.density = s.density;
  return t;
}
const click = f => ({ onclick: f });
