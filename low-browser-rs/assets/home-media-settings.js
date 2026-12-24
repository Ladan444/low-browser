/* Explicit local file reads; original bytes never decoded in the WebView. */
(() => {
  'use strict';
  const maxBytes = 2 * 1024 * 1024;
  function submit(cmd, value, status) {
    try {
      send({cmd, value, confirmed:true});
      status.textContent = 'Запрос отправлен. Результат проверки и сохранения — в верхней панели LOW.';
    } catch (_) {
      status.textContent = 'Не удалось передать запрос.';
    }
  }
  function fileControl(prefix, cmd) {
    const input = document.getElementById(prefix + '-file');
    const save = document.getElementById(prefix + '-save');
    const status = document.getElementById(prefix + '-status');
    let revision = 0;
    input.addEventListener('change', () => {
      revision++;
      const file = input.files[0];
      save.disabled = !file || file.size === 0 || file.size > maxBytes;
      status.textContent = !file ? '' : save.disabled ? 'Допустим файл до 2 МиБ.' : 'Файл выбран. Нажмите «Сохранить» для проверки.';
    });
    save.addEventListener('click', async event => {
      if (!event.isTrusted || save.disabled) return;
      const file = input.files[0], current = ++revision;
      if (!file || !file.size || file.size > maxBytes) return;
      save.disabled = true;
      status.textContent = 'Локальная проверка…';
      try {
        const bytes = new Uint8Array(await file.arrayBuffer());
        if (current !== revision || bytes.length > maxBytes) return;
        let binary = '';
        for (let offset=0; offset<bytes.length; offset+=16384) {
          binary += String.fromCharCode(...bytes.subarray(offset,offset+16384));
        }
        const value = btoa(binary);
        binary = '';
        bytes.fill(0);
        if (current === revision) submit(cmd, value, status);
      } catch (_) {
        if (current === revision) status.textContent = 'Не удалось прочитать локальный файл.';
      } finally {
        if (current === revision) {
          input.value = '';
          save.disabled = true;
        }
      }
    });
    return () => {revision++;input.value='';save.disabled=true;status.textContent='';};
  }
  const clearBackground = fileControl('home-background', 'set-home-background-image');
  const clearAnimation = fileControl('home-animation', 'set-home-animation');
  const backdropStatus = document.getElementById('home-background-status');
  const animationStatus = document.getElementById('home-animation-status');
  document.getElementById('home-color-save').addEventListener('click', event => {
    if (!event.isTrusted) return;
    clearBackground();
    const color = document.getElementById('home-background-color').value;
    if (/^#[0-9a-f]{6}$/.test(color)) submit('set-home-background-color',color,backdropStatus);
  });
  document.getElementById('home-background-reset').addEventListener('click', event => {
    if (!event.isTrusted) return;
    clearBackground();
    submit('reset-home-background','',backdropStatus);
  });
  document.getElementById('home-animation-reset').addEventListener('click', event => {
    if (!event.isTrusted) return;
    clearAnimation();
    submit('reset-home-animation','',animationStatus);
  });
  window.addEventListener('pagehide', () => {clearBackground();clearAnimation();});
})();
