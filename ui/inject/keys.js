// Горячие клавиши браузера для Windows и Linux. Подключается и в панель, и в страницы.
// На macOS клавиши обрабатывает меню приложения, поэтому там скрипт ничего не делает.
(() => {
  if (window.__druidKeys || /Mac/.test(navigator.platform)) return;
  window.__druidKeys = true;

  const send = (cmd) => {
    try { window.ipc.postMessage(JSON.stringify(cmd)); } catch (_) {}
  };

  function commandFor(e) {
    const ctrl = e.ctrlKey && !e.metaKey;
    const key = e.key.length === 1 ? e.key.toLowerCase() : e.key;
    const code = e.code;

    if (key === 'F5') return { type: 'reload' };
    if (e.altKey && !ctrl && key === 'ArrowLeft') return { type: 'back' };
    if (e.altKey && !ctrl && key === 'ArrowRight') return { type: 'forward' };
    if (ctrl && key === 'Tab') return { type: e.shiftKey ? 'prev_tab' : 'next_tab' };
    if (ctrl && key === 'PageDown') return { type: 'next_tab' };
    if (ctrl && key === 'PageUp') return { type: 'prev_tab' };
    if (!ctrl || e.altKey) return null;

    // Ctrl + буква: сравниваем по физической клавише, чтобы работало и в русской раскладке.
    if (code === 'KeyT') return { type: e.shiftKey ? 'reopen_tab' : 'new_tab' };
    if (code === 'KeyW' || key === 'F4') return { type: 'close_tab', id: null };
    if (code === 'KeyL') return { type: 'focus_address' };
    if (code === 'KeyA' && e.shiftKey) return { type: 'toggle_ai' };
    if (code === 'KeyR') return { type: 'reload' };
    if (code === 'Comma') return { type: 'open_settings' };
    if (code === 'KeyD') return { type: 'toggle_bookmark' };
    if (code === 'KeyB' && e.shiftKey) return { type: 'toggle_bookmarks_bar' };
    if (code === 'KeyH') return { type: 'open_library' };
    if (/^Digit[1-9]$/.test(code)) return { type: 'select_index', index: Number(code.slice(5)) - 1 };
    return null;
  }

  addEventListener('keydown', (e) => {
    const cmd = commandFor(e);
    if (!cmd) return;
    e.preventDefault();
    e.stopImmediatePropagation();
    send(cmd);
  }, true);
})();
