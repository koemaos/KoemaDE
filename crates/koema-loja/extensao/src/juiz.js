// What is worth holding and what the Loja may be handed. Pure functions, no browser object.
// Everything here treats its input as hostile: an address comes from any page on the web.

export const MAX_URL = 4096;
const SCHEME = 'koema-loja:appimage?url=';
const APPIMAGE_TYPE = /^application\/(vnd\.appimage|x-appimage|x-iso9660-appimage)$/i;
const FORGES = ['github.com', 'gitlab.com', 'codeberg.org'];

// The canonical form of a download address the Loja would accept, or null.
// https only, plain ASCII (the browser has already encoded anything else), no control characters
// even when percent-encoded, no user or password, and a dotted name: no IP address, no local name
// (the Loja refuses those, and an address it refuses would leave the person with nothing).
export function cleanHttps(raw) {
  if (typeof raw !== 'string' || raw.length > MAX_URL || !/^https:\/\/(?![\/\\])[\x21-\x7e]+$/i.test(raw)) return null;
  if (/%(0[0-9a-f]|1[0-9a-f]|7f)/i.test(raw)) return null;
  let u;
  try { u = new URL(raw); } catch { return null; }
  if (u.protocol !== 'https:' || u.username || u.password) return null;
  const h = u.hostname;
  if (!/^[a-z0-9-]+(\.[a-z0-9-]+)+$/.test(h) || /^[\d.]+$/.test(h)) return null;
  if (/(^|\.)(localhost|local|internal|lan|home\.arpa)$/.test(h)) return null;
  return u.href;
}

const endsAppImage = (s) => typeof s === 'string' && /\.appimage$/i.test(s);
const pathOf = (a) => { try { return new URL(a).pathname; } catch { return ''; } };
const baseName = (p) => String(p ?? '').split(/[\\/]/).pop();

// A file name safe to show: no control characters, short.
export function shown(name) {
  const t = String(name ?? '').replace(/[\u0000-\u001f\u007f-\u009f‪-‮⁦-⁩]/g, '').trim();
  return t.length > 80 ? t.slice(0, 79) + '…' : t;
}

// `{url, name}` when this download is an AppImage to hold, null when it must be left alone.
// `url` is the address BEFORE the redirects when the browser gives it (Chromium: `url`; Firefox gives
// only the final one, in `url`, too), so it is always `item.url`.
export function judgeDownload(item) {
  if (!item || typeof item !== 'object' || item.incognito || item.byExtensionId) return null;
  const url = cleanHttps(item.url);
  if (!url) return null;
  const type = String(item.mime ?? '').split(';')[0].trim();
  const looks =
    APPIMAGE_TYPE.test(type) ||
    endsAppImage(baseName(item.filename)) ||
    endsAppImage(pathOf(url)) ||
    endsAppImage(pathOf(typeof item.finalUrl === 'string' && item.finalUrl.length <= MAX_URL ? item.finalUrl : ''));
  if (!looks) return null;
  const name = shown(baseName(item.filename)) || shown(decodeSafe(baseName(pathOf(url)))) || new URL(url).hostname;
  return { url, name };
}

const decodeSafe = (s) => { try { return decodeURIComponent(s); } catch { return s; } };

// Same reading of a forge address as the library's (`koema-appimage`, `forge.rs`, `classify`):
// a project, its releases page, a tag, or a file of a release.
export function forgePage(u) {
  const host = u.hostname;
  if (!FORGES.includes(host)) return false;
  const gitlab = host === 'gitlab.com';
  const seg = u.pathname.split('/').filter(Boolean).map(decodeSafe);
  const at = gitlab ? (seg.indexOf('-') >= 0 ? seg.indexOf('-') : Math.min(seg.length, 2)) : 2;
  if (seg.slice(0, at).length < 2) return false;
  const rest = seg.slice(Math.min(at + (gitlab ? 1 : 0), seg.length));
  const n = rest.length;
  if (n === 0 || (n === 1 && (rest[0] === 'releases' || rest[0] === 'tags')) || (n === 2 && rest[0] === 'releases' && rest[1] === 'latest')) return true;
  if (!gitlab) return (n === 3 && rest[0] === 'releases' && rest[1] === 'tag') || (n === 4 && rest[0] === 'releases' && rest[1] === 'download');
  return (n === 2 && rest[0] === 'releases' && rest[1] !== 'permalink') || (n === 4 && rest[0] === 'releases' && rest[2] === 'downloads');
}

// The canonical address of a link worth offering in the right-click menu, or null.
export function judgeLink(raw) {
  const url = cleanHttps(raw);
  if (!url) return null;
  const u = new URL(url);
  return endsAppImage(u.pathname) || forgePage(u) ? url : null;
}

// The address of the Loja (see the Loja's spec): the address, percent-encoded to the last character.
export function lojaAddress(url) {
  return SCHEME + encodeURIComponent(url).replace(/[!'()*]/g, (c) => '%' + c.charCodeAt(0).toString(16).toUpperCase());
}

// Reads back what `lojaAddress` wrote; null when it is not exactly that.
export function fromLojaAddress(a) {
  if (typeof a !== 'string' || !a.startsWith(SCHEME) || a.length > MAX_URL * 3) return null;
  try { return cleanHttps(decodeURIComponent(a.slice(SCHEME.length))); } catch { return null; }
}

// Match patterns of the menu item: the browser asks nothing about pages for these.
export const LINK_PATTERNS = [
  'https://github.com/*', 'https://gitlab.com/*', 'https://codeberg.org/*',
  'https://*/*.AppImage*', 'https://*/*.appimage*', 'https://*/*.Appimage*', 'https://*/*.APPIMAGE*',
];
