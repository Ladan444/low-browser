(() => {
  'use strict';
  const buttons = [...document.querySelectorAll('[data-settings-target]')];
  const panels = [...document.querySelectorAll('[data-settings-panel]')];
  const select = document.getElementById('settingsSection');
  const allowed = new Set(panels.map(panel => panel.dataset.settingsPanel));
  const storageKey = 'low-settings-section-v1';
  let current = 'profiles';
  function selectSection(id, persist = true) {
    if (!allowed.has(id)) return false;
    current = id;
    for (const panel of panels) panel.hidden = panel.dataset.settingsPanel !== id;
    for (const button of buttons) {
      const active = button.dataset.settingsTarget === id;
      if (active) button.setAttribute('aria-current', 'page');
      else button.removeAttribute('aria-current');
      button.classList.toggle('is-current', active);
    }
    select.value = id;
    if (persist) {
      // Only a whitelisted, non-secret section name, never form data. The
      // origin and IPC route are unchanged; failure is safe on engines that
      // do not offer session storage for this custom protocol.
      try { sessionStorage.setItem(storageKey, id); } catch (_) {}
    }
    return true;
  }
  for (const button of buttons) button.addEventListener('click', () => selectSection(button.dataset.settingsTarget));
  select.addEventListener('change', () => selectSection(select.value));
  // Provide conventional keyboard movement within the sidebar without stealing
  // keys from input fields or other browser commands. Tab still reaches every
  // button and then the visible section controls.
  document.getElementById('settingsNav').addEventListener('keydown', event => {
    const index = buttons.indexOf(event.target);
    if (index < 0 || !['ArrowUp', 'ArrowDown', 'Home', 'End'].includes(event.key)) return;
    event.preventDefault();
    const next = event.key === 'Home' ? 0 : event.key === 'End' ? buttons.length - 1 : (index + (event.key === 'ArrowDown' ? 1 : -1) + buttons.length) % buttons.length;
    buttons[next].focus();
  });
  let saved;
  try { saved = sessionStorage.getItem(storageKey); } catch (_) {}
  selectSection(allowed.has(saved) ? saved : current, false);
})();
