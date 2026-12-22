// Страница настроек Druid. Каждое изменение сразу сохраняется и применяется ко всему окну.
(() => {
  const $ = (id) => document.getElementById(id);
  const send = (msg) => window.ipc.postMessage(JSON.stringify(msg));
  const isMac = /Mac/.test(navigator.platform);

  let state = null;

  function el(tag, cls, text) {
    const e = document.createElement(tag);
    if (cls) e.className = cls;
    if (text !== undefined) e.textContent = text;
    return e;
  }

  function plural(n, one, few, many) {
    const m10 = n % 10, m100 = n % 100;
    const w = m10 === 1 && m100 !== 11 ? one : m10 >= 2 && m10 <= 4 && (m100 < 12 || m100 > 14) ? few : many;
    return `${n} ${w}`;
  }

  function save(patch) {
    const settings = { ...state.settings, ...patch };
    state.settings = settings;
    render();
    send({ type: 'save_settings', settings });
  }

  // ---------- меню и разделы ----------

  const ICONS = {
    general: '<path d="M12.57 6.88 L14.03 7.09 L14.03 8.91 L12.57 9.12 L12.02 10.44 L12.91 11.62 L11.62 12.91 L10.44 12.02 L9.12 12.57 L8.91 14.03 L7.09 14.03 L6.88 12.57 L5.56 12.02 L4.38 12.91 L3.09 11.62 L3.98 10.44 L3.43 9.12 L1.97 8.91 L1.97 7.09 L3.43 6.88 L3.98 5.56 L3.09 4.38 L4.38 3.09 L5.56 3.98 L6.88 3.43 L7.09 1.97 L8.91 1.97 L9.12 3.43 L10.44 3.98 L11.62 3.09 L12.91 4.38 L12.02 5.56z"/><circle cx="8" cy="8" r="2"/>',
    appearance: '<circle cx="8" cy="8" r="5.5"/><path d="M8 2.5v11A5.5 5.5 0 0 0 8 2.5z" fill="currentColor"/>',
    newtab: '<rect x="2.5" y="3" width="11" height="10" rx="1.5"/><path d="M2.5 6h11M8 8v3M6.5 9.5h3"/>',
    tabs: '<path d="M13.2 9.6A5.4 5.4 0 1 1 6.4 2.8a4.2 4.2 0 0 0 6.8 6.8z"/>',
    privacy: '<path d="M8 2 3 4v4c0 3 2.2 5.2 5 6 2.8-.8 5-3 5-6V4z"/>',
    vpn: '<path d="M8 2 13 3.9v3.6c0 3-2.1 5.4-5 6.5-2.9-1.1-5-3.5-5-6.5V3.9z"/><path d="M5.5 8h5M8 5.5v5"/>',
    bookmarks: '<path d="M4.5 2.5h7v11L8 11l-3.5 2.5z"/>',
    ai: '<path d="M8 2.5 9.3 6.7 13.5 8 9.3 9.3 8 13.5 6.7 9.3 2.5 8 6.7 6.7z"/>',
    plugins: '<path d="M5.25 2.5h4v2.5a1.5 1.5 0 1 1 0 3V13.5h-4V11a1.5 1.5 0 1 0 0-3V5.5z"/>',
    updates: '<path d="M8 2.5v8M4.5 7 8 10.5 11.5 7M3 13.5h10"/>',
    about: '<circle cx="8" cy="8" r="5.5"/><path d="M8 7.5V11M8 5h.01"/>',
  };
  const panes = [...document.querySelectorAll('.pane')];
  let current = 'general';

  for (const pane of panes) {
    const a = el('a');
    a.dataset.pane = pane.dataset.pane;
    a.innerHTML = `<svg viewBox="0 0 16 16">${ICONS[pane.dataset.icon] || ''}</svg>`;
    a.append(pane.dataset.title);
    a.onclick = () => show(pane.dataset.pane);
    $('nav').append(a);
  }

  function show(name) {
    if (!panes.some((p) => p.dataset.pane === name)) name = 'general';
    current = name;
    $('find').value = '';
    clearFind();
    for (const p of panes) p.hidden = p.dataset.pane !== name;
    for (const a of $('nav').children) a.classList.toggle('on', a.dataset.pane === name);
    history.replaceState(null, '', '#' + name);
    scrollTo(0, 0);
    if (name === 'bookmarks' && !importScanned) { importScanned = true; send({ type: 'import_scan' }); }
  }

  // ---------- поиск по настройкам ----------

  const items = () => document.querySelectorAll('.pane .row, .pane .block, .pane .warn');

  function clearFind() {
    document.body.classList.remove('finding');
    items().forEach((i) => { i.hidden = false; });
    document.querySelectorAll('.pane .card, .pane h3, .pane .actions').forEach((c) => { c.hidden = false; });
    $('find-miss').hidden = true;
  }

  $('find').addEventListener('input', () => {
    const q = $('find').value.trim().toLowerCase();
    if (!q) { show(current); return; }
    document.body.classList.add('finding');
    let any = false;
    for (const pane of panes) {
      let paneHit = false;
      for (const i of pane.querySelectorAll('.row, .block, .warn')) {
        const hit = i.textContent.toLowerCase().includes(q);
        i.hidden = !hit;
        paneHit ||= hit;
      }
      pane.querySelectorAll('.card').forEach((c) => { c.hidden = ![...c.children].some((ch) => !ch.hidden); });
      pane.querySelectorAll('.actions').forEach((a) => { a.hidden = true; });
      pane.hidden = !paneHit;
      any ||= paneHit;
    }
    for (const a of $('nav').children) a.classList.remove('on');
    $('find-miss').hidden = any;
  });

  // ---------- общие переключатели ----------

  document.querySelectorAll('input[data-setting]').forEach((input) => {
    input.addEventListener('change', () => save({ [input.dataset.setting]: input.checked }));
  });

  document.querySelectorAll('.kbd').forEach((k) => { k.textContent = isMac ? k.dataset.mac : k.dataset.pc; });

  // ---------- основные ----------

  $('def-btn').onclick = () => {
    $('def-btn').disabled = true;
    send({ type: 'set_default_browser' });
    setTimeout(() => { $('def-btn').disabled = false; }, 4000);
  };

  function renderGeneral() {
    const s = state.settings;
    const d = state.default_browser || {};
    $('def-pill').className = 'pill ' + (d.is_default ? 'ok' : 'no');
    $('def-pill').textContent = d.is_default === true ? 'Да' : d.is_default === false ? 'Нет' : '';
    $('def-btn').hidden = !d.can_set;
    $('def-sub').textContent = d.is_default
      ? 'Ссылки из других программ открываются в Druid.'
      : (d.hint || 'Ссылки из почты, мессенджеров и документов будут открываться в Druid.');

    const startup = $('startup');
    startup.textContent = '';
    for (const [id, name, what] of [
      ['restore', 'Открывать вкладки прошлого сеанса', 'как было'],
      ['newtab', 'Открывать новую вкладку', 'с чистого листа'],
    ]) {
      const opt = el('label', 'opt' + (s.startup === id ? ' on' : ''));
      const radio = el('input');
      radio.type = 'radio';
      radio.name = 'startup';
      radio.checked = s.startup === id;
      radio.onchange = () => save({ startup: id });
      opt.append(radio, el('span', '', name), el('span', 'what', what));
      startup.append(opt);
    }

    const engine = $('engine');
    if (!engine.options.length) {
      for (const e of state.engines) engine.append(new Option(e.name, e.id));
      engine.onchange = () => save({ search_engine: engine.value });
    }
    engine.value = s.search_engine;
  }

  // ---------- внешний вид ----------

  const ACCENTS = ['#7c8cff', '#5aa9ff', '#22c3c3', '#5fd38d', '#ffd400', '#ff9f43', '#ff6b81', '#d98cff'];
  const LAYOUTS = [
    { id: 'one-row', name: 'Одна строка', desc: 'Вкладки и адрес рядом',
      scheme: '<div class="r"><span class="i"></span><span class="t"></span><span class="t"></span><span class="a short"></span></div>' },
    { id: 'two-rows', name: 'Две строки', desc: 'Вкладки над адресом',
      scheme: '<div class="r"><span class="t"></span><span class="t"></span><span class="t"></span></div><div class="r"><span class="i"></span><span class="a"></span></div>' },
    { id: 'compact', name: 'Компактная', desc: 'Вкладки значками, адрес шире',
      scheme: '<div class="r"><span class="i"></span><span class="i"></span><span class="i"></span><span class="a"></span></div>' },
  ];

  function renderAppearance() {
    const s = state.settings;
    const theme = state.themes.find((t) => t.id === s.theme) || state.themes[0];

    const themes = $('themes');
    themes.textContent = '';
    for (const t of state.themes) {
      const b = el('button', 'theme' + (t.id === s.theme ? ' on' : ''));
      const accent = s.accent || t.accent;
      b.innerHTML = `
        <span class="mini" style="background:${t.bg}">
          <span class="strip" style="background:${t.strip}"></span>
          <span class="bar" style="background:${t.bg}"><span class="addr" style="background:${t.surface}"></span></span>
          <span class="page" style="background:${t.surface}">
            <span class="dot" style="background:${accent}"></span><span class="dot" style="background:${t.muted}"></span><span class="dot" style="background:${t.muted}"></span>
          </span>
        </span>
        <span class="name"></span>`;
      b.querySelector('.name').textContent = t.name;
      b.onclick = () => save({ theme: t.id });
      themes.append(b);
    }

    const accents = $('accents');
    accents.textContent = '';
    const own = el('button', 'swatch theme-accent' + (!s.accent ? ' on' : ''), 'A');
    own.style.background = theme.accent;
    own.title = 'Как в теме';
    own.onclick = () => save({ accent: '' });
    accents.append(own);
    for (const c of ACCENTS) {
      const b = el('button', 'swatch' + (s.accent.toLowerCase() === c ? ' on' : ''));
      b.style.background = c;
      b.title = c;
      b.onclick = () => save({ accent: c });
      accents.append(b);
    }
    const custom = el('label', 'custom');
    const picker = el('input');
    picker.type = 'color';
    picker.value = s.accent || theme.accent;
    picker.addEventListener('change', () => save({ accent: picker.value }));
    custom.append(picker, 'Свой цвет');
    accents.append(custom);

    const layouts = $('layouts');
    layouts.textContent = '';
    for (const l of LAYOUTS) {
      const b = el('button', 'layout' + (l.id === s.layout ? ' on' : ''));
      b.innerHTML = `<span class="scheme">${l.scheme}</span><span class="name"></span><span class="desc"></span>`;
      b.querySelector('.name').textContent = l.name;
      b.querySelector('.desc').textContent = l.desc;
      b.onclick = () => save({ layout: l.id });
      layouts.append(b);
    }
  }

  // ---------- новая вкладка ----------

  const BACKGROUNDS = [
    ['aurora', 'Сияние'], ['dusk', 'Закат'], ['forest', 'Лес'], ['ocean', 'Океан'],
    ['sand', 'Песок'], ['mono', 'Точки'], ['none', 'Без фона'],
  ];

  function renderNewtab() {
    const s = state.settings;
    const bgs = $('bgs');
    bgs.textContent = '';
    const list = [...BACKGROUNDS];
    if (state.has_custom || s.newtab_background === 'custom') list.push(['custom', 'Своя']);
    for (const [id, name] of list) {
      const b = el('button', `bg bg-${id}` + (s.newtab_background === id ? ' on' : ''));
      if (id === 'custom') b.style.backgroundImage = `url("background-image?${state.bg_version || ''}")`;
      b.append(el('span', '', name));
      b.onclick = () => save({ newtab_background: id });
      bgs.append(b);
    }
    const up = el('button', 'bg upload', 'Загрузить картинку…');
    up.onclick = () => $('bg-file').click();
    bgs.append(up);

    const r = s.region;
    $('region-now').textContent = r ? `Сейчас: ${[r.name, r.admin, r.country].filter(Boolean).join(', ')}` : 'Город не выбран.';
    $('city-clear').hidden = !r;
  }

  $('bg-file').addEventListener('change', () => {
    const file = $('bg-file').files[0];
    $('bg-file').value = '';
    if (!file) return;
    const status = $('bg-status');
    if (file.size > 15 * 1024 * 1024) {
      status.hidden = false;
      status.className = 'status error';
      status.textContent = 'Картинка больше 15 МБ.';
      return;
    }
    status.hidden = false;
    status.className = 'status';
    status.textContent = 'Загружаю…';
    const reader = new FileReader();
    reader.onload = () => send({ type: 'set_background_image', data_url: reader.result });
    reader.readAsDataURL(file);
  });

  $('city-form').addEventListener('submit', (e) => {
    e.preventDefault();
    const q = $('city-q').value.trim();
    if (q.length < 2) return;
    $('cities').textContent = '';
    $('cities').append(el('span', 'muted', 'Ищу…'));
    send({ type: 'region_search', query: q });
  });
  $('city-clear').onclick = () => save({ region: null });

  // ---------- вкладки ----------

  function renderTabs() {
    const sel = $('sleep');
    if (!sel.options.length) {
      for (const m of state.sleep_choices) {
        const label = m === 0 ? 'Никогда' : m === 60 ? '1 час' : plural(m, 'минуту', 'минуты', 'минут');
        sel.append(new Option(label, String(m)));
      }
      sel.onchange = () => save({ sleep_minutes: Number(sel.value) });
    }
    sel.value = String(state.settings.sleep_minutes);
  }
  $('sleep-now').onclick = () => {
    send({ type: 'sleep_inactive' });
    $('sleep-now').textContent = 'Готово';
    setTimeout(() => { $('sleep-now').textContent = 'Усыпить фоновые'; }, 1500);
  };

  // ---------- конфиденциальность ----------

  let armTimer = null;
  function disarm() {
    $('clear-history').classList.remove('armed');
    $('clear-history').textContent = 'Очистить';
  }
  $('clear-history').onclick = () => {
    const b = $('clear-history');
    if (b.classList.contains('armed')) {
      clearTimeout(armTimer);
      disarm();
      send({ type: 'clear_history' });
      state.history_count = 0;
      render();
      return;
    }
    b.classList.add('armed');
    b.textContent = 'Точно очистить?';
    armTimer = setTimeout(disarm, 3000);
  };

  function renderPrivacy() {
    const n = state.history_count || 0;
    $('history-count').textContent = n ? `Сейчас в истории ${plural(n, 'страница', 'страницы', 'страниц')}. Закладки не удаляются.` : 'История пуста.';
  }

  // ---------- закладки и импорт ----------

  $('open-library').onclick = () => send({ type: 'open_library' });
  let importScanned = false;
  let sources = [];
  let chosen = null;

  function renderSources() {
    const box = $('import-sources');
    box.textContent = '';
    if (!sources.length) {
      box.append(el('span', 'muted', 'Chrome и похожие браузеры на этом компьютере не найдены.'));
      $('import-actions').hidden = true;
      return;
    }
    if (!sources.some((s) => s.path === chosen)) chosen = sources[0].path;
    for (const s of sources) {
      const row = el('label', 'opt' + (s.path === chosen ? ' on' : ''));
      const radio = el('input');
      radio.type = 'radio';
      radio.name = 'source';
      radio.checked = s.path === chosen;
      radio.onchange = () => { chosen = s.path; renderSources(); };
      const what = [s.has_bookmarks && 'закладки', s.has_history && 'история'].filter(Boolean).join(' · ');
      row.append(radio, el('span', '', s.name), el('span', 'what', what));
      box.append(row);
    }
    $('import-actions').hidden = false;
  }

  function importStatus(text, error) {
    const s = $('import-status');
    s.hidden = !text;
    s.textContent = text || '';
    s.classList.toggle('error', !!error);
  }

  $('import-run').onclick = () => {
    const bookmarks = $('imp-bookmarks').checked;
    const history = $('imp-history').checked;
    if (!chosen || (!bookmarks && !history)) return;
    $('import-run').disabled = true;
    importStatus('Импортирую… Если браузер открыт, его можно не закрывать.');
    send({ type: 'import_run', path: chosen, bookmarks, history });
  };

  // ---------- ИИ ----------

  $('open-ai').onclick = () => send({ type: 'toggle_ai' });

  // ---------- VPN ----------

  function bytes(n) {
    if (n < 1024) return n + ' Б';
    if (n < 1024 * 1024) return (n / 1024).toFixed(0) + ' КБ';
    if (n < 1024 ** 3) return (n / 1024 / 1024).toFixed(1).replace('.', ',') + ' МБ';
    return (n / 1024 ** 3).toFixed(2).replace('.', ',') + ' ГБ';
  }

  function renderVpn() {
    const v = state.vpn;
    if (!v) return;
    $('vpn-device').textContent = v.device || '—';
    const s = v.status || { state: 'off' };
    const on = s.state !== 'off';
    $('vpn-shield').className = 'vpn-shield ' + s.state;
    $('vpn-on').checked = on;
    $('vpn-on').disabled = !v.servers.length || v.supported === false;
    const sub = $('vpn-sub');
    sub.className = 'sub ' + s.state;
    if (s.state === 'on') {
      $('vpn-title').textContent = `VPN включён · ${v.server}`;
      sub.textContent = s.ip ? `Сайты видят ${s.flag ? s.flag + ' ' : ''}${s.country}, IP ${s.ip}` : 'Подключено';
    } else if (s.state === 'connecting') {
      $('vpn-title').textContent = `Подключаюсь к «${v.server}»…`;
      sub.textContent = 'Проверяю сервер и внешний IP';
    } else if (s.state === 'error') {
      $('vpn-title').textContent = `Нет связи с «${v.server}»`;
      sub.textContent = s.message + '. Пока VPN включён, сайты не откроются в обход.';
    } else if (v.supported === false) {
      $('vpn-title').textContent = 'VPN недоступен';
      sub.textContent = state.platform === 'macos'
        ? 'Встроенному VPN нужна macOS 14 или новее.'
        : 'Не удалось запустить ретранслятор VPN — перезапустите Druid.';
    } else {
      $('vpn-title').textContent = 'VPN выключен';
      sub.textContent = v.servers.length ? 'Сайты видят ваш настоящий IP-адрес.' : 'Сначала добавьте сервер ниже.';
    }
    const [sent, received] = state.vpn_traffic || [0, 0];
    $('vpn-traffic-row').hidden = !on;
    $('vpn-traffic').textContent = `↑ ${bytes(sent)}  ·  ↓ ${bytes(received)}`;

    renderVpnSubs(v);
    const list = $('vpn-servers');
    list.textContent = '';
    if (!v.servers.length) {
      list.append(el('div', 'empty', 'Серверов пока нет. Вставьте ниже ссылку на подписку или сервер своего VPN-провайдера — Druid подключится без отдельных программ.'));
      return;
    }
    const subName = Object.fromEntries((v.subscriptions || []).map((x) => [x.id, x.name]));
    for (const srv of v.servers) {
      const row = el('div', 'vpn-server' + (srv.id === v.active ? ' on' : ''));
      const text = el('div', 'text');
      const meta = el('div', 'meta', `${srv.host}:${srv.port}` + (srv.username ? ` · ${srv.username}` : '') + (srv.source && subName[srv.source] ? ` · ${subName[srv.source]}` : ''));
      if (XRAY_KINDS.has(srv.kind) && !v.xray) meta.append(el('span', 'vpn-warn', ' · нет ядра Xray — переустановите Druid'));
      text.append(el('div', 'title', srv.name), meta);
      const del = el('button', 'btn danger', 'Удалить');
      del.onclick = (e) => {
        e.stopPropagation();
        if (!del.classList.contains('armed')) { del.classList.add('armed'); del.textContent = 'Точно?'; return; }
        send({ type: 'vpn_remove', id: srv.id });
      };
      del.onblur = () => { del.classList.remove('armed'); del.textContent = 'Удалить'; };
      row.append(el('span', 'radio'), text, el('span', 'tag', KIND_LABEL[srv.kind] || srv.kind), del);
      row.onclick = () => { if (srv.id !== v.active) send({ type: 'vpn_select', id: srv.id }); };
      list.append(row);
    }
  }

  const KIND_LABEL = { socks5: 'SOCKS5', http: 'HTTP', vless: 'VLESS', vmess: 'VMess', trojan: 'Trojan', shadowsocks: 'SS' };
  const XRAY_KINDS = new Set(['vless', 'vmess', 'trojan', 'shadowsocks']);

  function renderVpnSubs(v) {
    const subs = v.subscriptions || [];
    $('vpn-subs-block').hidden = !subs.length;
    const list = $('vpn-subs');
    list.textContent = '';
    for (const sub of subs) {
      const row = el('div', 'vpn-sub-row');
      const text = el('div', 'text');
      const when = sub.updated ? new Date(sub.updated * 1000).toLocaleString('ru-RU', { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' }) : '';
      text.append(
        el('div', 'title', sub.name),
        el('div', 'meta', `${sub.host} · ${plural(sub.count, 'сервер', 'сервера', 'серверов')}` + (when ? ` · обновлена ${when}` : '')),
      );
      const refresh = el('button', 'btn', 'Обновить');
      refresh.onclick = () => {
        refresh.disabled = true;
        refresh.textContent = 'Обновляю…';
        send({ type: 'vpn_refresh', id: sub.id });
      };
      const del = el('button', 'btn danger', 'Удалить');
      del.onclick = () => {
        if (!del.classList.contains('armed')) { del.classList.add('armed'); del.textContent = 'Точно?'; return; }
        send({ type: 'vpn_remove_subscription', id: sub.id });
      };
      del.onblur = () => { del.classList.remove('armed'); del.textContent = 'Удалить'; };
      row.append(text, refresh, del);
      list.append(row);
    }
  }

  $('vpn-on').onchange = () => send({ type: 'vpn_toggle', enabled: $('vpn-on').checked });
  $('vpn-check').onclick = () => send({ type: 'vpn_check' });
  const vpnFields = ['vpn-link', 'vpn-host', 'vpn-port', 'vpn-user', 'vpn-pass', 'vpn-name'];
  $('vpn-add').onclick = () => {
    $('vpn-err').hidden = true;
    $('vpn-add').disabled = true;
    if (/^https?:\/\/[^/]+\/./i.test($('vpn-link').value.trim()) || /^https:/i.test($('vpn-link').value.trim())) $('vpn-add').textContent = 'Скачиваю подписку…';
    send({
      type: 'vpn_add',
      server: {
        link: $('vpn-link').value,
        kind: $('vpn-kind').value,
        host: $('vpn-host').value,
        port: $('vpn-port').value,
        username: $('vpn-user').value,
        password: $('vpn-pass').value,
        name: $('vpn-name').value,
      },
    });
  };
  for (const id of vpnFields) $(id).addEventListener('keydown', (e) => { if (e.key === 'Enter') $('vpn-add').click(); });

  // ---------- плагины ----------

  $('plugins-folder').onclick = () => send({ type: 'open_plugins_folder' });
  $('plugins-reload').onclick = () => send({ type: 'plugins_reload' });

  function renderPlugins() {
    const list = $('plugin-list');
    list.textContent = '';
    const plugins = state.plugins || [];
    if (!plugins.length) {
      list.append(el('div', 'empty', 'Плагинов пока нет. Откройте папку плагинов и положите туда свой.'));
      return;
    }
    const disabled = new Set(state.settings.disabled_plugins);
    for (const p of plugins) {
      const row = el('div', 'plugin');
      const text = el('div', 'text');
      text.append(el('div', 'title', p.name + (p.version ? ' ' + p.version : '')));
      if (p.description) text.append(el('div', 'sub', p.description));
      const where = p.matches.includes('<all_urls>') ? 'все сайты' : p.matches.join(', ');
      text.append(el('div', 'meta', `Папка «${p.id}»` + (where ? ` · ${where}` : '')));
      if (p.error) text.append(el('div', 'err', p.error));
      const sw = el('label', 'switch');
      const input = el('input');
      input.type = 'checkbox';
      input.checked = !disabled.has(p.id);
      input.disabled = !!p.error;
      input.onchange = () => {
        const next = new Set(state.settings.disabled_plugins);
        if (input.checked) next.delete(p.id); else next.add(p.id);
        save({ disabled_plugins: [...next] });
      };
      sw.append(input, el('span'));
      row.append(el('div', 'icon', (p.name.trim()[0] || '?').toUpperCase()), text, sw);
      list.append(row);
    }
  }

  // ---------- обновления ----------

  function renderUpdate() {
    const u = state.update || { state: 'idle' };
    const btn = $('upd-btn');
    $('upd-title').textContent = `Druid ${state.version}`;
    btn.hidden = false;
    btn.disabled = false;
    btn.classList.remove('primary');
    $('upd-notes-block').hidden = true;
    $('upd-auto-row').hidden = false;
    let status = '';
    switch (u.state) {
      case 'disabled':
        status = 'Эта сборка собрана без сервера обновлений — новые версии скачиваются со страницы проекта.';
        btn.hidden = true;
        $('upd-auto-row').hidden = true;
        break;
      case 'checking':
        status = 'Проверяю…';
        btn.disabled = true;
        break;
      case 'up_to_date':
        status = 'Установлена последняя версия.';
        btn.textContent = 'Проверить';
        break;
      case 'available':
        status = `Доступна версия ${u.version}. Druid скачает её, проверит подпись и перезапустится с теми же вкладками.`;
        btn.textContent = 'Обновить и перезапустить';
        btn.classList.add('primary');
        if (u.notes) { $('upd-notes-block').hidden = false; $('upd-notes').textContent = u.notes; }
        break;
      case 'downloading':
        status = `Скачиваю версию ${u.version}: ${u.percent}%`;
        btn.textContent = 'Обновляю…';
        btn.disabled = true;
        break;
      case 'restarting':
        status = `Версия ${u.version} установлена, перезапуск…`;
        btn.disabled = true;
        break;
      case 'error':
        status = `Не получилось: ${u.message}.`;
        btn.textContent = u.version ? 'Повторить' : 'Проверить';
        break;
      default:
        status = 'Обновления ещё не проверялись.';
        btn.textContent = 'Проверить';
    }
    $('upd-status').textContent = status;
  }

  $('upd-btn').onclick = () => {
    const u = state.update || {};
    send({ type: u.state === 'available' || (u.state === 'error' && u.version) ? 'install_update' : 'check_update' });
  };

  // ---------- о браузере ----------

  function renderAbout() {
    const os = { macos: 'macOS', windows: 'Windows', linux: 'Linux' }[state.platform] || state.platform;
    $('about-version').textContent = `Версия ${state.version} · ${os}`;
    const m = (mac, pc) => (isMac ? mac : pc);
    const keys = [
      ['Новая вкладка', m('⌘T', 'Ctrl+T')], ['Закрыть вкладку', m('⌘W', 'Ctrl+W')],
      ['Открыть закрытую вкладку', m('⌘⇧T', 'Ctrl+Shift+T')], ['Адресная строка', m('⌘L', 'Ctrl+L')],
      ['Спросить ИИ', m('⌘↵', 'Ctrl+↵')], ['ИИ-панель', m('⌘⇧A', 'Ctrl+Shift+A')],
      ['В закладки', m('⌘D', 'Ctrl+D')], ['Закладки и история', m('⌘Y', 'Ctrl+H')],
      ['Панель закладок', m('⌘⇧B', 'Ctrl+Shift+B')], ['Настройки', m('⌘,', 'Ctrl+,')],
      ['Вкладка 1–8, последняя', m('⌘1…⌘9', 'Ctrl+1…9')],
    ];
    const list = $('keys-list');
    list.textContent = '';
    for (const [what, key] of keys) list.append(el('span', '', what), el('span', '', key));
  }

  // ---------- всё вместе ----------

  function render() {
    // Переключатели с data-setting
    document.querySelectorAll('input[data-setting]').forEach((input) => {
      input.checked = !!state.settings[input.dataset.setting];
    });
    renderGeneral();
    renderAppearance();
    renderNewtab();
    renderTabs();
    renderPrivacy();
    renderPlugins();
    renderVpn();
    renderUpdate();
    renderAbout();
  }

  window.druidSettings = {
    onState(next) {
      const first = !state;
      state = next;
      render();
      if (first) show(location.hash.slice(1) || 'general');
    },
    show,
    onImportSources(list) {
      sources = list;
      renderSources();
    },
    onImportDone(r) {
      $('import-run').disabled = false;
      const parts = [];
      if (r.links) parts.push(plural(r.links, 'закладка', 'закладки', 'закладок') + (r.folders ? ' (' + plural(r.folders, 'папка', 'папки', 'папок') + ')' : ''));
      if (r.history) parts.push(plural(r.history, 'страница', 'страницы', 'страниц') + ' истории');
      let text = parts.length ? `Из «${r.source}» добавлено: ${parts.join(', ')}.` : `Из «${r.source}» ничего нового — всё уже есть.`;
      if (r.errors.length) text += ' ' + r.errors.join('; ') + '.';
      importStatus(text, r.errors.length && !parts.length);
    },
    onCities(result) {
      const box = $('cities');
      box.textContent = '';
      if (result.error) { box.append(el('span', 'muted', 'Не получилось: ' + result.error)); return; }
      if (!result.items.length) { box.append(el('span', 'muted', 'Ничего не нашлось. Попробуйте написать иначе.')); return; }
      for (const c of result.items) {
        const row = el('div', 'city');
        row.append(el('span', '', c.name), el('span', 'where', [c.admin, c.country].filter(Boolean).join(', ')));
        row.onclick = () => {
          box.textContent = '';
          $('city-q').value = '';
          save({ region: c, newtab_weather: true });
        };
        box.append(row);
      }
    },
    onBackgroundSaved(error) {
      const status = $('bg-status');
      status.hidden = false;
      status.className = 'status' + (error ? ' error' : '');
      status.textContent = error ? 'Не получилось: ' + error + '.' : 'Готово — откройте новую вкладку.';
      state.has_custom = !error || state.has_custom;
      state.bg_version = Date.now();
      render();
    },
    onVpnAdded(error) {
      $('vpn-add').disabled = false;
      $('vpn-add').textContent = 'Добавить';
      const err = $('vpn-err');
      err.hidden = !error;
      err.textContent = error ? 'Не получилось: ' + error + '.' : '';
      if (!error) for (const id of vpnFields) $(id).value = '';
    },
    onDefaultError(message) {
      $('def-sub').textContent = 'Не получилось: ' + message + '.';
    },
  };

  addEventListener('hashchange', () => show(location.hash.slice(1)));
  send({ type: 'settings_ready' });
})();
