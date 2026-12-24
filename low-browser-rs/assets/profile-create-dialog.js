/* Only the existing local Settings IPC route can request profile creation. */
(() => {
  'use strict';
  const open = document.getElementById('profile-create-open');
  const dialog = document.getElementById('profile-create-dialog');
  const form = document.getElementById('profile-create-form');
  const name = document.getElementById('profile-create-name');
  const submit = document.getElementById('profile-create-submit');
  const status = document.getElementById('profile-create-status');
  const unavailable = document.getElementById('profile-create-unavailable');
  const valid = value => /^[a-z0-9][a-z0-9_-]{0,31}$/.test(value) && value !== 'default';
  let pending = false;

  function reset() {
    pending = false;
    form.reset();
    name.setCustomValidity('');
    name.disabled = false;
    submit.disabled = false;
    status.textContent = '';
  }
  open.addEventListener('click', event => {
    if (!event.isTrusted || dialog.open) return;
    if (typeof dialog.showModal !== 'function') {
      unavailable.textContent = 'Этот движок не поддерживает диалог профиля.';
      unavailable.hidden = false;
      return;
    }
    reset();
    try {
      dialog.showModal();
      name.focus();
    } catch (_) {
      unavailable.textContent = 'Не удалось открыть диалог профиля.';
      unavailable.hidden = false;
    }
  });
  const close = event => {
    if (event.isTrusted && dialog.open) dialog.close();
  };
  document.getElementById('profile-create-close').addEventListener('click', close);
  document.getElementById('profile-create-cancel').addEventListener('click', close);
  // Escape uses the native dialog cancel/close behavior. Restore focus, clear
  // form data and discard any request indicator when the dialog is closed.
  dialog.addEventListener('close', () => {
    reset();
    open.focus({ preventScroll: true });
  });
  name.addEventListener('input', () => {
    name.setCustomValidity(name.value === 'default' ? 'Это имя зарезервировано для основного профиля.' : '');
  });
  form.addEventListener('submit', event => {
    event.preventDefault();
    if (!event.isTrusted || !dialog.open || pending) return;
    if (!valid(name.value)) {
      name.setCustomValidity(name.value === 'default'
        ? 'Это имя зарезервировано для основного профиля.'
        : 'Введите имя из 1–32 допустимых символов.');
    }
    if (!form.reportValidity() || !valid(name.value)) return;
    const value = name.value;
    pending = true;
    name.disabled = true;
    submit.disabled = true;
    status.textContent = 'Запрашиваем создание и открытие отдельного окна…';
    try {
      send({ cmd: 'create-profile', value });
      // Rust reports launch or failure and reloads the Settings page.
      // Do not guess whether the profile was created here.
    } catch (_) {
      pending = false;
      name.disabled = false;
      submit.disabled = false;
      status.textContent = 'Не удалось передать запрос. Повторите попытку.';
      name.focus();
    }
  });
})();
