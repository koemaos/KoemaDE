// The extension in a real Firefox, headless, a throwaway profile, driven through Marionette.
// The package is installed as a temporary add-on (a release Firefox only keeps signed ones).
// usage: node firefox.mjs [scratch folder]
import { execFileSync } from 'node:child_process';
import { copyFileSync, mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { casos } from './casos.mjs';
import { fakeHome, makeCert, sleep, startServer, stop } from './comum.mjs';
import { UUID, freePort, marionette, startFirefox, writeProfile } from './marionette.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const S = resolve(process.argv[2] ?? mkdtempSync(join(tmpdir(), 'koema-loja-firefox-')));
rmSync(S, { recursive: true, force: true }); mkdirSync(S, { recursive: true });
execFileSync(join(here, '../../empacotar.sh'), [join(S, 'pk')], { stdio: 'ignore' });
const xpi = join(S, 'loja.xpi');
copyFileSync(join(S, 'pk/loja-koemaos-firefox-1.0.0.zip'), xpi);

const cert = makeCert(S);
const { srv, hits, port } = await startServer(cert);
const fh = fakeHome(join(S, 'fh')), prof = join(S, 'prof'), dl = join(S, 'dl'), mport = await freePort();
writeProfile(prof, { dl, mport, certFile: cert.ca });
const f = startFirefox({ profile: prof, env: fh.env, mport });
let result;
try {
  const c = await marionette(mport);
  await c.send('WebDriver:NewSession', { capabilities: {} });
  console.log(`NOTE add-on installed as ${(await c.send('Addon:Install', { path: xpi, temporary: true })).value}`);
  await sleep(1500);
  const home = `https://github.com:${port}/pagina`;
  await c.send('WebDriver:Navigate', { url: home });
  const d = {
    port, fh, dl, givesFirstAddress: false,
    go: (url) => { c.send('WebDriver:Navigate', { url }).catch(() => {}); },
    goMany: async (urls) => {
      for (const url of urls) { await c.send('WebDriver:NewWindow', { type: 'tab', focus: true }).catch(() => {}); c.send('WebDriver:Navigate', { url }).catch(() => {}); await sleep(150); }
    },
    helperTabs: async () => {
      const hs = await c.send('WebDriver:GetWindowHandles'); let n = 0, back = await c.send('WebDriver:GetWindowHandle');
      for (const h of hs) { await c.send('WebDriver:SwitchToWindow', { handle: h }); const u = await c.send('WebDriver:GetCurrentURL').catch(() => ''); if (/abrir\.html/.test(u)) n++; }
      await c.send('WebDriver:SwitchToWindow', { handle: back }).catch(() => {}); return n;
    },
    killWorker: async () => { await sleep(4000); return 'event page left idle for 4 s (idle timeout set to 1.5 s in this profile) so that it unloads; Marionette cannot show it'; },
    // WebDriver may not navigate to an extension page, so the tab is opened from the browser's own side
    async popup(body) {
      const before = await c.send('WebDriver:GetWindowHandles');
      await c.send('Marionette:SetContext', { value: 'chrome' });
      await c.send('WebDriver:ExecuteScript', { script: `gBrowser.selectedTab = gBrowser.addTab('moz-extension://${UUID}/src/popup.html', { triggeringPrincipal: Services.scriptSecurityManager.getSystemPrincipal() });`, args: [] });
      await c.send('Marionette:SetContext', { value: 'content' });
      await sleep(1000);
      const handle = (await c.send('WebDriver:GetWindowHandles')).find((h) => !before.includes(h));
      await c.send('WebDriver:SwitchToWindow', { handle });
      try { return (await c.send('WebDriver:ExecuteScript', { script: `return (async () => { ${body} })();`, args: [] })).value; }
      finally { await c.send('WebDriver:CloseWindow'); await c.send('WebDriver:SwitchToWindow', { handle: before[0] }); }
    },
  };
  result = await casos(d, 'firefox');
  console.log('NOTE server saw: ' + hits.length + ' requests');
} finally { await stop(f); srv.close(); }
result?.done();
process.exit(process.exitCode ?? 0);
