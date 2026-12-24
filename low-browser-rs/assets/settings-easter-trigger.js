/* Standalone local trigger. Not imported by the production LOW chrome. */
(function () {
  'use strict';
  const REQUIRED = 10, WINDOW_MS = 15000;

  function createCounter() {
    let count = 0, first = null, last = null;
    function reset() { count = 0; first = last = null; }
    function record(trusted, target, now) {
      if (trusted !== true || target !== true || !Number.isFinite(now) || now < 0) {
        reset(); return false;
      }
      if (first === null || now < last || now - first > WINDOW_MS) reset();
      if (first === null) first = now;
      last = now;
      count++;
      if (count !== REQUIRED) return false;
      reset(); // a new attempt must begin from zero, including after dismissal
      return true;
    }
    return { record, reset };
  }

  const bound = new WeakSet();
  // The caller supplies an already-owned, labelled dialog and its close button.
  // This module never loads or creates images, makes requests, or plays audio.
  function attach({document, button, dialog, closeButton, now = () => performance.now()}) {
    if (!document || !button || !dialog || !closeButton || !dialog.contains(closeButton))
      throw new TypeError('Expected settings button and a dismissible dialog');
    if (bound.has(button)) throw new Error('Settings trigger already attached');
    bound.add(button);
    const counter = createCounter();
    function click(event) {
      if (dialog.open) { counter.reset(); return; }
      const target = event.composedPath().includes(button);
      if (!counter.record(event.isTrusted, target, now())) return;
      // Preserve the existing Settings handler for clicks 1–9. On click 10,
      // consume only that activation so navigation cannot steal dialog focus.
      event.preventDefault();
      event.stopImmediatePropagation();
      dialog.showModal();
      closeButton.focus();
    }
    function dismiss() { if (dialog.open) dialog.close(); }
    function cancel(event) { event.preventDefault(); dismiss(); }
    function closed() { counter.reset(); if (button.isConnected) button.focus(); }
    document.addEventListener('click', click, true);
    closeButton.addEventListener('click', dismiss);
    dialog.addEventListener('cancel', cancel);
    dialog.addEventListener('close', closed);
    return {
      reset: counter.reset,
      detach() {
        counter.reset();
        document.removeEventListener('click', click, true);
        closeButton.removeEventListener('click', dismiss);
        dialog.removeEventListener('cancel', cancel);
        dialog.removeEventListener('close', closed);
        bound.delete(button);
        if(dialog.open) { dialog.close(); if(button.isConnected) button.focus(); }
      }
    };
  }
  const api = Object.freeze({createCounter, attach, REQUIRED, WINDOW_MS});
  if (typeof module !== 'undefined' && module.exports) module.exports = api;
  else window.LowSettingsEasterTrigger = api;
})();
