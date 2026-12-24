/* Local home page only: no timers, IPC, storage, or network. */
(function () {
  'use strict';
  const lines = [
    'Меньше шума, больше страниц.',
    'Каждой вкладке своё место.',
    'Даже нули и единицы любят порядок.',
    'Ещё одна закладка — ещё одна история.',
    'Пусть код отдыхает, а мысли работают.',
    'Вкладки открыты. Чай по желанию.',
    'Пиксель к пикселю.'
  ];

  function greetingForHour(hour, profile) {
    const greeting = hour >= 5 && hour < 12 ? 'Доброе утро'
      : hour >= 12 && hour < 18 ? 'Добрый день' : 'Добрый вечер';
    return profile ? greeting + ', ' + profile : greeting;
  }

  function developerLine(year, month, day) {
    // Use the device's local calendar date, not the current UTC day.
    // UTC here only maps the supplied calendar fields to a day index.
    const index = Math.floor(Date.UTC(year, month, day) / 86400000);
    return lines[((index % lines.length) + lines.length) % lines.length];
  }

  function render(doc, now) {
    const row = doc.getElementById('home-greeting-row');
    const greeting = doc.getElementById('home-greeting');
    const toggle = doc.getElementById('home-greeting-toggle');
    if (row && greeting && toggle) {
      greeting.textContent = greetingForHour(now.getHours(), row.dataset.profile || '');
      row.hidden = false;
      toggle.addEventListener('click', () => {
        greeting.hidden = !greeting.hidden;
        toggle.setAttribute('aria-expanded', String(!greeting.hidden));
        toggle.textContent = greeting.hidden ? 'Показать приветствие' : 'Скрыть';
      });
    }
    const signature = doc.getElementById('home-dev-signature');
    if (signature && doc.querySelector('#home-bookmarks .list a[href]')) {
      signature.textContent = 'LOW / DEV · ' + developerLine(
        now.getFullYear(), now.getMonth(), now.getDate()
      );
      signature.hidden = false;
    }
  }

  if (typeof module !== 'undefined' && module.exports) {
    module.exports = { greetingForHour, developerLine, render };
  } else {
    render(document, new Date());
  }
})();
