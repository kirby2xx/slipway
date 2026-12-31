// Fingerprint protection. The app calls this with a random number that changes every time Slipway starts.
// Readings that identify a computer get tiny changes that differ on every site, but stay the same within a site.
(seed => {
  const anc = location.ancestorOrigins, top = anc && anc.length ? anc[anc.length - 1] : location.origin;
  let h = seed >>> 0;
  for (const c of top) h = Math.imul(h ^ c.charCodeAt(0), 16777619) >>> 0;
  const rng = s => () => { s = s + 0x6D2B79F5 | 0; let t = Math.imul(s ^ s >>> 15, 1 | s); t = t + Math.imul(t ^ t >>> 7, 61 | t) ^ t; return (t ^ t >>> 14) >>> 0; };
  const names = new WeakMap(), nat = Function.prototype.toString;
  // Keep patched functions looking like the browser's own.
  const wrap = (o, k, f) => {
    const d = o && Object.getOwnPropertyDescriptor(o, k); if (!d) return;
    const key = d.get ? 'get' : 'value', old = d[key]; if (typeof old !== 'function') return;
    const n = new Proxy(old, { apply: (t, self, a) => f(t, self, a) }); names.set(n, old);
    Object.defineProperty(o, k, { ...d, [key]: n });
  };
  const ts = new Proxy(nat, { apply: (t, self, a) => Reflect.apply(t, names.get(self) || self, a) }); names.set(ts, nat);
  Function.prototype.toString = ts;
  const run = f => { try { f(); } catch (e) {} };
  const noise = px => { // Flip the lowest bit of a few pixels that aren't flat colour.
    let mix = h; for (let i = 0; i < px.length; i += Math.max(4, px.length >> 8)) mix = Math.imul(mix ^ px[i], 16777619) >>> 0;
    const r = rng(mix), n = Math.min(64, px.length >> 5);
    for (let k = 0; k < n; k++) { const i = (r() % (px.length >> 2)) * 4; if (px[i + 3] === 255 && (px[i] !== px[i + 4] || px[i + 1] !== px[i + 5])) px[i + r() % 3] ^= 1; }
  };
  run(() => {
    const C = CanvasRenderingContext2D.prototype, get = C.getImageData, put = C.putImageData, draw = C.drawImage;
    wrap(C, 'getImageData', (t, s, a) => { const d = Reflect.apply(t, s, a); if (d.width * d.height < 4e6 && d.data instanceof Uint8ClampedArray) noise(d.data); return d; });
    const copy = c => { if (!c.width || !c.height || c.width * c.height > 4e6) return c; try { const n = document.createElement('canvas'); n.width = c.width; n.height = c.height; const x = n.getContext('2d'); draw.call(x, c, 0, 0); const d = get.call(x, 0, 0, n.width, n.height); noise(d.data); put.call(x, d, 0, 0); return n; } catch (e) { return c; } };
    for (const k of ['toDataURL', 'toBlob']) wrap(HTMLCanvasElement.prototype, k, (t, s, a) => Reflect.apply(t, s instanceof HTMLCanvasElement ? copy(s) : s, a));
  });
  for (const G of [self.WebGLRenderingContext, self.WebGL2RenderingContext]) if (G) run(() => {
    wrap(G.prototype, 'getParameter', (t, s, a) => { const v = Reflect.apply(t, s, a); return v === null ? v : a[0] === 37445 ? 'Google Inc.' : a[0] === 37446 ? 'ANGLE (Direct3D11 vs_5_0 ps_5_0)' : v; });
    wrap(G.prototype, 'readPixels', (t, s, a) => { const r = Reflect.apply(t, s, a); if (a[6] instanceof Uint8Array) noise(a[6]); return r; });
  });
  run(() => {
    const done = new WeakSet(), k = 1 + (h % 1000) / 1e8;
    wrap(AudioBuffer.prototype, 'getChannelData', (t, s, a) => { const d = Reflect.apply(t, s, a); if (!done.has(d)) { done.add(d); for (let i = 0; i < d.length; i++) d[i] *= k; } return d; });
    for (const m of ['getFloatFrequencyData', 'getFloatTimeDomainData']) wrap(AnalyserNode.prototype, m, (t, s, a) => { Reflect.apply(t, s, a); for (let i = 0; i < a[0].length; i++) a[0][i] *= k; });
  });
  run(() => { const real = navigator.hardwareConcurrency, opts = [4, 6, 8, 12, 16].filter(n => n <= real); if (opts.length) { const v = opts[h % opts.length]; wrap(Navigator.prototype, 'hardwareConcurrency', (t, s, a) => { Reflect.apply(t, s, a); return v; }); } });
  run(() => wrap(Navigator.prototype, 'deviceMemory', (t, s, a) => { Reflect.apply(t, s, a); return 8; }));
})
