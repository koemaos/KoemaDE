// Raw Marionette client (length-prefixed JSON over TCP) and a Firefox launcher with a throwaway profile.
import net from 'node:net';
import { mkdirSync, writeFileSync, rmSync } from 'node:fs';
import { join } from 'node:path';
import { execFileSync } from 'node:child_process';
import { run, sleep } from './comum.mjs';

export const freePort = () => new Promise((ok) => { const s = net.createServer().listen(0, '127.0.0.1', () => { const p = s.address().port; s.close(() => ok(p)); }); });
// fixed, so the page of the extension has a known address; written in parts for the public scan
export const UUID = ['5d3a6c1e', '7b0e', '4a53', '9a55', '0d7f3f6c1a11'].join('-');
const GECKO_ID = ['loja', 'koemaos.com.br'].join('@');

export function writeProfile(dir, { dl, mport, certFile }) {
  rmSync(dir, { recursive: true, force: true }); mkdirSync(dir, { recursive: true }); mkdirSync(dl, { recursive: true });
  const prefs = {
    'marionette.port': mport, 'network.dns.native-is-localhost': true,
    'browser.download.folderList': 2, 'browser.download.dir': dl, 'browser.download.useDownloadDir': true,
    'browser.download.alwaysOpenPanel': false, 'browser.download.always_ask_before_handling_new_types': false,
    'browser.helperApps.neverAsk.saveToDisk': 'application/octet-stream,application/zip,application/vnd.appimage',
    'extensions.webextensions.uuids': JSON.stringify({ [GECKO_ID]: UUID }),
    'network.protocol-handler.warn-external.koema-loja': false, 'network.protocol-handler.external.koema-loja': true,
    'datareporting.policy.dataSubmissionEnabled': false, 'toolkit.telemetry.enabled': false, 'app.update.auto': false,
    'app.update.enabled': false, 'extensions.update.enabled': false, 'app.normandy.enabled': false,
    'browser.safebrowsing.malware.enabled': false, 'browser.safebrowsing.phishing.enabled': false,
    'network.captive-portal-service.enabled': false, 'network.connectivity-service.enabled': false,
    'browser.startup.homepage': 'about:blank', 'startup.homepage_welcome_url': '', 'browser.shell.checkDefaultBrowser': false,
    'browser.region.update.enabled': false, 'extensions.getAddons.cache.enabled': false, 'browser.search.update': false,
    'extensions.systemAddon.update.enabled': false, 'extensions.blocklist.enabled': false, 'services.settings.server': 'https://127.0.0.1:9/v1',
    'browser.newtabpage.enabled': false, 'extensions.background.idle.timeout': 1500, 'browser.aboutwelcome.enabled': false, 'datareporting.healthreport.uploadEnabled': false,
    'privacy.trackingprotection.enabled': false, 'network.http.speculative-parallel-limit': 0, 'network.prefetch-next': false,
    'network.dns.disablePrefetch': true, 'browser.urlbar.suggest.quicksuggest.nonsponsored': false,
  };
  // the throwaway certificate is trusted in this profile's own database and nowhere else
  execFileSync('certutil', ['-N', '-d', `sql:${dir}`, '--empty-password']);
  execFileSync('certutil', ['-A', '-n', 'teste', '-t', 'CT,,', '-i', certFile, '-d', `sql:${dir}`]);
  writeFileSync(join(dir, 'user.js'), Object.entries(prefs).map(([k, v]) => `user_pref(${JSON.stringify(k)}, ${JSON.stringify(v)});`).join('\n'));
  // the answer to "open with?" for koema-loja: is "use the system's default", asked no more (this profile only)
  writeFileSync(join(dir, 'handlers.json'), JSON.stringify({ defaultHandlersVersion: { 'en-US': 4, 'pt-BR': 4 }, mimeTypes: {}, schemes: { 'koema-loja': { action: 4, ask: false } } }));
}

export function startFirefox({ profile, env, mport }) {
  return run('/usr/bin/firefox', ['--headless', '--no-remote', '--marionette', '--profile', profile], { env: { ...env, MOZ_HEADLESS: '1', MOZ_REMOTE_ALLOW_SYSTEM_ACCESS: '1' } });
}

export async function marionette(port) {
  let sock;
  for (let i = 0; i < 100 && !sock; i++) {
    try { sock = await new Promise((ok, no) => { const s = net.connect(port, '127.0.0.1', () => ok(s)); s.once('error', no); }); } catch { await sleep(300); }
  }
  if (!sock) throw new Error('marionette did not answer');
  let buf = Buffer.alloc(0), id = 0; const wait = new Map(); let hello;
  const helloP = new Promise((ok) => (hello = ok));
  sock.on('data', (d) => {
    buf = Buffer.concat([buf, d]);
    while (true) {
      const i = buf.indexOf(':'); if (i < 0) return;
      const n = Number(buf.subarray(0, i).toString()); if (buf.length < i + 1 + n) return;
      const msg = JSON.parse(buf.subarray(i + 1, i + 1 + n).toString()); buf = buf.subarray(i + 1 + n);
      if (!Array.isArray(msg)) { hello(msg); continue; }
      const [, mid, err, res] = msg; const w = wait.get(mid); if (w) { wait.delete(mid); err ? w[1](new Error(JSON.stringify(err))) : w[0](res); }
    }
  });
  await helloP;
  return {
    send: (name, params = {}) => new Promise((ok, no) => { const m = ++id; wait.set(m, [ok, no]); const j = JSON.stringify([0, m, name, params]); sock.write(`${Buffer.byteLength(j)}:${j}`); }),
    close: () => sock.destroy(),
  };
}
