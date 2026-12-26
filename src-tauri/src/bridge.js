// Defines what the page knows as `window.egg`.
(() => {
  const { core, event } = window.__TAURI__;
  const call = (name, args) => core.invoke('api', { name, args }).catch((e) => ({ ok: false, error: { code: 'unexpected', params: {}, detail: String(e) } }));
  Object.defineProperty(window, 'egg', { value: Object.freeze({
    call,
    // Listening starts a moment later, but the way to stop is given at once.
    on(name, fn) { let stop = null, off = false; event.listen(`ev:${name}`, (e) => { if (!off) fn(e.payload); }).then((f) => { if (off) f(); else stop = f; }); return () => { off = true; stop?.(); }; },
  }) });
  window.addEventListener('keydown', (e) => { if (e.key === 'F11') { e.preventDefault(); if (!e.repeat) void call('toggleFullscreen', []); } }, true);
  window.addEventListener('contextmenu', (e) => e.preventDefault());
})();
