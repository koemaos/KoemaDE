// The toolbar popup: the switch and the last held links. Texts go in with `textContent`, never as markup.
import { createCore } from './nucleo.js';
import { traduzir } from './texto.js';

const api = globalThis.browser ?? globalThis.chrome;
const core = createCore(api);
const $ = (id) => document.getElementById(id);
const t = (key, ...subs) => api.i18n.getMessage(key, subs);
const say = (text) => { $('status').textContent = text; };

function item(link) {
  const li = document.createElement('li');
  li.className = 'cartao';
  const name = Object.assign(document.createElement('strong'), { textContent: link.name, title: link.name });
  const host = Object.assign(document.createElement('span'), { className: 'dono', textContent: new URL(link.url).host });
  const abrir = Object.assign(document.createElement('button'), { type: 'button', className: 'primario', textContent: t('abrir') });
  const baixar = Object.assign(document.createElement('button'), { type: 'button', textContent: t('baixar') });
  abrir.setAttribute('aria-label', t('abrir_item', link.name));
  baixar.setAttribute('aria-label', t('baixar_item', link.name));
  abrir.addEventListener('click', async () => { say((await core.openLink(link.url)) ? t('status_abrindo') : t('ocupado')); render(); });
  baixar.addEventListener('click', async () => { await core.download(link.url); say(t('status_baixando')); render(); });
  const botoes = Object.assign(document.createElement('div'), { className: 'botoes' });
  botoes.append(abrir, baixar);
  li.append(name, host, botoes);
  return li;
}

async function render() {
  const { segurar, links } = await core.state();
  $('segurar').checked = segurar;
  $('ajuda').textContent = t(segurar ? 'ajuda_ligado' : 'ajuda_desligado');
  $('lista').replaceChildren(...links.map(item));
  $('vazio').hidden = links.length > 0;
}

traduzir(api);
$('segurar').addEventListener('change', async (e) => { await core.setHolding(e.target.checked); render(); });
render();
