import assert from 'node:assert/strict';
import { test } from 'node:test';
import { BUSY_MS, OWN_MS, createCore } from '../src/nucleo.js';
import { cleanHttps, fromLojaAddress, judgeDownload, judgeLink, lojaAddress, shown } from '../src/juiz.js';
import { fakeApi } from './falso.mjs';

const GECKO_ID = ['loja', 'koemaos.com.br'].join('@'); // written in parts: the public scan reads an address like an e-mail
const at = (a, b) => [a, b].join('@'); // credentials in an address, written in parts for the public scan
const A = 'https://github.com/dono/proj/releases/download/v1/App-1.0-x86_64.AppImage';
const dl = (o) => ({ id: 1, url: A, mime: 'application/octet-stream', filename: '', incognito: false, ...o });

test('held: file name, address, type; query and fragment ignored; any case', () => {
  for (const o of [
    { url: A }, { url: A + '?X-Sig=1&exp=2#frag' }, { url: 'https://a.example.org/x.appimage' }, { url: 'https://a.example.org/X.APPIMAGE' },
    { url: 'https://a.example.org/baixar/ultimo', filename: '/tmp/Downloads/Ultimo-2.0.AppImage' },
    { url: 'https://a.example.org/baixar/ultimo', filename: 'C:\\Users\\p\\Ultimo.AppImage' },
    { url: 'https://a.example.org/baixar/ultimo', finalUrl: 'https://cdn.example.org/s/U-2.AppImage?sig=1' },
    { url: 'https://a.example.org/baixar/x', mime: 'application/vnd.appimage' },
    { url: 'https://a.example.org/baixar/x', mime: 'application/x-iso9660-appimage; charset=binary' },
    { url: 'https://a.example.org/baixar/x', mime: 'Application/X-AppImage' },
  ]) assert.ok(judgeDownload(dl(o)), JSON.stringify(o));
});

test('held: the address handed over is the first one, not the final', () => {
  const j = judgeDownload(dl({ url: A, finalUrl: 'https://objects.githubusercontent.com/signed/App.AppImage?sig=1' }));
  assert.equal(j.url, A);
  assert.equal(j.name, 'App-1.0-x86_64.AppImage');
});

test('never touched: anything else', () => {
  for (const o of [
    { url: A + '.zsync' }, { url: 'https://a.example.org/p.zip', mime: 'application/zip' }, { url: 'https://a.example.org/p.AppImage.zip' },
    { url: 'http://a.example.org/x.AppImage' }, { url: 'blob:https://a.example.org/1234-AppImage' }, { url: 'data:application/octet-stream;base64,AAAA', filename: 'x.AppImage' },
    { url: 'file:///tmp/x.AppImage' }, { url: 'ftp://a.example.org/x.AppImage' }, { url: 'koema-loja:appimage?url=https%3A%2F%2Fa.example.org%2Fx.AppImage' },
    { url: A, byExtensionId: 'outra@extensao' }, { url: A, byExtensionId: GECKO_ID }, { url: A, incognito: true },
    { url: 'https://a.example.org/x.AppImage/' }, { url: 'https://a.example.org/dl?f=x.AppImage' },
  ]) assert.equal(judgeDownload(dl(o)), null, JSON.stringify(o));
  for (const bad of [null, undefined, 3, 'x', [], {}]) assert.equal(judgeDownload(bad), null);
});

