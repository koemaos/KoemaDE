// Shared by the real-browser tests: a local https server, a fake HOME whose
// x-scheme-handler/koema-loja writes its argument down, and small helpers.
// Everything lives under one scratch folder; nothing touches the person's browsers or settings.
import { execFileSync, spawn } from 'node:child_process';
import { chmodSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync, existsSync, appendFileSync } from 'node:fs';
import https from 'node:https';
import { join } from 'node:path';

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
export const HOSTS = { first: 'github.com', final: 'objects.githubusercontent.com' };

// A fake HOME with a handler for koema-loja: that appends its argument to `handed.txt`.
export function fakeHome(dir) {
  rmSync(dir, { recursive: true, force: true });
  const home = join(dir, 'home'), cfg = join(dir, 'config'), data = join(dir, 'data');
  const apps = join(data, 'applications');
  for (const d of [home, cfg, apps, join(dir, 'cache'), join(dir, 'run')]) mkdirSync(d, { recursive: true });
  chmodSync(join(dir, 'run'), 0o700);
  const script = join(dir, 'handler.sh'), out = join(dir, 'handed.txt');
  writeFileSync(script, `#!/bin/sh\nprintf '%s\\n' "$1" >> '${out}'\n`);
  chmodSync(script, 0o755);
  writeFileSync(join(apps, 'koema-loja-teste.desktop'),
    `[Desktop Entry]\nType=Application\nName=Teste\nExec=${script} %u\nMimeType=x-scheme-handler/koema-loja;\nNoDisplay=true\n`);
  writeFileSync(join(cfg, 'mimeapps.list'), '[Default Applications]\nx-scheme-handler/koema-loja=koema-loja-teste.desktop\n');
  execFileSync('update-desktop-database', [apps], { env: { ...process.env, HOME: home, XDG_DATA_HOME: data } });
  const env = { PATH: process.env.PATH, HOME: home, XDG_CONFIG_HOME: cfg, XDG_DATA_HOME: data,
    XDG_CACHE_HOME: join(dir, 'cache'), XDG_RUNTIME_DIR: join(dir, 'run'), LANG: 'pt_BR.UTF-8',
    XDG_DATA_DIRS: '/usr/share', XDG_CONFIG_DIRS: '/etc/xdg', XDG_CURRENT_DESKTOP: 'GNOME' };
  return { env, out, handed: () => (existsSync(out) ? readFileSync(out, 'utf8').split('\n').filter(Boolean) : []) };
}

// A throwaway CA and a leaf signed by it (Firefox refuses a CA certificate used as the server's own).
export function makeCert(dir) {
  const f = (n) => join(dir, n), sh = (...a) => execFileSync('openssl', a, { stdio: 'ignore' });
  sh('req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-keyout', f('ca.key'), '-out', f('c.pem'), '-days', '2', '-subj', '/CN=teste-ca',
    '-addext', 'basicConstraints=critical,CA:TRUE', '-addext', 'keyUsage=critical,keyCertSign');
  sh('req', '-newkey', 'rsa:2048', '-nodes', '-keyout', f('k.pem'), '-out', f('leaf.csr'), '-subj', '/CN=github.com');
  writeFileSync(f('ext.cnf'), 'basicConstraints=CA:FALSE\nsubjectAltName=DNS:github.com,DNS:objects.githubusercontent.com,DNS:probe.test,DNS:localhost,IP:127.0.0.1\nextendedKeyUsage=serverAuth\n');
  sh('x509', '-req', '-in', f('leaf.csr'), '-CA', f('c.pem'), '-CAkey', f('ca.key'), '-CAcreateserial', '-out', f('leaf.pem'), '-days', '2', '-extfile', f('ext.cnf'));
  return { key: readFileSync(f('k.pem')), cert: readFileSync(f('leaf.pem')), ca: f('c.pem') };
}

