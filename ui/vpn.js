// Кнопка VPN на панели и её окно: переключатель, состояние, выбор сервера.
// Данные приходят в state.vpn от ядра (src/vpn.rs); паролей здесь нет.
window.DruidVpn = function ({ button, menu, scrim, send, requestHeight }) {
  let vpn = { status: { state: 'off' }, servers: [], active: null, supported: true };
  let open = false;

  const SHIELD = 'M8 2 13 3.9v3.6c0 3-2.1 5.4-5 6.5-2.9-1.1-5-3.5-5-6.5V3.9z';
  const CHECK = 'm5.6 8 1.7 1.7 3.1-3.4';
  const GEAR = 'M12.57 6.88 L14.03 7.09 L14.03 8.91 L12.57 9.12 L12.02 10.44 L12.91 11.62 L11.62 12.91 L10.44 12.02 L9.12 12.57 L8.91 14.03 L7.09 14.03 L6.88 12.57 L5.56 12.02 L4.38 12.91 L3.09 11.62 L3.98 10.44 L3.43 9.12 L1.97 8.91 L1.97 7.09 L3.43 6.88 L3.98 5.56 L3.09 4.38 L4.38 3.09 L5.56 3.98 L6.88 3.43 L7.09 1.97 L8.91 1.97 L9.12 3.43 L10.44 3.98 L11.62 3.09 L12.91 4.38 L12.02 5.56z';
  const PLUS = 'M8 3.5v9M3.5 8h9';
  const KIND_LABEL = { socks5: 'SOCKS5', http: 'HTTP', vless: 'VLESS', vmess: 'VMess', trojan: 'Trojan', shadowsocks: 'SS' };

  const el = (tag, cls, text) => {
    const e = document.createElement(tag);
    if (cls) e.className = cls;
    if (text != null) e.textContent = text;
    return e;
  };
  const icon = (...paths) => {
    const s = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    s.setAttribute('viewBox', '0 0 16 16');
    for (const d of paths) {
      const p = document.createElementNS('http://www.w3.org/2000/svg', 'path');
      p.setAttribute('d', d);
      s.append(p);
    }
    return s;
  };

  function stateName() {
    return vpn.status && vpn.status.state || 'off';
  }

  function statusText() {
    const s = vpn.status || {};
    switch (s.state) {
      case 'connecting': return 'Подключаюсь…';
      case 'on': return s.country ? `${s.flag ? s.flag + ' ' : ''}${s.country}` : 'Подключено';
      case 'error': return s.message || 'Нет связи с сервером';
      default: return vpn.servers.length ? 'Выключен — сайты видят ваш настоящий IP' : 'Добавьте сервер, чтобы включить';
    }
  }

  function renderButton() {
    const st = stateName();
    button.className = 'icon-btn vpn-btn ' + st;
    button.hidden = !vpn.supported;
    button.title = st === 'off' ? 'VPN выключен' : `VPN: ${vpn.server}\n${statusText()}` + (vpn.status.ip ? ` · ${vpn.status.ip}` : '');
    button.setAttribute('aria-pressed', st === 'off' ? 'false' : 'true');
  }

  function render() {
    menu.textContent = '';
    const st = stateName();
    const on = st !== 'off';

    const head = el('div', 'vpn-head');
    const badge = el('div', 'vpn-badge ' + st);
    badge.append(icon(SHIELD, CHECK));
    const titles = el('div', 'vpn-titles');
    titles.append(el('div', 'vpn-title', st === 'on' ? `VPN · ${vpn.server}` : 'VPN'), el('div', 'vpn-status ' + st, statusText()));
    if (st === 'on' && vpn.status.ip) titles.append(el('div', 'vpn-ip', 'IP ' + vpn.status.ip));
    const sw = el('button', 'vpn-switch' + (on ? ' on' : ''));
    sw.type = 'button';
    sw.setAttribute('role', 'switch');
    sw.setAttribute('aria-checked', String(on));
    sw.setAttribute('aria-label', on ? 'Выключить VPN' : 'Включить VPN');
    sw.addEventListener('mousedown', (e) => {
      e.preventDefault();
      if (!vpn.servers.length) { close(); send({ type: 'open_settings', section: 'vpn' }); return; }
      send({ type: 'vpn_toggle', enabled: !on });
    });
    head.append(badge, titles, sw);
    menu.append(head);

    if (vpn.servers.length) {
      menu.append(el('div', 'vpn-label', 'Сервер'));
      // Из подписки бывает и полсотни серверов — список прокручивается, а не растягивает окно.
      const list = el('div', 'vpn-list');
      menu.append(list);
      for (const s of vpn.servers) {
        const row = el('div', 'bm-row vpn-server' + (s.id === vpn.active ? ' active' : ''));
        const radio = el('span', 'vpn-radio');
        const name = el('span', 'vpn-name', s.name);
        const kind = el('span', 'vpn-kind', KIND_LABEL[s.kind] || s.kind);
        row.append(radio, name, kind);
        row.title = `${s.host}:${s.port}`;
        row.addEventListener('mousedown', (e) => { e.preventDefault(); if (s.id !== vpn.active) send({ type: 'vpn_select', id: s.id }); });
        list.append(row);
      }
      const current = list.querySelector('.active');
      if (current) current.scrollIntoView({ block: 'nearest' });
    }

    menu.append(el('div', 'bm-sep'));
    const add = el('div', 'bm-row');
    add.append(icon(PLUS), el('span', null, 'Добавить сервер или подписку'));
    const settings = el('div', 'bm-row');
    settings.append(icon(GEAR), el('span', null, 'Настройки VPN'));
    for (const row of [add, settings]) {
      row.addEventListener('mousedown', (e) => { e.preventDefault(); close(); send({ type: 'open_settings', section: 'vpn' }); });
    }
    menu.append(add, settings);
    place();
  }

  function place() {
    const box = button.getBoundingClientRect();
    const width = menu.offsetWidth;
    menu.style.left = Math.max(8, Math.min(box.right - width, innerWidth - width - 8)) + 'px';
    menu.style.top = box.bottom + 6 + 'px';
    requestHeight('vpn', Math.ceil(box.bottom + 6 + menu.offsetHeight + 16));
  }

  function show() {
    open = true;
    button.classList.add('open');
    document.body.classList.add('vpn-open');
    render();
  }

  function close() {
    if (!open) return;
    open = false;
    button.classList.remove('open');
    document.body.classList.remove('vpn-open');
    menu.textContent = '';
    requestHeight('vpn', 0);
  }

  button.addEventListener('mousedown', (e) => e.preventDefault());
  button.addEventListener('click', () => (open ? close() : show()));
  scrim.addEventListener('mousedown', close);
  addEventListener('keydown', (e) => { if (e.key === 'Escape') close(); });
  addEventListener('blur', close);
  // Окно стало другой ширины — закрываем. Высота меняется, когда панель сама
  // вытягивается под это окно, и закрывать его тогда нельзя: оно бы сразу исчезло.
  let width = innerWidth;
  addEventListener('resize', () => {
    if (innerWidth !== width) { width = innerWidth; close(); }
  });

  return {
    update(next) {
      if (!next) return;
      vpn = next;
      renderButton();
      if (open) render();
    },
    close,
  };
};