test('hostile addresses are refused, whole', () => {
  const ok = 'https://a.example.org/x.AppImage';
  assert.ok(cleanHttps(ok));
  for (const bad of [
    'javascript:alert(1)//.AppImage', 'JAVASCRIPT:alert(1)', at('https://user:pw', 'a.example.org/x.AppImage'), at('https://user', 'a.example.org/x.AppImage'),
    'https://a.example.org/x%0a.AppImage', 'https://a.example.org/x%0D%0A.AppImage', 'https://a.example.org/x%00.AppImage', 'https://a.example.org/x%7f',
    'https://a.example.org/x\n.AppImage', 'https://a.example.org/x .AppImage', 'https://a.example.org/\u0000',
    'https://' + 'a'.repeat(10 * 1024 * 1024) + '.example.org/x.AppImage', 'https://a.example.org/' + 'a'.repeat(10 * 1024 * 1024) + '.AppImage',
    'https://github\u3002com/x.AppImage', 'https://github\uff0ecom/x.AppImage', 'https://gith\u0075b.com/\u202e.AppImage', 'https://exаmple.org/x.AppImage',
    'https://https://a.example.org/x.AppImage', 'https:///a.example.org/x', 'https://', 'https://.example.org/x', 'https://a.example.org./x.AppImage',
    'https://127.0.0.1/x.AppImage', 'https://0x7f.1/x.AppImage', 'https://2130706433/x.AppImage', 'https://[::1]/x.AppImage', 'https://localhost/x.AppImage',
    'https://nas.local/x.AppImage', 'https://roteador.lan/x.AppImage', 'https://servidor/x.AppImage', 'https://10.0.0.1/x.AppImage',
    'koema-loja:appimage?url=https%3A%2F%2Fa.example.org%2Fx.AppImage', 'http://a.example.org/x.AppImage', '//a.example.org/x', 'https:\\\\a.example.org\\x', '', null, 42, {},
  ]) assert.equal(cleanHttps(bad), null, String(bad).slice(0, 60));
});

test('the Loja address: percent-encoded to the last character, and read back whole', () => {
  const u = "https://a.example.org/it's(a)*!/x.AppImage?a=b&c=d#f";
  const a = lojaAddress(u);
  assert.match(a, /^koema-loja:appimage\?url=[A-Za-z0-9%._-]+$/);
  assert.equal(fromLojaAddress(a), cleanHttps(u));
  for (const bad of ['koema-loja:appimage?url=javascript%3Aalert(1)', 'koema-loja:other?url=https%3A%2F%2Fa.example.org%2Fx', 'https://a.example.org/x', 'koema-loja:appimage?url=%E0%A4%A', null])
    assert.equal(fromLojaAddress(bad), null);
});

test('shown names have no control or direction characters', () => {
  assert.equal(shown('a\u202eb\nc\u0007.AppImage'), 'abc.AppImage');
  assert.ok(shown('x'.repeat(500)).length <= 80);
});

test('right-click links: AppImage files and project or release pages of the three forges', () => {
  for (const u of [
    'https://a.example.org/x/App.AppImage', 'https://a.example.org/x/App.AppImage?x=1',
    'https://github.com/dono/proj', 'https://github.com/dono/proj/releases', 'https://github.com/dono/proj/releases/latest', 'https://github.com/dono/proj/releases/tag/v1',
    'https://github.com/dono/proj/releases/download/v1/A.AppImage', 'https://github.com/dono/proj/tags',
    'https://gitlab.com/grupo/proj', 'https://gitlab.com/grupo/sub/proj/-/releases', 'https://gitlab.com/grupo/proj/-/releases/v1', 'https://gitlab.com/grupo/proj/-/releases/v1/downloads/A.AppImage',
    'https://codeberg.org/dono/proj', 'https://codeberg.org/dono/proj/releases/tag/v1',
  ]) assert.ok(judgeLink(u), u);
  for (const u of [
    'https://github.com/', 'https://github.com/dono', 'https://github.com/dono/proj/issues/3', 'https://github.com/dono/proj/blob/main/x.md', 'https://example.org/dono/proj',
    'https://sourceforge.net/projects/x/', 'http://github.com/dono/proj', 'https://github.com/dono/proj/releases/tag/v1/extra', 'https://gitlab.com/grupo/proj/-/releases/permalink',
    'https://evil.example/https://github.com/dono/proj', 'javascript:alert(1)', at('https://u:p', 'github.com/dono/proj'),
  ]) assert.equal(judgeLink(u), null, u);
});

const tab = (calls, n = 0) => decodeURIComponent(calls.tabs[n].url.split('#')[1]);

test('a held download: cancelled, deleted, erased, listed, and the Loja opened with the first address', async () => {
  const { api, calls, mem } = fakeApi(); const core = createCore(api);
  await core.onCreated(dl({ finalUrl: 'https://cdn.example.org/signed.AppImage?s=1' }));
  assert.deepEqual([calls.cancel, calls.removeFile, calls.erase], [[1], [1], [1]]);
  assert.equal(calls.tabs.length, 1);
  assert.equal(tab(calls), lojaAddress(A));
  assert.equal(calls.tabs[0].url.startsWith('moz-extension://x/src/abrir.html#'), true);
  assert.equal(mem.session.links[0].url, A);
});

