(() => {
  const r = document.documentElement, b = document.body;
  if (!b) return null;
  // Let the page shrink to its natural width for a moment, then read its size.
  const was = r.style.width; r.style.width = 'max-content';
  const w = Math.max(r.getBoundingClientRect().width, b.getBoundingClientRect().width); r.style.width = was;
  const s = getComputedStyle(b), h = Math.max(r.getBoundingClientRect().height, b.getBoundingClientRect().height + parseFloat(s.marginTop) + parseFloat(s.marginBottom));
  return w < 40 || h < 20 ? null : [w, h];
})()
