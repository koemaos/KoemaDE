import assert from 'node:assert/strict';
import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { test } from 'node:test';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const read = (p) => readFileSync(join(root, p), 'utf8');
const m = JSON.parse(read('manifest.json'));

test('permissions: exactly the three, and nothing that reads pages', () => {
  assert.deepEqual([...m.permissions].sort(), ['contextMenus', 'downloads', 'storage']);
  for (const k of ['host_permissions', 'optional_permissions', 'optional_host_permissions', 'content_scripts', 'externally_connectable', 'web_accessible_resources', 'declarative_net_request', 'commands', 'chrome_url_overrides'])
    assert.equal(k in m, false, k);
  assert.equal(m.manifest_version, 3);
  assert.equal(m.incognito, 'not_allowed');
  assert.equal(m.browser_specific_settings.gecko.id, 'loja@koemaos.com.br');
  assert.deepEqual(m.browser_specific_settings.gecko.data_collection_permissions, { required: ['none'] });
  assert.ok(m.browser_specific_settings.gecko.strict_min_version && m.minimum_chrome_version);
});

test('strict CSP, no remote code, no markup from strings', () => {
  const csp = m.content_security_policy.extension_pages;
  assert.match(csp, /script-src 'self'/); assert.doesNotMatch(csp, /unsafe|\*|https?:|data:/);
  for (const f of readdirSync(join(root, 'src'))) {
    const t = read('src/' + f);
    assert.doesNotMatch(t, /innerHTML|outerHTML|insertAdjacentHTML|document\.write|\beval\(|new Function|importScripts|setTimeout\(\s*['"`]/, f);
    // no network of its own and no dynamic import; the only addresses written in code are juiz.js's patterns
    if (f.endsWith('.js')) assert.doesNotMatch(t, f === 'juiz.js' ? /import\s*\(|fetch\(|XMLHttpRequest|WebSocket/ : /import\s*\(|fetch\(|XMLHttpRequest|WebSocket|https?:\/\//, f);
    if (f.endsWith('.html')) { assert.doesNotMatch(t, /<script(?![^>]*\ssrc=)|\son\w+=|style=|https?:/i, f); }
  }
});

test('every file the manifest names exists, and the icons are drawn at 16 to 128', () => {
  for (const f of [...m.background.scripts, m.background.service_worker, m.action.default_popup, ...Object.values(m.icons), ...Object.values(m.action.default_icon)])
    assert.ok(existsSync(join(root, f)), f);
  assert.deepEqual(Object.keys(m.icons), ['16', '32', '48', '128']);
});

test('languages: same keys everywhere, and every key used exists', () => {
  const lang = (l) => JSON.parse(read(`_locales/${l}/messages.json`));
  const base = Object.keys(lang('pt_BR')).sort();
  for (const l of ['en', 'es']) assert.deepEqual(Object.keys(lang(l)).sort(), base, l);
  assert.equal(m.default_locale, 'pt_BR');
  const used = new Set();
  for (const f of ['manifest.json', ...readdirSync(join(root, 'src')).map((x) => 'src/' + x)])
    for (const x of read(f).matchAll(/__MSG_(\w+)__|data-i18n(?:-label)?="(\w+)"|\bt\('(\w+)'|getMessage\('(\w+)'|'(ajuda_ligado|ajuda_desligado)'/g)) used.add(x.slice(1).find(Boolean));
  for (const k of used) assert.ok(base.includes(k), `missing message ${k}`);
  assert.ok(used.size >= 15);
  for (const l of ['pt_BR', 'en', 'es']) assert.ok(lang(l).descricao.message.length <= 132, l);
});
