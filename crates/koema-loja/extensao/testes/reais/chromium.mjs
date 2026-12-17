// The extension in a real Chromium-based browser (Brave here), headless, a throwaway profile.
// usage: node chromium.mjs [scratch folder]
import { createHash } from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { connect } from './cdp.mjs';
import { casos } from './casos.mjs';
import { fakeHome, makeCert, run, sleep, startServer, stop } from './comum.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const S = resolve(process.argv[2] ?? mkdtempSync(join(tmpdir(), 'koema-loja-chromium-')));
rmSync(S, { recursive: true, force: true }); mkdirSync(S, { recursive: true });
execFileSync(join(here, '../../empacotar.sh'), [join(S, 'pk')], { stdio: 'ignore' });
const ext = join(S, 'ext'); mkdirSync(ext);
execFileSync('unzip', ['-q', join(S, 'pk/loja-koemaos-chromium-1.0.0.zip'), '-d', ext]);
// an unpacked extension's id comes from its path
const id = [...createHash('sha256').update(ext).digest().subarray(0, 16)].map((b) => String.fromCharCode(97 + (b >> 4)) + String.fromCharCode(97 + (b & 15))).join('');

const { srv, hits, port } = await startServer(makeCert(S));
const fh = fakeHome(join(S, 'fh')), prof = join(S, 'prof'), dl = join(S, 'dl');
mkdirSync(join(prof, 'Default'), { recursive: true }); mkdirSync(dl);
// "always allow koema-loja: links from this extension", as the person's answer to the browser's question would be
writeFileSync(join(prof, 'Default/Preferences'), JSON.stringify({
  download: { default_directory: dl, prompt_for_download: false },
  protocol_handler: { allowed_origin_protocol_pairs: { [`chrome-extension://${id}`]: { 'koema-loja': true } } },
}));
const b = run('/usr/bin/brave', ['--headless=new', `--user-data-dir=${prof}`, '--remote-debugging-port=0', `--load-extension=${ext}`,
  '--disable-features=DisableLoadExtensionCommandLineSwitch', '--ignore-certificate-errors', '--host-resolver-rules=MAP * 127.0.0.1, EXCLUDE localhost',
  '--no-first-run', '--no-default-browser-check', '--disable-component-update', '--disable-background-networking', '--enable-logging=stderr', 'about:blank'], { env: fh.env });
let c, result;
try {
  let p; for (let i = 0; i < 100 && !p; i++) { await sleep(200); try { p = readFileSync(join(prof, 'DevToolsActivePort'), 'utf8').split('\n')[0]; } catch {} }
  c = await connect(p);
  await sleep(1500);
  const targets = await c.targets();
  const worker = targets.find((t) => t.type === 'service_worker' && t.url.includes(id));
  console.log(`NOTE extension id ${id}; worker: ${worker?.url ?? 'NOT RUNNING'}`);
  const page = await c.attach(targets.find((t) => t.type === 'page').targetId);
  const openedTabs = [];
  const d = {
    port, fh, dl, givesFirstAddress: true,
    go: (url) => { c.send('Page.navigate', { url }, page).catch(() => {}); },
    goMany: (urls) => urls.forEach((url) => c.send('Target.createTarget', { url }).then((r) => openedTabs.push(r.targetId)).catch(() => {})),
    helperTabs: async () => (await c.targets()).filter((x) => x.type === 'page' && /abrir\.html/.test(x.url)).length,
    async killWorker() {
      await c.send('ServiceWorker.enable', {}, page); await c.send('ServiceWorker.stopAllWorkers', {}, page); await sleep(800);
      const alive = (await c.targets()).some((x) => x.type === 'service_worker' && x.url.includes(id));
      return `service worker stopped by the DevTools: ${alive ? 'it is STILL running' : 'gone, to wake on the next event'}`;
    },
    async popup(body) {
      const { targetId } = await c.send('Target.createTarget', { url: `chrome-extension://${id}/src/popup.html` });
      const s = await c.attach(targetId); await sleep(800);
      try { return await c.evaluate(s, `(async () => { ${body} })()`); } finally { await c.send('Target.closeTarget', { targetId }); }
    },
  };
  result = await casos(d, 'chromium');
  const log = b.out.split('\n').filter((l) => /manifest|extension.*(error|warn)|Unrecognized/i.test(l));
  console.log('NOTE browser manifest warnings: ' + (log.length ? log.join(' | ').slice(0, 400) : 'none'));
  console.log('NOTE server saw: ' + hits.filter((h) => !h.startsWith('probe')).length + ' requests');
} finally { c?.close(); await stop(b); srv.close(); }
result?.done();
process.exit(process.exitCode ?? 0);
