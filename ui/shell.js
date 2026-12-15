// Панель интерфейса Druid: вкладки и адресная строка.
// Отправляет команды ядру и перерисовывается по состоянию, которое ядро присылает в onState.
(() => {
  const $ = (id) => document.getElementById(id);
  const address = $('address');
  const tabsEl = $('tabs');
  const send = (msg) => window.ipc.postMessage(JSON.stringify(msg));

  let state = { tabs: [], active: 0, url: '', loading: false };
  let lastActive = null;

  // ---------- кнопки ----------

  $('back').onclick = () => send({ type: 'back' });
  $('forward').onclick = () => send({ type: 'forward' });
  $('home').onclick = () => send({ type: 'home' });
  $('reload').onclick = () => send({ type: state.loading ? 'stop' : 'reload' });
  $('new-tab').onclick = () => send({ type: 'new_tab' });
  $('memory').onclick = () => send({ type: 'sleep_inactive' });
  $('ai').onclick = () => send({ type: 'toggle_ai' });
  $('settings-btn').onclick = () => send({ type: 'open_settings' });
  $('update').onclick = () => {
    const u = state.update || {};
    if (u.state === 'available' || (u.state === 'error' && u.version)) send({ type: 'install_update' });
  };

  // Кнопка обновления видна, только когда есть что ставить.
  function renderUpdate() {
    const u = state.update || {};
    const btn = $('update');
    const text = $('update-text');
    btn.classList.remove('busy', 'error');
    btn.style.removeProperty('--progress');
    btn.hidden = false;
    if (u.state === 'available') {
      text.textContent = 'Обновить';
      btn.title = `Доступна версия ${u.version}. Druid скачает её и перезапустится с теми же вкладками.` + (u.notes ? '\n\n' + u.notes : '');
    } else if (u.state === 'downloading') {
      btn.classList.add('busy');
      btn.style.setProperty('--progress', u.percent + '%');
      text.textContent = `Загрузка ${u.percent}%`;
      btn.title = `Скачиваю версию ${u.version}`;
    } else if (u.state === 'restarting') {
      btn.classList.add('busy');
      btn.style.setProperty('--progress', '100%');
      text.textContent = 'Перезапуск…';
      btn.title = '';
    } else if (u.state === 'error' && u.version) {
      btn.classList.add('error');
      text.textContent = 'Повторить';
      btn.title = `Не удалось обновиться: ${u.message}. Нажмите, чтобы попробовать ещё раз.`;
    } else {
      btn.hidden = true;
    }
  }

  // Двойной клик по пустому месту полосы вкладок — новая вкладка.
  document.querySelector('.tabstrip').addEventListener('dblclick', (e) => {
    if (e.target.classList.contains('tabstrip') || e.target === tabsEl) send({ type: 'new_tab' });
  });

  // ---------- адресная строка ----------

  // Высота панели и раскладка приходят от ядра (src/settings.rs).
  let chromeHeight = 112;
  let lastSentHeight = chromeHeight;
  const extraHeights = {};

  // Список подсказок и меню папки закладок рисуются ниже панели — на это время
  // панель просит у ядра больше высоты. Берём наибольшую из просьб.
  function requestHeight(key, height) {
    extraHeights[key] = height;
    syncHeight();
  }
  function syncHeight() {
    const wanted = Math.max(chromeHeight, ...Object.values(extraHeights));
    if (wanted !== lastSentHeight) {
      lastSentHeight = wanted;
      send({ type: 'shell_height', height: wanted });
    }
  }

  $('omnibox').addEventListener('submit', (e) => e.preventDefault());
  address.addEventListener('focus', () => address.select());

  const omnibox = window.DruidOmnibox({ address, send, getState: () => state, requestHeight });
  const bookmarks = window.DruidBookmarks({ send, requestHeight });
  const vpn = window.DruidVpn({ button: $('vpn'), menu: $('vpn-menu'), scrim: $('scrim'), send, requestHeight });

  $('star').onclick = () => send({ type: 'toggle_bookmark' });
  // Не забирать фокус у страницы и не выделять адрес при клике по звёздочке.
  $('star').addEventListener('mousedown', (e) => e.preventDefault());

  // ---------- вкладки ----------

  const COLORS = ['#3b82f6', '#16a34a', '#db2777', '#ea580c', '#d97706', '#7c3aed', '#0891b2', '#dc2626'];

  function host(url) {
    try { return new URL(url).hostname.replace(/^www\./, ''); } catch (_) { return ''; }
  }

  function badgeFor(tab) {
    const h = host(tab.url);
    if (!h) return { letter: 'D', color: 'var(--accent)' };
    let hash = 0;
    for (const ch of h) hash = (hash * 31 + ch.charCodeAt(0)) >>> 0;
    const name = (tab.title || h).trim();
    return { letter: (name[0] || '?').toUpperCase(), color: COLORS[hash % COLORS.length] };
  }

  // Значок вкладки: полумесяц у спящей, иначе иконка сайта, а пока её нет — буква.
  let sleptBefore = new Set();
  const MOON = '<path d="M13.2 9.6A5.4 5.4 0 1 1 6.4 2.8a4.2 4.2 0 0 0 6.8 6.8z"/>';
  function letterBadge(tab) {
    const badge = badgeFor(tab);
    const b = document.createElement('span');
    b.className = 'badge';
    b.style.background = badge.color;
    b.textContent = badge.letter;
    return b;
  }
  function iconFor(tab, asleep) {
    if (asleep) {
      const moon = document.createElement('span');
      moon.className = 'badge moon' + (sleptBefore.has(tab.id) ? '' : ' just-slept');
      moon.innerHTML = `<svg viewBox="0 0 16 16">${MOON}</svg>`;
      return moon;
    }
    if (!tab.favicon) return letterBadge(tab);
    const img = document.createElement('img');
    img.className = 'badge favicon';
    img.alt = '';
    img.referrerPolicy = 'no-referrer';
    img.src = tab.favicon;
    img.onerror = () => img.replaceWith(letterBadge(tab));
    return img;
  }

  function titleFor(tab) {
    if (tab.title) return tab.title;
    if (tab.url) return host(tab.url) || tab.url;
    return 'Новая вкладка';
  }

  function renderTabs() {
    tabsEl.textContent = '';
    for (const tab of state.tabs) {
      const el = document.createElement('div');
      el.className = 'tab';
      el.classList.toggle('active', tab.id === state.active);
      el.classList.toggle('asleep', tab.asleep && tab.id !== state.active);
      el.classList.toggle('loading', tab.loading);
      el.setAttribute('role', 'tab');
      el.title = titleFor(tab) + (tab.asleep && tab.id !== state.active ? ' — спит' : '');

      const b = iconFor(tab, tab.asleep && tab.id !== state.active);

      const t = document.createElement('span');
      t.className = 'tab-title';
      t.textContent = titleFor(tab);

      const close = document.createElement('button');
      close.className = 'tab-close';
      close.title = 'Закрыть вкладку';
      close.innerHTML = '<svg viewBox="0 0 16 16"><path d="m4.5 4.5 7 7M11.5 4.5l-7 7"/></svg>';
      // Нажатие на крестик не должно сначала переключать вкладку: иначе панель
      // перерисуется до отпускания кнопки и клик потеряется.
      close.addEventListener('mousedown', (e) => { e.stopPropagation(); e.preventDefault(); });
      close.onclick = (e) => { e.stopPropagation(); send({ type: 'close_tab', id: tab.id }); };

      el.append(b, t);
      if (tab.playing) {
        const p = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
        p.setAttribute('viewBox', '0 0 16 16');
        p.classList.add('playing');
        p.innerHTML = '<path d="M2 6.25v3.5h2.5l3.5 3V3.25l-3.5 3z"/><path d="M10.25 5.25a3.9 3.9 0 0 1 0 5.5M12.15 3.4a6.5 6.5 0 0 1 0 9.2"/>';
        el.append(p);
      }
      el.append(close);
      el.addEventListener('mousedown', (e) => {
        if (e.button === 0 && tab.id !== state.active) send({ type: 'select_tab', id: tab.id });
      });
      // Средняя кнопка мыши закрывает вкладку.
      el.addEventListener('auxclick', (e) => {
        if (e.button === 1) { e.preventDefault(); send({ type: 'close_tab', id: tab.id }); }
      });
      tabsEl.append(el);
    }
    markNarrow();
    sleptBefore = new Set(state.tabs.filter((t) => t.asleep && t.id !== state.active).map((t) => t.id));
  }

  // Когда вкладок много и они сжимаются — оставляем только значок.
  function markNarrow() {
    for (const el of tabsEl.children) el.classList.toggle('narrow', el.offsetWidth < 72);
  }
  addEventListener('resize', markNarrow);

  // ---------- память ----------

  function plural(n, one, few, many) {
    const m10 = n % 10, m100 = n % 100;
    if (m10 === 1 && m100 !== 11) return one;
    if (m10 >= 2 && m10 <= 4 && (m100 < 12 || m100 > 14)) return few;
    return many;
  }

  function renderMemory() {
    const asleep = state.tabs.filter((t) => t.asleep && t.id !== state.active).length;
    const awake = state.tabs.length - asleep;
    const btn = $('memory');
    btn.classList.toggle('low', !!state.memory_low);
    $('memory-text').textContent = asleep
      ? `${awake} ${plural(awake, 'активна', 'активны', 'активны')} · ${asleep} ${plural(asleep, 'спит', 'спят', 'спят')}`
      : `${awake} ${plural(awake, 'вкладка', 'вкладки', 'вкладок')}`;
    const m = state.sleep_minutes;
    const after = m === 60 ? 'час' : `${m} ${plural(m, 'минуту', 'минуты', 'минут')}`;
    btn.title =
      (m === 0
        ? 'Фоновые вкладки не засыпают сами (так выбрано в настройках).'
        : state.memory_low
          ? 'Мало памяти — фоновые вкладки засыпают через 1 минуту.'
          : `Фоновые вкладки засыпают через ${after} без дела.`) +
      ' Спящая вкладка не занимает память.\nНажмите, чтобы усыпить все фоновые вкладки сейчас.';
  }

  // ---------- связь с ядром ----------

  window.druid = {
    onState(next) {
      const switched = next.active !== lastActive;
      lastActive = next.active;
      state = next;
      document.body.classList.toggle('loading', !!next.loading);
      if (next.chrome_height && next.chrome_height !== chromeHeight) {
        chromeHeight = next.chrome_height;
        // Ядро уже выставило панели эту высоту.
        lastSentHeight = chromeHeight;
        syncHeight();
      }
      const barHeight = next.bookmarks_bar ? 30 : 0;
      document.documentElement.style.setProperty('--chrome-h', chromeHeight + 'px');
      document.documentElement.style.setProperty('--main-h', chromeHeight - barHeight + 'px');
      document.body.classList.toggle('no-bmbar', !next.bookmarks_bar);
      const star = $('star');
      star.hidden = !/^https?:/.test(next.url);
      star.classList.toggle('on', !!next.bookmarked);
      star.title = next.bookmarked ? 'Убрать из закладок' : 'Добавить в закладки';
      bookmarks.relayout();
      for (const name of ['one-row', 'two-rows', 'compact']) {
        document.body.classList.toggle('layout-' + name, next.layout === name);
      }
      renderTabs();
      renderMemory();
      renderUpdate();
      vpn.update(next.vpn);
      $('ai').classList.toggle('on', !!next.ai_open);

      // При смене вкладки адрес обновляем всегда; иначе — только если пользователь не печатает.
      if (switched || document.activeElement !== address) {
        address.value = next.url;
        if (switched && document.activeElement === address) {
          omnibox.close();
          address.blur();
        }
      }
    },
    onSuggestions(seq, items) {
      omnibox.onSuggestions(seq, items);
    },
    onLocal(seq, items) {
      omnibox.onLocal(seq, items);
    },
    onBookmarks(bar) {
      bookmarks.render(bar);
    },
    focusAddress() {
      address.focus();
      address.select();
    },
  };

  send({ type: 'shell_ready' });
})();
