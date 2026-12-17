// A fake `browser` object: enough of storage, downloads, tabs and runtime for the core.
export function fakeApi({ completed = false } = {}) {
  const mem = { local: {}, session: {} };
  const area = (o) => ({
    get: async (k) => (typeof k === 'string' ? (k in o ? { [k]: structuredClone(o[k]) } : {}) : {}),
    set: async (kv) => { Object.assign(o, structuredClone(kv)); },
  });
  const calls = { cancel: [], removeFile: [], erase: [], download: [], tabs: [] };
  const downloads = new Map();
  const api = {
    storage: { local: area(mem.local), session: area(mem.session) },
    runtime: { getURL: (p) => `moz-extension://x/${p}`, id: ['loja', 'koemaos.com.br'].join('@') },
    tabs: { create: async (o) => { calls.tabs.push(o); return { id: calls.tabs.length }; } },
    downloads: {
      cancel: async (id) => { calls.cancel.push(id); if (completed) throw new Error('Download must be in progress'); },
      removeFile: async (id) => { calls.removeFile.push(id); if (!completed) throw new Error('Cannot remove incomplete download'); },
      erase: async ({ id }) => { calls.erase.push(id); downloads.delete(id); return [id]; },
      download: async (o) => { calls.download.push(o); return 1; },
      search: async ({ id }) => (downloads.has(id) ? [downloads.get(id)] : []),
    },
  };
  return { api, mem, calls, downloads };
}
