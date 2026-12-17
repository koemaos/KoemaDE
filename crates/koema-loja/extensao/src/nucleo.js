// The extension's logic over a `browser` object, so that tests can give it a fake one.
// Nothing is kept in memory between events (the worker can die at any moment): the switch lives in
// `storage.local`, the last links and the hand-over in progress in `storage.session`.
import { fromLojaAddress, judgeDownload, judgeLink, lojaAddress } from './juiz.js';

export const MAX_LINKS = 5;
// While one hand-over is on, another AppImage download is left to the browser: one window at a time.
export const BUSY_MS = 8000;
// How long a download the extension started itself is remembered as its own.
export const OWN_MS = 120000;

export function createCore(api, now = Date.now) {
  const local = api.storage.local, session = api.storage.session;
  const read = async (area, key, fallback) => (await area.get(key))[key] ?? fallback;
  // events run one after the other inside this instance; between instances the storage is the truth
  let queue = Promise.resolve();
  const serial = (fn) => (queue = queue.then(fn, fn));

  const holding = async () => (await read(local, 'segurar', true)) !== false;
  const links = () => read(session, 'links', []);

  // Starts the hand-over of `url` unless another is on. true: the Loja is being opened.
  async function handOver(url) {
    const busy = await read(session, 'busy', null);
    if (busy && now() < busy.until) return false;
    await session.set({ busy: { until: now() + BUSY_MS, url } });
    await api.tabs.create({ url: api.runtime.getURL('src/abrir.html') + '#' + encodeURIComponent(lojaAddress(url)), active: true });
    return true;
  }

  async function remember(url, name) {
    const rest = (await links()).filter((l) => l.url !== url);
    await session.set({ links: [{ url, name, at: now() }, ...rest].slice(0, MAX_LINKS) });
  }

  // Cancels a download, deletes what it wrote and takes it out of the list. Each step is tried
  // alone: a download that already finished cannot be cancelled, but its file can be removed.
  async function drop(id) {
    for (const step of [() => api.downloads.cancel(id), () => api.downloads.removeFile(id), () => api.downloads.erase({ id })]) {
      try { await step(); } catch { /* not cancellable, no file yet: the next step still matters */ }
    }
  }

  async function decide(item) {
    const held = judgeDownload(item);
    if (!held || !(await holding())) return;
    // Chromium does not say `byExtensionId` when it creates the item, so what "Baixar normalmente"
    // starts is recognised by its address, once.
    const own = (await read(session, 'own', [])).filter((o) => o.until > now());
    const mine = own.find((o) => o.url === held.url);
    if (mine) return session.set({ own: own.filter((o) => o !== mine) });
    const busy = await read(session, 'busy', null);
    if (busy && now() < busy.until) {
      // the same file asked twice (a double click) is already on its way to the Loja; another one stays with the browser
      if (busy.url === held.url) await drop(item.id);
      return;
    }
    await remember(held.url, held.name);
    await drop(item.id);
    await handOver(held.url);
  }

  return {
    // downloads.onCreated
    onCreated: (item) => serial(() => decide(item)),
    // downloads.onChanged: Chromium learns the file name (Content-Disposition) after creating the item
    onChanged: (delta) => serial(async () => {
      if (!delta || !(delta.filename?.current || delta.mime?.current)) return;
      const [item] = await api.downloads.search({ id: delta.id });
      if (item) await decide(item);
    }),
    // contextMenus.onClicked
    onMenu: (info, tab) => serial(async () => {
      const url = judgeLink(info?.linkUrl);
      if (url && !tab?.incognito) await handOver(url);
    }),
    // what the popup shows
    state: async () => ({ segurar: await holding(), links: await links() }),
    setHolding: (on) => local.set({ segurar: !!on }),
    // "Abrir na Loja"; false when another hand-over is on
    openLink: (url) => serial(async () => {
      const ok = await handOver(url);
      if (ok) await session.set({ links: (await links()).filter((l) => l.url !== url) });
      return ok;
    }),
    // "Baixar normalmente": the browser downloads it as its own business; downloads we start are never held
    download: (url) => serial(async () => {
      const own = (await read(session, 'own', [])).filter((o) => o.until > now());
      await session.set({ own: [...own, { url, until: now() + OWN_MS }] });
      await api.downloads.download({ url });
      await session.set({ links: (await links()).filter((l) => l.url !== url) });
    }),
    // the helper page: the address to open, or null when it is not one of ours
    parse: fromLojaAddress,
  };
}
