// The only page that opens the Loja's address. A web page may not open it (it is not reachable
// from the web), and the browsers remember "always allow" per page: this one is ours, so the
// person answers once. It closes its own tab when it is done.
import { fromLojaAddress } from './juiz.js';
import { traduzir } from './texto.js';

const api = globalThis.browser ?? globalThis.chrome;
traduzir(api);
const close = async () => { const t = await api.tabs.getCurrent(); if (t) api.tabs.remove(t.id); };
document.getElementById('fechar').addEventListener('click', close);

const address = decodeURIComponent(location.hash.slice(1));
if (fromLojaAddress(address)) {
  location.href = address;
  setTimeout(close, 6000);
}
