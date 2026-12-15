// Встраивается в каждую страницу (только главный фрейм).
// 1. Сообщает о смене адреса без перезагрузки — у SPA вроде YouTube или Gmail.
// 2. Сообщает, играет ли на странице звук или видео: такие вкладки не усыпляются.
(() => {
  if (window.__druidPage || window.top !== window) return;
  window.__druidPage = true;

  const post = (msg) => {
    try { window.ipc.postMessage(JSON.stringify(msg)); } catch (_) {}
  };

  // ---------- адрес ----------

  const urlChanged = () => post({ type: 'url_changed' });
  for (const method of ['pushState', 'replaceState']) {
    const original = history[method];
    history[method] = function (...args) {
      const result = original.apply(this, args);
      urlChanged();
      return result;
    };
  }
  addEventListener('popstate', urlChanged);
  addEventListener('hashchange', urlChanged);

  // ---------- звук и видео ----------

  let playing = false;
  const audible = (m) => !m.paused && !m.ended && !m.muted && m.volume > 0 && m.readyState > 2;

  function checkMedia() {
    const now = Array.from(document.querySelectorAll('video, audio')).some(audible);
    if (now !== playing) {
      playing = now;
      post({ type: 'media', playing });
    }
  }

  for (const event of ['play', 'playing', 'pause', 'ended', 'emptied', 'volumechange']) {
    // События медиа не всплывают, поэтому ловим на этапе погружения.
    document.addEventListener(event, checkMedia, true);
  }

  // ---------- иконка сайта ----------
  // Берём <link rel="icon">, предпочитая размер около 32px; если нет — /favicon.ico.

  let lastIcon = '';
  function findIcon() {
    if (!/^https?:/.test(location.href)) return;
    const links = [...document.querySelectorAll('link[rel~="icon" i], link[rel="shortcut icon" i], link[rel="apple-touch-icon" i]')];
    const score = (l) => {
      const size = parseInt((l.getAttribute('sizes') || '').split('x')[0], 10) || 0;
      const touch = /apple-touch/i.test(l.rel) ? 50 : 0;
      const svg = /\.svg($|\?)/i.test(l.href) || l.type === 'image/svg+xml' ? -5 : 0;
      return Math.abs((size || 32) - 32) + touch + svg;
    };
    links.sort((a, b) => score(a) - score(b));
    const href = links.length ? links[0].href : location.origin + '/favicon.ico';
    if (href && href !== lastIcon) {
      lastIcon = href;
      post({ type: 'favicon', url: href });
    }
  }
  document.addEventListener('DOMContentLoaded', findIcon);
  addEventListener('load', findIcon);
  // Некоторые сайты меняют иконку на ходу (счётчик непрочитанных и т. п.).
  document.addEventListener('DOMContentLoaded', () => {
    new MutationObserver(findIcon).observe(document.head || document.documentElement, { childList: true, subtree: true, attributes: true, attributeFilter: ['href'] });
  });

  // ---------- тёмная тема для сайтов ----------
  // Светлую страницу инвертируем фильтром, а картинки и видео инвертируем обратно,
  // чтобы они остались как есть. Сайты, которые уже тёмные (сами или по
  // prefers-color-scheme), не трогаем.

  const DARK_CSS = `
    html { filter: invert(.9) hue-rotate(180deg) !important; background: #fff !important; }
    img, video, picture, canvas, iframe, svg image, embed, object,
    [style*="background-image"] { filter: invert(1) hue-rotate(180deg) !important; }
  `;
  let darkWanted = !!window.__DRUID_DARK_SITES;
  let styleEl = null;

  const internal = /^druid:|^http:\/\/druid\.localhost/.test(location.href);

  function luminance(color) {
    const m = color.match(/rgba?\(([\d.]+),\s*([\d.]+),\s*([\d.]+)(?:,\s*([\d.]+))?/);
    if (!m) return null;
    if (m[4] !== undefined && Number(m[4]) < 0.1) return null; // прозрачный фон
    return (0.2126 * m[1] + 0.7152 * m[2] + 0.0722 * m[3]) / 255;
  }

  // Страница уже тёмная? Смотрим фон body, затем html; прозрачный фон — значит белый.
  function pageIsDark() {
    for (const el of [document.body, document.documentElement]) {
      if (!el) continue;
      const lum = luminance(getComputedStyle(el).backgroundColor);
      if (lum !== null) return lum < 0.45;
    }
    return false;
  }

  function setStyle(on) {
    if (on && !styleEl) {
      styleEl = document.createElement('style');
      styleEl.id = 'druid-dark-sites';
      styleEl.textContent = DARK_CSS;
      (document.head || document.documentElement).append(styleEl);
    } else if (!on && styleEl) {
      styleEl.remove();
      styleEl = null;
    }
  }

  function decide() {
    if (internal || !darkWanted) { setStyle(false); return; }
    setStyle(false);            // замеряем страницу без своего фильтра
    setStyle(!pageIsDark());
  }

  window.__druidSetDark = (on) => {
    darkWanted = !!on;
    decide();
  };

  if (darkWanted && !internal) {
    setStyle(true);             // сразу, чтобы не было белой вспышки
    document.addEventListener('DOMContentLoaded', decide);
    addEventListener('load', decide);
  }
})();
