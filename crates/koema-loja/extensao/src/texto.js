// Fills the texts of a page from the extension's own language files (text only, never markup).
export function traduzir(api, root = document) {
  for (const el of root.querySelectorAll('[data-i18n]')) el.textContent = api.i18n.getMessage(el.dataset.i18n) || el.textContent;
  for (const el of root.querySelectorAll('[data-i18n-label]')) el.setAttribute('aria-label', api.i18n.getMessage(el.dataset.i18nLabel));
  document.documentElement.lang = api.i18n.getUILanguage().split('-')[0];
}
