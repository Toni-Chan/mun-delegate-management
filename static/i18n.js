/**
 * Extensible Internationalization (i18n) Module
 * To add a new language:
 *   1. Add static/locales/<lang-code>.json
 *   2. Register { code, label, dir } in static/locales/manifest.json
 */
export const i18n = {
  manifest: {
    default: 'zh-CN',
    fallback: 'en-US',
    locales: [
      { code: 'zh-CN', label: '简体中文', dir: 'ltr' },
      { code: 'en-US', label: 'English', dir: 'ltr' },
    ],
  },
  current: 'zh-CN',
  catalogs: {},
  listeners: [],

  async init() {
    try {
      const res = await fetch('/locales/manifest.json');
      if (res.ok) {
        this.manifest = await res.json();
      }
    } catch (_) {}

    const saved = localStorage.getItem('mun_locale');
    const available = this.manifest.locales.map((l) => l.code);
    const initial = saved && available.includes(saved) ? saved : this.manifest.default;

    await this.loadCatalog(this.manifest.fallback);
    await this.setLocale(initial);
  },

  async loadCatalog(code) {
    if (this.catalogs[code]) return;
    try {
      const res = await fetch(`/locales/${code}.json`);
      if (res.ok) {
        this.catalogs[code] = await res.json();
      }
    } catch (_) {
      this.catalogs[code] = {};
    }
  },

  async setLocale(code) {
    await this.loadCatalog(code);
    this.current = code;
    localStorage.setItem('mun_locale', code);
    const meta = this.manifest.locales.find((l) => l.code === code);
    document.documentElement.lang = code;
    document.documentElement.dir = meta?.dir || 'ltr';
    for (const fn of this.listeners) fn(code);
  },

  onChange(fn) {
    this.listeners.push(fn);
  },

  t(key, vars = {}) {
    const active = this.catalogs[this.current] || {};
    const fb = this.catalogs[this.manifest.fallback] || {};
    let str = active[key] ?? fb[key] ?? key;
    for (const [k, v] of Object.entries(vars)) {
      str = str.replaceAll(`{${k}}`, String(v ?? ''));
    }
    return str;
  },

  /** Picks localized field from dual-language backend records (e.g. title_zh / title_en) */
  pick(obj, baseField) {
    if (!obj) return '';
    const langPrefix = this.current.toLowerCase().startsWith('zh') ? 'zh' : 'en';
    const primary = obj[`${baseField}_${langPrefix}`];
    if (primary) return primary;
    return obj[`${baseField}_zh`] || obj[`${baseField}_en`] || '';
  },
};