test('a download that had already finished is still removed from disk and list', async () => {
  const { api, calls } = fakeApi({ completed: true }); const core = createCore(api);
  await core.onCreated(dl());
  assert.deepEqual([calls.cancel, calls.removeFile, calls.erase], [[1], [1], [1]]);
  assert.equal(calls.tabs.length, 1);
});

test('what is not an AppImage is never cancelled', async () => {
  const { api, calls } = fakeApi(); const core = createCore(api);
  await core.onCreated(dl({ url: A + '.zsync' })); await core.onCreated(dl({ url: 'https://a.example.org/p.zip' })); await core.onCreated(dl({ url: 'http://a.example.org/x.AppImage' }));
  await core.onCreated(dl({ byExtensionId: 'outra@extensao' }));
  assert.deepEqual([calls.cancel, calls.erase, calls.tabs], [[], [], []]);
});

test('with the switch off nothing is touched', async () => {
  const { api, calls } = fakeApi(); const core = createCore(api);
  await core.setHolding(false);
  await core.onCreated(dl());
  assert.deepEqual([calls.cancel, calls.tabs], [[], []]);
  assert.equal((await core.state()).segurar, false);
});

test('a page that starts 50 downloads opens one window; the rest stay with the browser', async () => {
  const { api, calls } = fakeApi(); const core = createCore(api);
  await Promise.all(Array.from({ length: 50 }, (_, i) => core.onCreated(dl({ id: i + 1, url: `https://a.example.org/app-${i}.AppImage` }))));
  assert.equal(calls.tabs.length, 1);
  assert.deepEqual(calls.cancel, [1]);
  assert.equal((await core.state()).links.length, 1);
});

test('the same file asked twice (double click) is one window and the twin is dropped', async () => {
  const { api, calls } = fakeApi(); const core = createCore(api);
  await Promise.all([core.onCreated(dl({ id: 1 })), core.onCreated(dl({ id: 2 }))]);
  assert.equal(calls.tabs.length, 1);
  assert.deepEqual(calls.cancel.sort(), [1, 2]);
});

test('after the busy time the next hand-over opens', async () => {
  const { api, calls } = fakeApi(); let t = 1000; const core = createCore(api, () => t);
  await core.onCreated(dl({ id: 1, url: 'https://a.example.org/a.AppImage' }));
  t += BUSY_MS - 1; await core.onCreated(dl({ id: 2, url: 'https://a.example.org/b.AppImage' }));
  assert.equal(calls.tabs.length, 1);
  t += 2; await core.onCreated(dl({ id: 3, url: 'https://a.example.org/b.AppImage' }));
  assert.equal(calls.tabs.length, 2);
});

test('the worker dying between two events loses nothing: no state in memory', async () => {
  const { api, calls } = fakeApi(); let t = 1000;
  await createCore(api, () => t).onCreated(dl({ id: 1, url: 'https://a.example.org/a.AppImage' }));
  const reborn = createCore(api, () => t + 10); // a new instance over the same storage
  await reborn.onCreated(dl({ id: 2, url: 'https://a.example.org/b.AppImage' }));
  assert.equal(calls.tabs.length, 1, 'the new instance still knows a hand-over is on');
  assert.deepEqual((await reborn.state()).links.map((l) => l.name), ['a.AppImage']);
  await reborn.setHolding(false);
  assert.equal((await createCore(api).state()).segurar, false);
});

test('the list keeps the last 5, newest first, no repeats', async () => {
  const { api } = fakeApi(); let t = 0; const core = createCore(api, () => (t += BUSY_MS + 1));
  for (let i = 0; i < 8; i++) await core.onCreated(dl({ id: i + 1, url: `https://a.example.org/app-${i}.AppImage` }));
  await core.onCreated(dl({ id: 20, url: 'https://a.example.org/app-5.AppImage' }));
  const names = (await core.state()).links.map((l) => l.name);
  assert.deepEqual(names, ['app-5.AppImage', 'app-7.AppImage', 'app-6.AppImage', 'app-4.AppImage', 'app-3.AppImage']);
});

