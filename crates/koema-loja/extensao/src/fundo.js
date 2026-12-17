// The background script: Firefox runs it as an event page, Chromium as a service worker.
// Listeners are registered at the top level, as both need, and the state is in the storage.
import { createCore } from './nucleo.js';
import { LINK_PATTERNS } from './juiz.js';

const api = globalThis.browser ?? globalThis.chrome;
const core = createCore(api);

api.downloads.onCreated.addListener((item) => core.onCreated(item));
api.downloads.onChanged.addListener((delta) => core.onChanged(delta));
api.contextMenus.onClicked.addListener((info, tab) => core.onMenu(info, tab));
api.runtime.onInstalled.addListener(async () => {
  await api.contextMenus.removeAll();
  api.contextMenus.create({ id: 'loja', title: api.i18n.getMessage('menu'), contexts: ['link'], targetUrlPatterns: LINK_PATTERNS });
});
