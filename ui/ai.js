// ИИ-панель Druid: чат через API с потоковым ответом, переключение «Ответ / Сайт», настройки.
(() => {
  const $ = (id) => document.getElementById(id);
  const send = (msg) => window.ipc.postMessage(JSON.stringify(msg));
  const isMac = /Mac/.test(navigator.platform);

  const PRESETS = {
    deepseek: { base: 'https://api.deepseek.com/v1', model: 'deepseek-chat',
      hint: 'Ключ: <a href="https://platform.deepseek.com/api_keys">platform.deepseek.com</a> → API keys.' },
    qwen: { base: 'https://dashscope-intl.aliyuncs.com/compatible-mode/v1', model: 'qwen-plus',
      hint: 'Ключ: <a href="https://modelstudio.console.alibabacloud.com/">Alibaba Cloud Model Studio</a> → API Key.' },
    openrouter: { base: 'https://openrouter.ai/api/v1', model: 'deepseek/deepseek-chat',
      hint: 'Ключ: <a href="https://openrouter.ai/keys">openrouter.ai/keys</a>. Через него доступны сотни моделей.' },
    ollama: { base: 'http://localhost:11434/v1', model: 'llama3.2',
      hint: 'Установите <a href="https://ollama.com">Ollama</a> и скачайте модель: <code>ollama pull llama3.2</code>. Ключ не нужен.' },
    custom: { base: '', model: '', hint: 'Любой сервер с OpenAI-совместимым API (/chat/completions).' },
  };

  let settings = null;      // то, что прислало ядро (без самого ключа)
  let history = [];         // [{ role, content }]
  let current = null;       // { id, el, text } — ответ, который сейчас пишется
  let nextId = 1;

  // ---------- Markdown → безопасный HTML ----------

  const escape = (s) => s.replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));

  function inline(text) {
    let s = escape(text);
    const codes = [];
    s = s.replace(/`([^`]+)`/g, (_, c) => { codes.push(c); return `\u0000${codes.length - 1}\u0000`; });
    s = s.replace(/\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)/g, '<a href="$2">$1</a>');
    s = s.replace(/\*\*([^*]+)\*\*/g, '<strong>$1</strong>');
    s = s.replace(/(^|[^*])\*([^*\s][^*]*)\*/g, '$1<em>$2</em>');
    s = s.replace(/\u0000(\d+)\u0000/g, (_, i) => `<code>${codes[i]}</code>`);
    return s;
  }

  function markdown(src) {
    const lines = src.replace(/\r/g, '').split('\n');
    const out = [];
    let i = 0;
    while (i < lines.length) {
      const line = lines[i];
      if (/^```/.test(line)) {
        const code = [];
        i++;
        while (i < lines.length && !/^```/.test(lines[i])) code.push(lines[i++]);
        i++;
        out.push(`<pre><code>${escape(code.join('\n'))}</code></pre>`);
      } else if (/^#{1,6}\s/.test(line)) {
        const level = Math.min(line.match(/^#+/)[0].length, 3);
        out.push(`<h${level}>${inline(line.replace(/^#+\s*/, ''))}</h${level}>`);
        i++;
      } else if (/^\s*(---|\*\*\*)\s*$/.test(line)) {
        out.push('<hr>');
        i++;
      } else if (/^\s*([-*•]|\d+[.)])\s+/.test(line)) {
        const ordered = /^\s*\d/.test(line);
        const items = [];
        while (i < lines.length && /^\s*([-*•]|\d+[.)])\s+/.test(lines[i])) {
          items.push(`<li>${inline(lines[i].replace(/^\s*([-*•]|\d+[.)])\s+/, ''))}</li>`);
          i++;
        }
        out.push(ordered ? `<ol>${items.join('')}</ol>` : `<ul>${items.join('')}</ul>`);
      } else if (/^>\s?/.test(line)) {
        const quote = [];
        while (i < lines.length && /^>\s?/.test(lines[i])) quote.push(lines[i++].replace(/^>\s?/, ''));
        out.push(`<blockquote>${inline(quote.join(' '))}</blockquote>`);
      } else if (!line.trim()) {
        i++;
      } else {
        const para = [];
        while (i < lines.length && lines[i].trim() && !/^(```|#{1,6}\s|>|\s*([-*•]|\d+[.)])\s+)/.test(lines[i])) para.push(lines[i++]);
        out.push(`<p>${inline(para.join('\n')).replace(/\n/g, '<br>')}</p>`);
      }
    }
    return out.join('');
  }

  // Ссылки открываем во вкладке браузера, а не внутри панели.
  document.addEventListener('click', (e) => {
    const a = e.target.closest('a[href]');
    if (!a) return;
    e.preventDefault();
    if (/^https?:/.test(a.href)) send({ type: 'open_url', url: a.href });
  });

  // ---------- чат ----------

  const messagesEl = $('messages');
  const chatEl = $('chat');
  const input = $('input');

  function scrollDown() {
    chatEl.scrollTop = chatEl.scrollHeight;
  }

  function addMessage(role, text) {
    const el = document.createElement('div');
    el.className = 'msg ' + role;
    if (role === 'assistant') el.innerHTML = markdown(text);
    else el.textContent = text;
    messagesEl.append(el);
    updateEmpty();
    scrollDown();
    return el;
  }

  function updateEmpty() {
    const hasMessages = messagesEl.children.length > 0;
    const ready = settings && settings.effective === 'api' && apiReady();
    $('empty').hidden = hasMessages || !ready;
    $('setup').hidden = hasMessages || ready;
  }

  function apiReady() {
    if (!settings) return false;
    const local = /:\/\/(localhost|127\.0\.0\.1)/.test(settings.base_url);
    return !!settings.base_url && !!settings.model && (local || settings.has_key);
  }

  function setBusy(busy) {
    document.body.classList.toggle('busy', busy);
    $('send').title = busy ? 'Остановить' : 'Отправить (Enter)';
  }

  function ask(text) {
    text = text.trim();
    if (!text) return;
    if (current) stop();
    history.push({ role: 'user', content: text });
    addMessage('user', text);
    const id = nextId++;
    const el = addMessage('assistant', '');
    el.classList.add('streaming');
    current = { id, el, text: '' };
    setBusy(true);
    send({ type: 'ai_send', id, messages: history });
  }

  function finish() {
    if (!current) return;
    current.el.classList.remove('streaming');
    if (current.text) history.push({ role: 'assistant', content: current.text });
    else current.el.remove();
    current = null;
    setBusy(false);
    updateEmpty();
  }

  function stop() {
    send({ type: 'ai_stop' });
    finish();
  }

  let frame = 0;
  function renderCurrent() {
    frame = 0;
    if (!current) return;
    const nearBottom = chatEl.scrollHeight - chatEl.scrollTop - chatEl.clientHeight < 80;
    current.el.innerHTML = markdown(current.text);
    if (nearBottom) scrollDown();
  }

  function autosize() {
    input.style.height = 'auto';
    input.style.height = Math.min(input.scrollHeight, 160) + 'px';
  }

  input.addEventListener('input', autosize);
  input.addEventListener('keydown', (e) => {
    if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      if (current) return;
      ask(input.value);
      input.value = '';
      autosize();
    }
  });
  $('send').onclick = () => {
    if (current) { stop(); return; }
    ask(input.value);
    input.value = '';
    autosize();
    input.focus();
  };
  $('new-chat').onclick = () => {
    if (current) stop();
    history = [];
    messagesEl.textContent = '';
    updateEmpty();
    input.focus();
  };
  $('close').onclick = () => send({ type: 'toggle_ai' });

  // ---------- режим и сайт ----------

  function saveSettings(patch, extra = {}) {
    const next = { ...settings, ...patch };
    send({
      type: 'ai_save_settings',
      settings: {
        mode: next.mode, provider: next.provider, base_url: next.base_url,
        model: next.model, site: next.site, api_key: extra.api_key || '', clear_key: !!extra.clear_key,
      },
    });
  }

  for (const b of document.querySelectorAll('#mode-seg button')) {
    b.onclick = () => saveSettings({ mode: b.dataset.mode });
  }
  for (const b of document.querySelectorAll('#site-seg button')) {
    b.onclick = () => saveSettings({ site: b.dataset.site });
  }
  $('setup-open').onclick = () => openSettings(true);
  $('setup-site').onclick = () => saveSettings({ mode: 'site' });

  function applySettings() {
    const mode = settings.effective;
    document.body.classList.toggle('mode-api', mode === 'api');
    document.body.classList.toggle('mode-site', mode === 'site');
    for (const b of document.querySelectorAll('#mode-seg button')) b.classList.toggle('on', b.dataset.mode === mode);
    for (const b of document.querySelectorAll('#site-seg button')) b.classList.toggle('on', b.dataset.site === settings.site);
    updateEmpty();
  }

  // ---------- настройки ----------

  const f = {
    mode: $('s-mode'), provider: $('s-provider'), base: $('s-base'),
    model: $('s-model'), key: $('s-key'), site: $('s-site'),
  };
  let clearKey = false;

  function showHint() {
    $('s-hint').classList.remove('error');
    $('s-hint').innerHTML = (PRESETS[f.provider.value] || PRESETS.custom).hint;
  }

  function openSettings(open) {
    $('settings').hidden = !open;
    document.body.classList.toggle('settings-open', open);
    send({ type: 'ai_settings_open', open });
    if (!open) return;
    clearKey = false;
    f.mode.value = settings.mode;
    f.provider.value = settings.provider;
    f.base.value = settings.base_url;
    f.model.value = settings.model;
    f.key.value = '';
    f.key.placeholder = settings.has_key ? '•••••••• (сохранён)' : (settings.provider === 'ollama' ? 'не нужен' : 'sk-…');
    $('key-row').hidden = !settings.has_key;
    f.site.value = settings.site;
    showHint();
  }

  f.provider.addEventListener('change', () => {
    const p = PRESETS[f.provider.value];
    if (p && f.provider.value !== 'custom') {
      f.base.value = p.base;
      f.model.value = p.model;
    }
    showHint();
  });
  $('s-clear-key').onclick = () => {
    clearKey = true;
    $('key-row').hidden = true;
    f.key.placeholder = 'sk-…';
  };
  $('open-settings').onclick = () => openSettings($('settings').hidden);
  $('s-cancel').onclick = () => openSettings(false);
  $('s-save').onclick = () => {
    saveSettings(
      { mode: f.mode.value, provider: f.provider.value, base_url: f.base.value, model: f.model.value, site: f.site.value },
      { api_key: f.key.value, clear_key: clearKey },
    );
    f.key.value = '';
    openSettings(false);
  };

  // ---------- связь с ядром ----------

  window.druidAi = {
    onSettingsError(message) {
      // Настройки не сохранены: показываем форму снова, с причиной вместо подсказки.
      $('settings').hidden = false;
      document.body.classList.add('settings-open');
      send({ type: 'ai_settings_open', open: true });
      const hint = $('s-hint');
      hint.textContent = message;
      hint.classList.add('error');
    },
    onSettings(next) {
      settings = next;
      document.body.classList.remove('loading');
      applySettings();
    },
    ask(query) {
      openSettings(false);
      ask(query);
    },
    onChunk(id, text) {
      if (!current || current.id !== id) return;
      current.text += text;
      if (!frame) frame = requestAnimationFrame(renderCurrent);
    },
    onDone(id) {
      if (!current || current.id !== id) return;
      renderCurrent();
      finish();
    },
    onError(id, message) {
      if (!current || current.id !== id) return;
      const el = current.el;
      el.className = 'msg error';
      el.textContent = message;
      const fix = document.createElement('button');
      fix.className = 'link';
      fix.textContent = 'Открыть настройки ИИ';
      fix.onclick = () => openSettings(true);
      el.append(document.createElement('br'), fix);
      current.text = '';
      current = null;
      history.pop(); // вопрос без ответа не держим в истории
      setBusy(false);
    },
  };

  $('ai-hint').textContent = isMac ? '⌘↵' : 'Ctrl+↵';
  send({ type: 'ai_ready' });
})();
