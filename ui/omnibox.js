// Адресная строка с выпадающими подсказками.
//
// Список строится из: введённого адреса или запроса, открытых вкладок, подсказок DuckDuckGo
// и пункта «Спросить ИИ». Пока список открыт, панель просит у ядра больше высоты
// (shell_height) и рисует список поверх страницы; вне списка — прозрачная подложка,
// клик по ней закрывает список.
window.DruidOmnibox = function ({ address, send, getState, requestHeight }) {
  const popup = document.getElementById('popup');
  const scrim = document.getElementById('scrim');
  const isMac = /Mac/.test(navigator.platform);
  const AI_HINT = isMac ? '⌘↵' : 'Ctrl+↵';
  const MAX_SUGGESTIONS = 6;
  const MAX_TABS = 2;
  const MAX_LOCAL = 4;

  let items = [];
  let selected = 0;
  let typed = '';        // то, что пользователь напечатал сам
  let remote = [];       // подсказки DuckDuckGo для `typed`
  let local = [];        // совпадения из закладок и истории
  let seq = 0;           // номер последнего запроса подсказок
  let timer = null;
  let open = false;

  // ---------- что считать адресом (как в src/search.rs) ----------

  function isUrlLike(text) {
    const s = text.trim();
    if (!s || /\s/.test(s)) return false;
    if (/^(https?:\/\/|file:\/\/|about:|data:|druid:\/\/)/i.test(s)) return true;
    const host = s.split('/')[0].split(':')[0];
    if (host === 'localhost' || /^\d{1,3}(\.\d{1,3}){3}$/.test(host)) return true;
    const dot = host.lastIndexOf('.');
    return dot > 0 && /^\p{L}{2,}$/u.test(host.slice(dot + 1));
  }

  // ---------- список ----------

  function build() {
    const q = typed.trim();
    const list = [];
    if (!q) return list;

    if (isUrlLike(q)) {
      list.push({ kind: 'go', text: q, label: 'Перейти' });
    } else {
      list.push({ kind: 'search', text: q, label: getState().search_name || 'Поиск' });
    }

    const needle = q.toLowerCase();
    const state = getState();
    const tabs = state.tabs
      .filter((t) => t.id !== state.active)
      .filter((t) => (t.title || '').toLowerCase().includes(needle) || (t.url || '').toLowerCase().includes(needle))
      .slice(0, MAX_TABS);
    for (const t of tabs) {
      list.push({ kind: 'tab', text: t.title || t.url, sub: t.url, tabId: t.id, label: 'Перейти на вкладку' });
    }

    const tabUrls = new Set(state.tabs.map((t) => t.url));
    for (const m of local.slice(0, MAX_LOCAL)) {
      if (tabUrls.has(m.url)) continue;
      list.push({
        kind: m.bookmark ? 'bookmark' : 'history',
        text: m.title || m.url,
        sub: m.url,
        url: m.url,
        label: m.bookmark ? 'Закладка' : 'История',
      });
    }
    const localCount = list.length - 1 - tabs.length;

    // Когда есть совпадения из истории, подсказок поиска показываем чуть меньше.
    const maxSuggest = MAX_SUGGESTIONS - Math.min(localCount, 2);
    let suggestCount = 0;
    for (const s of remote) {
      if (suggestCount >= maxSuggest) break;
      if (s.toLowerCase() === needle) continue;
      list.push({ kind: 'suggest', text: s });
      suggestCount++;
    }

    if (!isUrlLike(q)) list.push({ kind: 'ai', text: q, label: AI_HINT });
    return list;
  }

  const ICONS = {
    search: '<circle cx="7.25" cy="7.25" r="4.25"/><path d="m10.25 10.25 2.75 2.75"/>',
    suggest: '<circle cx="7.25" cy="7.25" r="4.25"/><path d="m10.25 10.25 2.75 2.75"/>',
    go: '<circle cx="8" cy="8" r="5.5"/><path d="M2.5 8h11M8 2.5c1.6 1.6 2.3 3.5 2.3 5.5S9.6 11.9 8 13.5C6.4 11.9 5.7 10 5.7 8S6.4 4.1 8 2.5z"/>',
    tab: '<rect x="2.5" y="3.5" width="11" height="9" rx="2"/><path d="M2.5 6.5h11"/>',
    ai: '<path d="M8 2.5 9.3 6.7 13.5 8 9.3 9.3 8 13.5 6.7 9.3 2.5 8 6.7 6.7z"/>',
    history: '<circle cx="8" cy="8" r="5.5"/><path d="M8 5v3.2l2 1.3"/>',
    bookmark: '<path d="M8 2.84 L9.62 6.32 L13.42 6.78 L10.62 9.39 L11.35 13.16 L8 11.29 L4.65 13.16 L5.38 9.39 L2.58 6.78 L6.38 6.32z"/>',
  };

  function textNode(item) {
    const span = document.createElement('span');
    span.className = 'item-text';
    if (item.kind === 'ai') {
      span.append('Спросить ИИ ');
      const q = document.createElement('span');
      q.className = 'muted';
      q.textContent = item.text;
      span.append(q);
    } else if (item.kind === 'suggest' && item.text.toLowerCase().startsWith(typed.trim().toLowerCase())) {
      // Как в обычных браузерах: введённое — обычным, дописанное — жирным.
      const n = typed.trim().length;
      span.append(item.text.slice(0, n));
      const b = document.createElement('b');
      b.textContent = item.text.slice(n);
      span.append(b);
    } else {
      span.textContent = item.text;
    }
    if ((item.kind === 'tab' || item.kind === 'history' || item.kind === 'bookmark') && item.sub && item.sub !== item.text) {
      const sub = document.createElement('span');
      sub.className = 'muted';
      sub.textContent = ' — ' + item.sub;
      span.append(sub);
    }
    return span;
  }

  function render() {
    popup.textContent = '';
    items.forEach((item, i) => {
      const row = document.createElement('div');
      row.className = 'item ' + item.kind;
      row.classList.toggle('selected', i === selected);

      const icon = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
      icon.setAttribute('viewBox', '0 0 16 16');
      icon.innerHTML = ICONS[item.kind];
      row.append(icon, textNode(item));

      if (item.label) {
        const label = document.createElement('span');
        label.className = 'item-label';
        label.textContent = item.label;
        row.append(label);
      }

      row.addEventListener('mousemove', () => {
        if (selected !== i) { selected = i; render(); }
      });
      row.addEventListener('mousedown', (e) => {
        e.preventDefault(); // не терять фокус адресной строки
        pick(item, e.metaKey || e.ctrlKey);
      });
      popup.append(row);
    });
    layout();
  }

  function layout() {
    const box = document.getElementById('omnibox').getBoundingClientRect();
    // Список не уже 460px, но и не шире окна.
    const width = Math.min(Math.max(box.width, 460), innerWidth - 16);
    const left = Math.max(8, Math.min(box.left, innerWidth - width - 8));
    popup.style.left = left + 'px';
    popup.style.width = width + 'px';
    popup.style.top = box.bottom + 6 + 'px';
    // Класс ставим до замера: у скрытого списка высота нулевая.
    document.body.classList.toggle('popup-open', open && items.length > 0);
    requestHeight('omnibox', open && items.length ? Math.ceil(box.bottom + 6 + popup.offsetHeight + 16) : 0);
  }

  function update() {
    items = build();
    selected = Math.min(selected, Math.max(items.length - 1, 0));
    open = items.length > 0;
    render();
  }

  function close() {
    if (!open && !items.length) return;
    open = false;
    items = [];
    remote = [];
    local = [];
    popup.textContent = '';
    clearTimeout(timer);
    seq++; // ответы на старые запросы больше не нужны
    layout();
  }

  // ---------- выбор ----------

  function pick(item, askAi) {
    const text = item ? item.text : address.value;
    if (askAi && text.trim()) {
      send({ type: 'ask_ai', query: text });
    } else if (item && item.kind === 'tab') {
      send({ type: 'select_tab', id: item.tabId });
    } else if (item && item.url) {
      send({ type: 'open_bookmark', url: item.url, new_tab: false });
    } else if (item && item.kind === 'ai') {
      send({ type: 'ask_ai', query: item.text });
    } else if (text.trim()) {
      send({ type: 'navigate', input: text });
    }
    close();
    address.blur();
  }

  // ---------- ввод ----------

  address.addEventListener('input', () => {
    typed = address.value;
    selected = 0;
    if (!typed.trim()) { close(); return; }
    // Подсказки отбрасываем сразу, если запрос перестал с ними совпадать.
    remote = remote.filter((s) => s.toLowerCase().startsWith(typed.trim().toLowerCase()));
    const words = typed.trim().toLowerCase().split(/\s+/);
    local = local.filter((m) => words.every((w) => (m.url + ' ' + m.title).toLowerCase().includes(w)));
    update();

    clearTimeout(timer);
    if (isUrlLike(typed)) return;
    const mySeq = ++seq;
    const query = typed;
    timer = setTimeout(() => send({ type: 'suggest', query, seq: mySeq }), 120);
  });

  address.addEventListener('keydown', (e) => {
    if (e.isComposing) return;
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      if (!open) return;
      e.preventDefault();
      const step = e.key === 'ArrowDown' ? 1 : -1;
      selected = (selected + step + items.length) % items.length;
      const item = items[selected];
      // Стрелками подставляем текст подсказки в строку, как в обычных браузерах.
      address.value = item.url || (item.kind === 'suggest' || item.kind === 'search' || item.kind === 'go' ? item.text : typed);
      render();
    } else if (e.key === 'Enter') {
      e.preventDefault();
      const askAi = e.metaKey || e.ctrlKey;
      pick(open ? items[selected] : null, askAi);
    } else if (e.key === 'Escape') {
      e.preventDefault();
      if (open) {
        close();
        address.value = typed;
      } else {
        address.value = getState().url;
        address.blur();
      }
    }
  });

  address.addEventListener('blur', close);
  scrim.addEventListener('mousedown', (e) => { e.preventDefault(); address.blur(); });
  addEventListener('resize', () => { if (open) layout(); });

  return {
    onSuggestions(forSeq, list) {
      if (forSeq !== seq || !open) return;
      remote = list;
      update();
    },
    onLocal(forSeq, list) {
      if (forSeq !== seq || !open) return;
      local = list;
      update();
    },
    close,
  };
};