// The server answers on every host name (the browsers map them all to 127.0.0.1).
export function startServer(cert, { logs = [] } = {}) {
  const hits = [];
  const srv = https.createServer(cert, (req, res) => {
    const host = (req.headers.host || '').split(':')[0], port = srv.address().port;
    hits.push(`${host}${req.url}`);
    const u = new URL(req.url, 'https://x');
    if (u.pathname === '/log') { let b = ''; req.on('data', (c) => (b += c)); req.on('end', () => { logs.push(b); res.end('ok'); }); return; }
    if (u.pathname === '/variant') { res.end(srv.variant || 'A'); return; }
    if (u.pathname === '/pagina') { res.setHeader('content-type', 'text/html'); res.end('<!doctype html><title>teste</title><p>teste'); return; }
    // the first address: a GitHub-like release link that redirects to a signed address on another host
    if (/^\/dono\/proj\/releases\/download\/v1\/[^/]+$/.test(u.pathname)) {
      res.writeHead(302, { location: `https://${HOSTS.final}:${port}/assinado/${u.pathname.split('/').pop()}?X-Sig=abc123&exp=1` }); return res.end();
    }
    if (u.pathname === '/baixar/ultimo') { // a name with no hint at all in the first address
      res.writeHead(302, { location: `https://${HOSTS.final}:${port}/assinado/Ultimo-2.0-x86_64.AppImage?X-Sig=zz` }); return res.end();
    }
    if (u.pathname === '/baixar/disp') { // the file name only in Content-Disposition
      res.writeHead(200, { 'content-type': 'application/octet-stream', 'content-disposition': 'attachment; filename="Disp-3.0.AppImage"', 'content-length': 300000 });
      return res.end(Buffer.alloc(300000, 7));
    }
    if (u.pathname === '/baixar/mime') { // an AppImage type, a plain name
      res.writeHead(200, { 'content-type': 'application/vnd.appimage', 'content-disposition': 'attachment; filename="programa.bin"', 'content-length': 300000 });
      return res.end(Buffer.alloc(300000, 8));
    }
    if (u.pathname.startsWith('/assinado/') || u.pathname.startsWith('/zip/')) {
      // slow on purpose, so that a download that is not held would still be running when it is looked at
      const total = 64 * 1024 * 40, chunk = Buffer.alloc(64 * 1024, 0x41);
      const zip = u.pathname.endsWith('.zip') || u.pathname.endsWith('.zsync');
      res.writeHead(200, { 'content-type': zip ? 'application/zip' : 'application/octet-stream', 'content-disposition': 'attachment', 'content-length': total });
      let sent = 0;
      const t = setInterval(() => { res.write(chunk); sent += chunk.length; if (sent >= total) { clearInterval(t); res.end(); } }, 100);
      res.on('close', () => clearInterval(t));
      return;
    }
    res.statusCode = 404; res.end('nada');
  });
  return new Promise((ok) => srv.listen(0, '127.0.0.1', () => ok({ srv, hits, port: srv.address().port })));
}

export const listDir = (d) => (existsSync(d) ? readdirSync(d) : []);
export function run(cmd, args, opts) { const p = spawn(cmd, args, { stdio: ['ignore', 'pipe', 'pipe'], ...opts }); p.out = ''; p.stderr.on('data', (c) => (p.out += c)); p.stdout.on('data', (c) => (p.out += c)); return p; }
export function stop(p) { return new Promise((ok) => { if (!p || p.exitCode !== null) return ok(); p.on('exit', ok); p.kill('SIGTERM'); setTimeout(() => { p.kill('SIGKILL'); }, 5000); }); }

// Tiny test reporter: prints PASS/FAIL and exits non-zero at the end if something failed.
export function checker(name) {
  let bad = 0;
  return {
    ok(cond, what, extra = '') { console.log(`${cond ? 'PASS' : 'FAIL'} [${name}] ${what}${cond ? '' : ' ' + extra}`); if (!cond) bad++; },
    note(t) { console.log(`NOTE [${name}] ${t}`); },
    done() { process.exitCode = bad ? 1 : 0; console.log(`${bad ? 'FAILED' : 'ALL PASSED'} [${name}]`); },
  };
}
