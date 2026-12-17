// Pictures of the popup (light, dark, empty, with links, text at 150%), taken headless from the packaged extension.
// usage: node fotos.mjs PASTA_DE_SAIDA [pasta de trabalho]
import { createHash } from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { connect } from './cdp.mjs';
import { fakeHome, run, sleep, stop } from './comum.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const out = resolve(process.argv[2]); mkdirSync(out, { recursive: true });
const S = resolve(process.argv[3] ?? mkdtempSync(join(tmpdir(), 'koema-loja-fotos-')));
rmSync(S, { recursive: true, force: true }); mkdirSync(S, { recursive: true });
execFileSync(join(here, '../../empacotar.sh'), [join(S, 'pk')], { stdio: 'ignore' });
const ext = join(S, 'ext'); mkdirSync(ext);
execFileSync('unzip', ['-q', join(S, 'pk/loja-koemaos-chromium-1.0.0.zip'), '-d', ext]);
const id = [...createHash('sha256').update(ext).digest().subarray(0, 16)].map((b) => String.fromCharCode(97 + (b >> 4)) + String.fromCharCode(97 + (b & 15))).join('');
const fh = fakeHome(join(S, 'fh')), prof = join(S, 'prof');
const b = run('/usr/bin/brave', ['--headless=new', `--user-data-dir=${prof}`, '--remote-debugging-port=0', `--load-extension=${ext}`,
  '--disable-features=DisableLoadExtensionCommandLineSwitch', '--host-resolver-rules=MAP * 127.0.0.1, EXCLUDE localhost', '--no-first-run',
  '--no-default-browser-check', '--disable-component-update', '--disable-background-networking', '--force-device-scale-factor=2', 'about:blank'], { env: fh.env });
const links = [
  { url: 'https://github.com/dono/proj/releases/download/v1/Aplicativo-Exemplo-1.4.2-x86_64.AppImage', name: 'Aplicativo-Exemplo-1.4.2-x86_64.AppImage', at: 3 },
  { url: 'https://codeberg.org/autor/leitor/releases/download/v2/Leitor-2.0.AppImage', name: 'Leitor-2.0.AppImage', at: 2 },
  { url: 'https://downloads.exemplo.org.br/editor/Editor-de-Imagens-nome-bem-longo-para-ver-o-corte-do-texto-5.1.AppImage', name: 'Editor-de-Imagens-nome-bem-longo-para-ver-o-corte-do-texto-5.1.AppImage', at: 1 },
];
try {
  let p; for (let i = 0; i < 100 && !p; i++) { await sleep(200); try { p = readFileSync(join(prof, 'DevToolsActivePort'), 'utf8').split('\n')[0]; } catch {} }
  const c = await connect(p); await sleep(1500);
  const { targetId } = await c.send('Target.createTarget', { url: `chrome-extension://${id}/src/popup.html` });
  const s = await c.attach(targetId); await c.send('Page.enable', {}, s);
  const shot = async (name, { dark, withLinks, zoom }) => {
    await c.evaluate(s, `(async () => { await chrome.storage.session.set({ links: ${withLinks ? JSON.stringify(links) : '[]'} }); document.documentElement.style.fontSize = '${zoom ? 150 : 100}%'; })()`);
    await c.send('Page.reload', {}, s); await sleep(700);
    await c.evaluate(s, `document.documentElement.style.fontSize = '${zoom ? 150 : 100}%'`);
    await c.send('Emulation.setDeviceMetricsOverride', { width: zoom ? 640 : 440, height: 1400, deviceScaleFactor: 2, mobile: false }, s);
    await c.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: dark ? 'dark' : 'light' }] }, s);
    await sleep(500);
    const r = await c.evaluate(s, `(() => { const b = document.body.getBoundingClientRect(); return { w: Math.ceil(b.width), h: Math.ceil(b.height) }; })()`);
    const { data } = await c.send('Page.captureScreenshot', { format: 'png', clip: { x: 0, y: 0, width: r.w, height: r.h, scale: 1 } }, s);
    writeFileSync(join(out, name), Buffer.from(data, 'base64')); console.log('wrote', name, r);
  };
  await shot('popup-escuro-com-links.png', { dark: true, withLinks: true });
  await shot('popup-claro-com-links.png', { dark: false, withLinks: true });
  await shot('popup-escuro-vazio.png', { dark: true, withLinks: false });
  await shot('popup-claro-vazio.png', { dark: false, withLinks: false });
  await shot('popup-claro-texto-150.png', { dark: false, withLinks: true, zoom: true });
  await shot('popup-escuro-texto-150.png', { dark: true, withLinks: true, zoom: true });
  c.close();
} finally { await stop(b); }
process.exit(0);