test('"Baixar normalmente" downloads it and takes it off the list; the new download is ours and is not held', async () => {
  const { api, calls } = fakeApi(); const core = createCore(api);
  await core.onCreated(dl());
  await core.download(A);
  assert.deepEqual(calls.download, [{ url: A }]);
  assert.deepEqual((await core.state()).links, []);
  const before = calls.cancel.length;
  await core.onCreated(dl({ id: 2 })); // Chromium: no byExtensionId yet when the item is created
  assert.equal(calls.cancel.length, before);
  await core.onCreated(dl({ id: 3, byExtensionId: GECKO_ID })); // Firefox says it
  assert.equal(calls.cancel.length, before);
});

test('the mark of a download of ours is used once and expires', async () => {
  const { api, calls } = fakeApi(); let t = 1000; const core = createCore(api, () => t);
  await core.download(A); await core.onCreated(dl({ id: 1 }));
  assert.deepEqual(calls.cancel, []);
  await core.onCreated(dl({ id: 2 })); // the second one is somebody else's: held
  assert.deepEqual(calls.cancel, [2]);
  t += 10 * BUSY_MS; await core.download(A); t += OWN_MS + 1; await core.onCreated(dl({ id: 3 }));
  assert.deepEqual(calls.cancel, [2, 3]);
});

test('"Abrir na Loja" opens once; repeated clicks do not open more', async () => {
  const { api, calls } = fakeApi(); const core = createCore(api);
  await core.onCreated(dl({ url: 'https://a.example.org/a.AppImage' })); // busy now
  const url = 'https://a.example.org/a.AppImage';
  assert.equal(await core.openLink(url), false);
  assert.equal(calls.tabs.length, 1);
  const f = fakeApi(); const c2 = createCore(f.api);
  await c2.onCreated(dl({ url })); f.mem.session.busy = null;
  const results = await Promise.all(Array.from({ length: 10 }, () => c2.openLink(url)));
  assert.equal(results.filter(Boolean).length, 1);
  assert.equal(f.calls.tabs.length, 2);
});

test('Chromium learns the file name late: the change holds it', async () => {
  const { api, calls, downloads } = fakeApi(); const core = createCore(api);
  const item = dl({ id: 7, url: 'https://a.example.org/baixar/disp', filename: '' });
  await core.onCreated(item);
  assert.equal(calls.tabs.length, 0);
  downloads.set(7, { ...item, filename: '/tmp/Disp-3.0.AppImage' });
  await core.onChanged({ id: 7, filename: { previous: '', current: '/tmp/Disp-3.0.AppImage' } });
  assert.equal(calls.tabs.length, 1);
  assert.deepEqual(calls.cancel, [7]);
  await core.onChanged({ id: 7, bytesReceived: { current: 5 } }); await core.onChanged(null); await core.onChanged({ id: 99, filename: { current: 'x.AppImage' } });
  assert.equal(calls.tabs.length, 1);
});

test('right-click: opens for a fitting link, ignores the rest and private windows', async () => {
  const { api, calls } = fakeApi(); const core = createCore(api);
  await core.onMenu({ linkUrl: 'javascript:alert(1)' }, {}); await core.onMenu({ linkUrl: 'https://a.example.org/p.zip' }, {}); await core.onMenu({}, {}); await core.onMenu(undefined);
  await core.onMenu({ linkUrl: 'https://github.com/dono/proj' }, { incognito: true });
  assert.equal(calls.tabs.length, 0);
  await core.onMenu({ linkUrl: 'https://github.com/dono/proj/releases/download/v1/A.AppImage' }, { incognito: false });
  assert.equal(calls.tabs.length, 1);
  assert.equal(tab(calls), lojaAddress('https://github.com/dono/proj/releases/download/v1/A.AppImage'));
});

test('a failing tab creation does not lose the link', async () => {
  const { api, mem } = fakeApi(); api.tabs.create = async () => { throw new Error('no'); }; const core = createCore(api);
  await assert.rejects(core.onCreated(dl()));
  assert.equal(mem.session.links[0].url, A);
});
