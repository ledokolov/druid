// Страница «Закладки и история».
(() => {
  const $ = (id) => document.getElementById(id);
  const send = (msg) => window.ipc.postMessage(JSON.stringify(msg));

  const COLORS = ['#3b82f6', '#16a34a', '#db2777', '#ea580c', '#d97706', '#7c3aed', '#0891b2', '#dc2626'];
  const ICON = {
    folder: '<path d="M2.5 4.5a1 1 0 0 1 1-1h3l1.5 1.5h4.5a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1h-9a1 1 0 0 1-1-1z"/>',
    chev: '<path d="m6 3 5 5-5 5"/>',
    edit: '<path d="M10.5 3.5 12.5 5.5 6 12H4v-2z"/>',
    remove: '<path d="m4 4 8 8M12 4l-8 8"/>',
  };

  let state = { bar: [], other: [], history: [], history_total: 0 };
  let historyView = null;     // результаты поиска по истории (или null — недавние)
  const openFolders = new Set();

  // ---------- общее ----------

  function host(url) {
    try { return new URL(url).hostname.replace(/^www\./, ''); } catch (_) { return url; }
  }

  function el(tag, cls, text) {
    const e = document.createElement(tag);
    if (cls) e.className = cls;
    if (text !== undefined) e.textContent = text;
    return e;
  }

  function svg(name, cls) {
    const e = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    e.setAttribute('viewBox', '0 0 16 16');
    if (cls) e.setAttribute('class', cls);
    e.innerHTML = ICON[name];
    return e;
  }

  function fav(url, title) {
    const h = host(url);
    let hash = 0;
    for (const ch of h) hash = (hash * 31 + ch.charCodeAt(0)) >>> 0;
    const f = el('i', 'fav', ((title || h).trim()[0] || '?').toUpperCase());
    f.style.background = COLORS[hash % COLORS.length];
    return f;
  }

  function action(name, title, fn) {
    const b = el('button');
    b.title = title;
    b.append(svg(name));
    b.onclick = (e) => { e.stopPropagation(); fn(); };
    return b;
  }

  function openUrl(url, e) {
    send({ type: 'open_bookmark', url, new_tab: !!(e && (e.metaKey || e.ctrlKey || e.button === 1)) });
  }

  function linkTitle(url, title) {
    const t = el('span', 'title', title || host(url));
    t.title = url;
    t.addEventListener('click', (e) => openUrl(url, e));
    t.addEventListener('auxclick', (e) => { if (e.button === 1) openUrl(url, e); });
    return t;
  }

  // ---------- вкладки страницы ----------

  function show(which) {
    $('bookmarks').hidden = which !== 'bookmarks';
    $('history').hidden = which !== 'history';
    $('tab-bookmarks').classList.toggle('on', which === 'bookmarks');
    $('tab-history').classList.toggle('on', which === 'history');
  }
  $('tab-bookmarks').onclick = () => show('bookmarks');
  $('tab-history').onclick = () => show('history');

  // ---------- закладки ----------

  function startRename(row, node) {
    const input = el('input', 'rename');
    input.value = node.title;
    row.querySelector('.title').replaceWith(input);
    input.addEventListener('click', (e) => e.stopPropagation());
    input.focus();
    input.select();
    let done = false;
    const finish = (save) => {
      if (done) return;
      done = true;
      const title = input.value.trim();
      if (save && title && title !== node.title) {
        send({ type: 'rename_bookmark', id: node.id, title });
      } else {
        renderBookmarks();
      }
    };
    input.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') finish(true);
      if (e.key === 'Escape') finish(false);
    });
    input.addEventListener('blur', () => finish(true));
  }

  function count(node) {
    return node.children.reduce((n, c) => n + (c.kind === 'folder' ? count(c) : 1), 0);
  }

  function plural(n) {
    const m10 = n % 10, m100 = n % 100;
    if (m10 === 1 && m100 !== 11) return 'закладка';
    if (m10 >= 2 && m10 <= 4 && (m100 < 12 || m100 > 14)) return 'закладки';
    return 'закладок';
  }

  // Строка закладки или папки; при поиске папки раскрыты, а без совпадений — скрыты.
  function nodeRow(node, filter) {
    const wrap = el('div');
    const row = el('div', 'row');
    const actions = el('span', 'actions');
    actions.append(
      action('edit', 'Переименовать', () => startRename(row, node)),
      action('remove', node.kind === 'folder' ? 'Удалить папку со всем содержимым' : 'Удалить закладку',
        () => send({ type: 'remove_bookmark', id: node.id })),
    );

    if (node.kind === 'folder') {
      const kids = el('div', 'children');
      for (const child of node.children) {
        const r = nodeRow(child, filter);
        if (r) kids.append(r);
      }
      if (filter && !kids.children.length) return null;
      const open = !!filter || openFolders.has(node.id);
      kids.hidden = !open;
      row.classList.add('folder');
      row.classList.toggle('open', open);
      const n = count(node);
      row.append(svg('chev', 'chev'), svg('folder'), el('span', 'title', node.title || 'Папка'), el('span', 'url', n + ' ' + plural(n)), actions);
      row.onclick = () => {
        if (openFolders.has(node.id)) openFolders.delete(node.id); else openFolders.add(node.id);
        renderBookmarks();
      };
      wrap.append(row, kids);
    } else {
      if (filter && !(node.title + ' ' + node.url).toLowerCase().includes(filter)) return null;
      row.append(fav(node.url, node.title), linkTitle(node.url, node.title), el('span', 'url', host(node.url)), actions);
      wrap.append(row);
    }
    return wrap;
  }

  function renderBookmarks() {
    const list = $('bm-list');
    const filter = $('bm-search').value.trim().toLowerCase();
    list.textContent = '';
    for (const [name, nodes] of [['Панель закладок', state.bar], ['Другие закладки', state.other]]) {
      const rows = nodes.map((n) => nodeRow(n, filter)).filter(Boolean);
      if (rows.length) list.append(el('div', 'group-title', name), ...rows);
    }
    if (!list.children.length) {
      const empty = el('div', 'empty');
      if (filter) {
        empty.textContent = 'Ничего не нашлось';
      } else {
        empty.append('Закладок пока нет. Нажмите звёздочку в адресной строке или ');
        const a = el('a', '', 'импортируйте их из Chrome');
        a.onclick = () => send({ type: 'open_settings' });
        empty.append(a, '.');
      }
      list.append(empty);
    }
  }

  $('bm-search').addEventListener('input', renderBookmarks);
  $('import').onclick = () => send({ type: 'open_settings' });

  // ---------- история ----------

  function dayTitle(ts) {
    const d = new Date(ts * 1000);
    const today = new Date();
    const start = (x) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
    const diff = Math.round((start(today) - start(d)) / 86400000);
    if (diff === 0) return 'Сегодня';
    if (diff === 1) return 'Вчера';
    const opts = { weekday: 'long', day: 'numeric', month: 'long' };
    if (d.getFullYear() !== today.getFullYear()) opts.year = 'numeric';
    const s = d.toLocaleDateString('ru-RU', opts);
    return s[0].toUpperCase() + s.slice(1);
  }

  function renderHistory() {
    const list = $('h-list');
    const items = historyView ? historyView.items : state.history;
    list.textContent = '';
    let day = null;
    for (const e of items) {
      const title = dayTitle(e.last);
      if (title !== day) {
        day = title;
        list.append(el('div', 'group-title', title));
      }
      const row = el('div', 'row');
      const time = new Date(e.last * 1000).toLocaleTimeString('ru-RU', { hour: '2-digit', minute: '2-digit' });
      const actions = el('span', 'actions');
      actions.append(action('remove', 'Удалить из истории', () => send({ type: 'remove_history', url: e.url })));
      row.append(el('span', 'time', time), fav(e.url, e.title), linkTitle(e.url, e.title), el('span', 'url', host(e.url)), actions);
      list.append(row);
    }
    if (!items.length) list.append(el('div', 'empty', historyView ? 'Ничего не нашлось' : 'История пуста'));
    const total = state.history_total;
    $('h-note').textContent = historyView
      ? (items.length >= 1500 ? 'Показаны первые 1500 совпадений — уточните запрос.' : '')
      : (total > items.length ? `Показаны последние ${items.length} из ${total}. Поиск ищет по всей истории.` : '');
  }

  let searchTimer = null;
  $('h-search').addEventListener('input', () => {
    clearTimeout(searchTimer);
    const q = $('h-search').value.trim();
    if (!q) { historyView = null; renderHistory(); return; }
    searchTimer = setTimeout(() => send({ type: 'search_history', query: q }), 150);
  });

  // Очистка — в два нажатия, чтобы не стереть историю случайно.
  let armTimer = null;
  function disarm() {
    $('clear').classList.remove('armed');
    $('clear').textContent = 'Очистить историю';
  }
  $('clear').onclick = () => {
    if ($('clear').classList.contains('armed')) {
      clearTimeout(armTimer);
      disarm();
      send({ type: 'clear_history' });
      return;
    }
    $('clear').classList.add('armed');
    $('clear').textContent = 'Точно очистить?';
    armTimer = setTimeout(disarm, 3000);
  };

  // ---------- связь с ядром ----------

  window.druidLibrary = {
    onState(next) {
      state = next;
      renderBookmarks();
      const q = $('h-search').value.trim();
      if (q) send({ type: 'search_history', query: q });
      else { historyView = null; renderHistory(); }
    },
    onSearch(result) {
      if (result.query.trim() !== $('h-search').value.trim()) return;
      historyView = result;
      renderHistory();
    },
  };

  send({ type: 'library_ready' });
})();
