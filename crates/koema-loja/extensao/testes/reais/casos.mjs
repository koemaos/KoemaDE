// The same cases for both browsers. `d` is the driver of one browser (see chromium.mjs, firefox.mjs).
import { HOSTS, checker, listDir, sleep } from './comum.mjs';
import { BUSY_MS } from '../../src/nucleo.js';
import { lojaAddress } from '../../src/juiz.js';

export async function casos(d, name) {
  const t = checker(name);
  const at = (host, path) => `https://${host}:${d.port}${path}`;
  const rest = BUSY_MS + 1500; // one hand-over at a time: wait it out between the cases that need a new one
  const handed = () => d.fh.handed();
  const left = () => listDir(d.dl);
  const addr = (u) => { try { return decodeURIComponent(u.split('url=')[1]); } catch { return null; } };

  // 1. a download behind a redirect
  const first = at(HOSTS.first, '/dono/proj/releases/download/v1/App-1.0-x86_64.AppImage');
  d.go(first);
  await sleep(3500);
  t.ok(handed().length === 1, 'redirected AppImage: the Loja is handed exactly one address', JSON.stringify(handed()));
  const got = addr(handed()[0] ?? '');
  if (d.givesFirstAddress) t.ok(got === first, 'the address handed over is the FIRST one (before the redirect)', String(got));
  else t.ok(got?.startsWith(at(HOSTS.final, '/assinado/App-1.0-x86_64.AppImage')), 'the address handed over is the one the browser gives: the FINAL one (this browser does not give the first)', String(got));
  t.ok(handed()[0] === lojaAddress(got), 'the address is percent-encoded the way the Loja reads it');
  await sleep(6500); // the file would take ~4 s to arrive if it were not held
  t.ok(left().length === 0, 'the file does not stay on disk', JSON.stringify(left()));

  // 2. other things are never touched
  d.go(at(HOSTS.first, '/zip/pacote.zip'));
  await sleep(6000);
  t.ok(left().includes('pacote.zip') && handed().length === 1, 'a zip is untouched: it arrives and nothing is handed over', JSON.stringify([left(), handed().length]));
  d.go(at(HOSTS.first, '/zip/App-1.0.AppImage.zsync'));
  await sleep(6000);
  t.ok(left().includes('App-1.0.AppImage.zsync') && handed().length === 1, 'an .AppImage.zsync is untouched', JSON.stringify([left(), handed().length]));

  // 3. the name only in Content-Disposition, and the type only in Content-Type
  await sleep(rest);
  d.go(at(HOSTS.first, '/baixar/disp'));
  await sleep(4000);
  t.ok(handed().length === 2, 'AppImage named only by Content-Disposition is held', JSON.stringify(handed()));
  t.ok(!left().some((n) => /Disp/.test(n)), 'and its file is gone', JSON.stringify(left()));
  await sleep(rest);
  d.go(at(HOSTS.first, '/baixar/mime'));
  await sleep(4000);
  t.ok(handed().length === 3, 'AppImage known only by its type is held', JSON.stringify(handed()));
  t.ok(!left().some((n) => /programa/.test(n)), 'and its file is gone', JSON.stringify(left()));

  // 4. the popup: the list, "Baixar normalmente" (not held again), "Abrir na Loja", the switch
  const shot = await d.popup(`const li = [...document.querySelectorAll('#lista li')]; return { n: li.length, names: li.map(x => x.querySelector('strong').textContent), hint: document.getElementById('ajuda').textContent, sw: document.getElementById('segurar').checked };`);
  t.ok(shot.n >= 3 && shot.sw === true, 'the popup lists the held links and the switch is on', JSON.stringify(shot));
  const before = left().length;
  await d.popup(`document.querySelector('#lista li button:not(.primario)').click(); await new Promise(r => setTimeout(r, 300)); return 1;`);
  await sleep(7000);
  t.ok(left().length === before + 1 && handed().length === 3, '"Baixar normalmente" downloads the file and it is not held again', JSON.stringify([left(), handed().length]));
  await sleep(rest);
  await d.popup(`document.querySelector('#lista li .primario').click(); await new Promise(r => setTimeout(r, 300)); return 1;`);
  await sleep(3500);
  t.ok(handed().length === 4, '"Abrir na Loja" hands the link over again', JSON.stringify(handed()));
  await sleep(rest);
  await d.popup(`document.getElementById('segurar').click(); await new Promise(r => setTimeout(r, 300)); return document.getElementById('segurar').checked;`);
  d.go(at(HOSTS.final, '/assinado/Desligado-1.0.AppImage'));
  await sleep(7000);
  t.ok(left().includes('Desligado-1.0.AppImage') && handed().length === 4, 'with the switch off the AppImage downloads as usual', JSON.stringify([left(), handed().length]));
  await d.popup(`document.getElementById('segurar').click(); await new Promise(r => setTimeout(r, 300)); return document.getElementById('segurar').checked;`);

  // 5. a page that starts many downloads: one hand-over, the rest stay with the browser
  await sleep(rest);
  const n0 = handed().length, f0 = left().length;
  d.goMany(Array.from({ length: 6 }, (_, i) => at(HOSTS.final, `/assinado/Inundacao-${i}.AppImage`)));
  await sleep(12000);
  t.ok(handed().length === n0 + 1, 'six AppImage downloads at once: one hand-over', JSON.stringify(handed().slice(n0)));
  t.ok(left().filter((n) => /Inundacao/.test(n)).length === 5 && left().length === f0 + 5, 'and the other five go to the browser list', JSON.stringify(left()));

  // 6. the background script dying between two events: the hand-over in progress is still known
  await sleep(rest);
  const n1 = handed().length;
  d.go(at(HOSTS.final, '/assinado/Morte-1.AppImage'));
  await sleep(2000);
  t.ok(handed().length === n1 + 1, 'before the worker dies: one hand-over', JSON.stringify(handed().slice(n1)));
  t.note(await d.killWorker());
  d.go(at(HOSTS.final, '/assinado/Morte-2.AppImage'));
  await sleep(7000);
  t.ok(handed().length === n1 + 1 && left().includes('Morte-2.AppImage') && !left().includes('Morte-1.AppImage'), 'after it died and woke again: still one hand-over, the second file is left to the browser', JSON.stringify([left(), handed().length - n1]));

  // the helper tab that opens the Loja's address closes itself
  await sleep(4000);
  t.ok((await d.helperTabs()) === 0, 'no helper tab is left open', String(await d.helperTabs()));

  const stray = left().filter((n) => /\.(part|crdownload|tmp)$/.test(n));
  t.ok(stray.length === 0, 'no partial file left behind', JSON.stringify(stray));
  return t;
}
