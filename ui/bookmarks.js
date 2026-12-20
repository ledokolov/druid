// Панель закладок под адресной строкой.
//
// Ссылки открываются кликом (⌘/Ctrl или средняя кнопка — в новой вкладке).
// Папка открывает меню; вложенные папки раскрываются в том же меню.
// То, что не влезло в ширину окна, уходит в меню «»».
window.DruidBookmarks = function ({ send, requestHeight }) {
  const bar = document.getElementById('bmbar');
  const menu = document.getElementById('bm-menu');
  const scrim = document.getElementById('scrim');
  const COLORS = ['#3b82f6', '#16a34a', '#db2777', '#ea580c', '#d97706', '#7c3aed', '#0891b2', '#dc2626'];
  const FOLDER = '<path d="M2.5 4.5a1 1 0 0 1 1-1h3l1.5 1.5h4.5a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1h-9a1 1 0 0 1-1-1z"/>';
  const BACK = '<path d="M10.25 3.5 5.75 8l4.5 4.5"/>';
  const CHEVRON = '<path d="M5.75 3.5 10.25 8l-4.5 4.5"/>';
  const OPEN = '<path d="M9 3h4v4M13 3 7.5 8.5M11.5 9.5V13h-8.5V4.5H6.5"/>';
  const OPEN_NEW = '<rect x="2.5" y="3.5" width="11" height="9" rx="1.5"/><path d="M8 6v4M6 8h4"/>';
  const EDIT = '<path d="M10.25 3.75 12.25 5.75 5.75 12.25h-2v-2z"/>';
  const TRASH = '<path d="M3 4.5h10M6.5 4.5V3h3v1.5M4.5 4.5l.6 8.5h5.8l.6-8.5"/>';

  let nodes = [];
  let stack = [];       // открытые папки в меню: [{ title, children }]
  let anchor = null;    // кнопка на панели, от которой открыто меню

  function host(url) {
    try { return new URL(url).hostname.replace(/^www\./, ''); } catch (_) { return ''; }
  }

  function fav(node) {
    const h = host(node.url);
    let hash = 0;
    for (const ch of h) hash = (hash * 31 + ch.charCodeAt(0)) >>> 0;
    const el = document.createElement('i');
    el.className = 'fav';
    el.style.background = COLORS[hash % COLORS.length];
    el.textContent = ((node.title || h).trim()[0] || '?').toUpperCase();
    return el;
  }

  function svg(path) {
    const el = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    el.setAttribute('viewBox', '0 0 16 16');
    el.innerHTML = path;
    return el;
  }

  function label(text) {
    const s = document.createElement('span');
    s.textContent = text;
    return s;
  }

  function openLink(node, e) {
    const newTab = e.metaKey || e.ctrlKey || e.button === 1;
    send({ type: 'open_bookmark', url: node.url, new_tab: newTab });
    closeMenu();
  }

  // ---------- панель ----------

  function render(next) {
    nodes = next || [];
    closeMenu();
    bar.textContent = '';
    if (!nodes.length) return;
    for (const node of nodes) {
      const b = document.createElement('button');
      b.className = 'bm';
      b._node = node;
      if (node.kind === 'folder') {
        b.append(svg(FOLDER), label(node.title || 'Папка'));
        b.title = node.title;
        b.addEventListener('mousedown', (e) => {
          if (e.button !== 0) return;
          e.preventDefault();
          if (anchor === b) closeMenu();
          else openMenu(b, node.title, node.children);
        });
      } else {
        b.append(fav(node), label(node.title || host(node.url)));
        b.title = (node.title ? node.title + '\n' : '') + node.url;
        b.addEventListener('click', (e) => openLink(node, e));
        b.addEventListener('auxclick', (e) => { if (e.button === 1) openLink(node, e); });
      }
      b.addEventListener('contextmenu', (e) => { e.preventDefault(); openContext(b, node); });
      bar.append(b);
    }
    const more = document.createElement('button');
    more.className = 'bm more';
    more.title = 'Остальные закладки';
    more.textContent = '»';
    more.addEventListener('mousedown', (e) => {
      if (e.button !== 0) return;
      e.preventDefault();
      if (anchor === more) { closeMenu(); return; }
      const hidden = [...bar.querySelectorAll('.bm:not(.more)')].filter((el) => el.hidden).map((el) => el._node);
      openMenu(more, 'Закладки', hidden);
    });
    bar.append(more);
    relayout();
  }

  // Прячем то, что не влезло, и показываем «»», если что-то спрятано.
  function relayout() {
    const items = [...bar.querySelectorAll('.bm:not(.more)')];
    const more = bar.querySelector('.bm.more');
    if (!more) return;
    items.forEach((el) => { el.hidden = false; });
    more.hidden = false;
    const limit = bar.clientWidth - more.offsetWidth - 16;
    let overflow = false;
    for (const el of items) {
      if (overflow || el.offsetLeft + el.offsetWidth > limit) {
        el.hidden = true;
        overflow = true;
      }
    }
    more.hidden = !overflow;
  }

  // ---------- меню папки ----------

  function openMenu(button, title, children) {
    anchor = button;
    stack = [{ title, children }];
    bar.querySelectorAll('.bm.open').forEach((el) => el.classList.remove('open'));
    button.classList.add('open');
    document.body.classList.add('menu-open');
    renderMenu();
  }

  function renderMenu() {
    const { children } = stack[stack.length - 1];
    menu.textContent = '';
    if (stack.length > 1) {
      const back = document.createElement('div');
      back.className = 'bm-row back';
      back.append(svg(BACK), label(stack[stack.length - 2].title || 'Назад'));
      back.addEventListener('mousedown', (e) => { e.preventDefault(); stack.pop(); renderMenu(); });
      const sep = document.createElement('div');
      sep.className = 'bm-sep';
      menu.append(back, sep);
    }
    if (!children.length) {
      const empty = document.createElement('div');
      empty.className = 'bm-row empty';
      empty.append(label('Пусто'));
      menu.append(empty);
    }
    for (const node of children) {
      const row = document.createElement('div');
      row.className = 'bm-row';
      if (node.kind === 'folder') {
        row.append(svg(FOLDER), label(node.title || 'Папка'), svg(CHEVRON));
        row.addEventListener('mousedown', (e) => {
          e.preventDefault();
          stack.push({ title: node.title, children: node.children });
          renderMenu();
        });
      } else {
        row.append(fav(node), label(node.title || host(node.url)));
        row.title = node.url;
        row.addEventListener('mouseup', (e) => { if (e.button === 0) openLink(node, e); });
      }
      row.addEventListener('contextmenu', (e) => { e.preventDefault(); e.stopPropagation(); openContext(anchor, node); });
      menu.append(row);
    }
    placeMenu();
  }

  // ---------- меню по правому клику ----------

  function openContext(button, node) {
    anchor && anchor.classList.remove('open');
    anchor = button;
    stack = [];
    button.classList.add('open');
    document.body.classList.add('menu-open');
    menu.textContent = '';
    const item = (icon, text, fn, cls) => {
      const row = document.createElement('div');
      row.className = 'bm-row' + (cls ? ' ' + cls : '');
      row.append(svg(icon), label(text));
      row.addEventListener('mouseup', (e) => { if (e.button === 0) { fn(); closeMenu(); } });
      menu.append(row);
    };
    if (node.kind === 'folder') {
      item(FOLDER, 'Открыть все в новых вкладках', () => {
        for (const n of node.children) if (n.kind === 'link') send({ type: 'open_bookmark', url: n.url, new_tab: true });
      });
    } else {
      item(OPEN, 'Открыть', () => send({ type: 'open_bookmark', url: node.url, new_tab: false }));
      item(OPEN_NEW, 'Открыть в новой вкладке', () => send({ type: 'open_bookmark', url: node.url, new_tab: true }));
    }
    item(EDIT, 'Переименовать…', () => send({ type: 'open_library' }));
    menu.append(Object.assign(document.createElement('div'), { className: 'bm-sep' }));
    item(TRASH, node.kind === 'folder' ? 'Удалить папку' : 'Удалить с панели', () => send({ type: 'remove_bookmark', id: node.id }), 'danger');
    placeMenu();
  }

  function placeMenu() {
    const box = anchor.getBoundingClientRect();
    const width = menu.offsetWidth;
    menu.style.left = Math.max(8, Math.min(box.left, innerWidth - width - 8)) + 'px';
    menu.style.top = box.bottom + 4 + 'px';
    requestHeight('bookmarks', Math.ceil(box.bottom + 4 + menu.offsetHeight + 16));
  }

  function closeMenu() {
    if (!anchor) return;
    anchor.classList.remove('open');
    anchor = null;
    stack = [];
    menu.textContent = '';
    document.body.classList.remove('menu-open');
    requestHeight('bookmarks', 0);
  }

  scrim.addEventListener('mousedown', closeMenu);
  addEventListener('keydown', (e) => { if (e.key === 'Escape') closeMenu(); });
  addEventListener('blur', closeMenu);
  // Закрываем только при смене ширины: высота меняется, когда панель вытягивается под само меню.
  let width = innerWidth;
  addEventListener('resize', () => {
    if (innerWidth === width) return;
    width = innerWidth;
    closeMenu();
    relayout();
  });

  return { render, relayout, close: closeMenu };
};
