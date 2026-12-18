// Translations. The English text is the key: t('Mirror') gives the text in the
// chosen language, or the English text when there is no translation. The files
// in /lang are shared with the phone app (i18n/lang in the repository).

export const LANGS = [
  ['en', 'English'], ['ar', 'العربية'], ['bn', 'বাংলা'], ['de', 'Deutsch'], ['es', 'Español'],
  ['fa', 'فارسی'], ['fr', 'Français'], ['hi', 'हिन्दी'], ['id', 'Bahasa Indonesia'], ['it', 'Italiano'],
  ['ja', '日本語'], ['ko', '한국어'], ['pl', 'Polski'], ['pt', 'Português'], ['ru', 'Русский'],
  ['th', 'ไทย'], ['tr', 'Türkçe'], ['ur', 'اردو'], ['vi', 'Tiếng Việt'], ['zh', '简体中文'],
];
const RTL = new Set(['ar', 'fa', 'ur']);

let dict = {};
export let lang = 'en';

/** The text in the chosen language; {0}, {1}... are replaced by the extra arguments. */
export function t(s, ...args) {
  let r = dict[s] ?? s;
  args.forEach((a, i) => { r = r.replaceAll(`{${i}}`, a); });
  return r;
}

/** The saved choice, else the system language, else English. */
function wanted() {
  const saved = localStorage.lang;
  if (saved && LANGS.some(([c]) => c === saved)) return saved;
  for (const l of navigator.languages || [navigator.language || 'en']) {
    const c = l.toLowerCase().split('-')[0];
    if (LANGS.some(([k]) => k === c)) return c;
  }
  return 'en';
}

export async function initLang() {
  lang = wanted();
  if (lang !== 'en') {
    try {
      dict = await (await fetch(`/lang/${lang}.json`)).json();
    } catch {
      lang = 'en';
    }
  }
  const root = document.documentElement;
  root.lang = lang;
  root.dir = RTL.has(lang) ? 'rtl' : 'ltr';
  translateDom(document.body);
}

export function setLang(code) {
  if (code === 'auto') delete localStorage.lang;
  else localStorage.lang = code;
  location.reload();
}

/** Translates the page's own text: text nodes, labels, and [data-i18n-html] blocks (kept markup). */
export function translateDom(root) {
  if (lang === 'en') return;
  for (const el of root.querySelectorAll('[data-i18n-html]')) {
    const key = el.innerHTML.replace(/\s+/g, ' ').trim();
    if (dict[key]) el.innerHTML = dict[key];
  }
  const walk = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  for (let n = walk.nextNode(); n; n = walk.nextNode()) {
    if (n.parentElement && n.parentElement.closest('script, style, [data-i18n-html]')) continue;
    const key = n.nodeValue.trim();
    if (key && dict[key]) n.nodeValue = n.nodeValue.replace(key, dict[key]);
  }
  for (const a of ['title', 'aria-label', 'alt', 'placeholder']) {
    for (const el of root.querySelectorAll(`[${a}]`)) {
      const v = el.getAttribute(a);
      if (dict[v]) el.setAttribute(a, dict[v]);
    }
  }
}
