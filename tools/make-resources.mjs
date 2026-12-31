// Converts uBlock Origin's scriptlets and stand-in files into the format Brave's engine reads.
// Usage: node tools/make-resources.mjs <path to a uBlock checkout> lists/resources.json
import { readFileSync, writeFileSync } from 'node:fs';
import { pathToFileURL } from 'node:url';
const [, , ubo, out] = process.argv;
const load = p => import(pathToFileURL(`${ubo}/src/js/${p}`));
const { builtinScriptlets } = await load('resources/scriptlets.js');
const redirects = (await load('redirect-resources.js')).default;
const b64 = x => Buffer.from(x).toString('base64');
const list = v => v === undefined ? [] : Array.isArray(v) ? v : [v];
const res = [];
const taken = new Set();
for (const s of builtinScriptlets) {
  taken.add(s.name);
  res.push({ name: s.name, aliases: list(s.aliases), kind: { mime: s.name.endsWith('.fn') ? 'fn/javascript' : 'application/javascript' },
    content: b64(s.fn.toString()), dependencies: list(s.dependencies), ...(s.requiresTrust ? { permission: 1 } : {}) });
}
const mime = { js: 'application/javascript', css: 'text/css', gif: 'image/gif', png: 'image/png', html: 'text/html', json: 'application/json', mp3: 'audio/mp3', mp4: 'video/mp4', xml: 'text/xml', txt: 'text/plain' };
for (const [name, d] of redirects) {
  if (taken.has(name) || name.startsWith('click2load')) continue;
  const file = name === 'empty' ? 'empty' : name;
  res.push({ name, aliases: list(d.alias), kind: { mime: mime[name.split('.').pop()] ?? 'text/plain' }, content: readFileSync(`${ubo}/src/web_accessible_resources/${file}`).toString('base64') });
}
writeFileSync(out, JSON.stringify(res));
console.log(res.length, 'resources');
