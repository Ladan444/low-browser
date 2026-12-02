import { CAT, HOME, SEARCH_ENGINES, escapeHTML as e, formatTime, hostName } from "./data.js";

function breadcrumbs(current) {
  return `<nav class="breadcrumbs" aria-label="Путь">
    <button type="button" data-nav="${HOME}">low://home</button>
    <span>/</span><span>${e(current)}</span>
  </nav>`;
}

function pageHeader(kicker, title, lead) {
  return `<header>
    <div class="page-kicker">${e(kicker)}</div>
    <h1 class="page-title">${e(title)}</h1>
    ${lead ? `<p class="page-lead">${e(lead)}</p>` : ""}
  </header>`;
}

const pad = (label, value) => `  [ ${label} ]`.padEnd(19) + value;

export function welcomeBanner({ searchName }) {
  return [
    "+--------------------------------------+",
    "|  LOW-BROWSER / TERMINAL      v0.2.0  |",
    "+--------------------------------------+",
    CAT,
    "",
    pad("поиск", searchName),
    pad("хранилище", "локальное, без аккаунта"),
    pad("история", "только этот сеанс"),
    pad("команды", "/help"),
    pad("выход", "/exit"),
    "----------------------------------------"
  ].join("\n");
}

export function homePage({ bookmarks, settings, tabCount, sessionId, now }) {
  const quick = [
    ["about", "/about", "философия и устройство"],
    ["help", "/help", "команды и адресная строка"],
    ["keys", "/keys", "сочетания клавиш"],
    ["settings", "/settings", "цвет, поиск, сеанс"]
  ];
  const searchName = SEARCH_ENGINES[settings.search].name;

  const bookmarkMarkup = bookmarks.length
    ? bookmarks.slice(0, 5).map(item => `
      <button class="bookmark-link" type="button" data-bookmark-open="${e(item.id)}">
        <span class="bookmark-symbol">&gt;_</span>
        <span class="bookmark-text">${e(item.title)}</span>
        <small>${e(item.url.startsWith("low://") ? "local" : hostName(item.url))}</small>
      </button>`).join("")
    : `<div class="empty-state">Пока пусто.<br>Нажмите ★ на нужной странице.</div>`;

  return `<div class="home-page">
    <section class="terminal-window" aria-label="Стартовая страница">
      <div class="home-content">
        <div class="home-main">
          <pre class="welcome" aria-label="Приветствие LOW-BROWSER">${e(welcomeBanner({ searchName }))}</pre>

          <form class="prompt-line" data-home-command>
            <label class="prompt" for="home-command-input">low:~$</label>
            <input id="home-command-input" name="command" type="text" placeholder="адрес, запрос или /команда…" autocapitalize="off" autocomplete="off" spellcheck="false" aria-label="Адрес или команда" />
            <button class="prompt-go" type="submit">[ GO ]</button>
          </form>
          <p class="home-hint">Обычный текст уходит в ${e(searchName)}. Команды начинаются с <b>/</b>.</p>

          <h2 class="home-section-title">[ БЫСТРЫЕ КОМАНДЫ ]</h2>
          <div class="quick-list">
            ${quick.map(([page, name, description], index) => `
              <button class="quick-row" type="button" data-nav="low://${page}">
                <span class="quick-index">0${index + 1}</span>
                <span class="quick-name">${e(name)}</span>
                <span class="quick-desc">${e(description)}</span>
              </button>`).join("")}
          </div>
        </div>

        <aside class="home-side">
          <h2 class="side-heading"><span>[ СЕАНС ]</span><span>● ACTIVE</span></h2>
          <dl class="session-list">
            <div class="session-row"><dt>id</dt><dd>${e(sessionId)}</dd></div>
            <div class="session-row"><dt>время</dt><dd data-clock>${e(now)}</dd></div>
            <div class="session-row"><dt>вкладок</dt><dd>${tabCount}</dd></div>
            <div class="session-row"><dt>телеметрия</dt><dd class="ok">ОТКЛЮЧЕНА</dd></div>
            <div class="session-row"><dt>история</dt><dd>до выхода</dd></div>
          </dl>

          <h2 class="side-heading" style="margin-top: 26px"><span>[ ЗАКЛАДКИ ]</span><span>${bookmarks.length}</span></h2>
          <div class="bookmark-list">${bookmarkMarkup}</div>

          <p class="side-note"><b>ФИЛОСОФИЯ</b><br>Браузер — инструмент, а не витрина. Сначала страница, потом интерфейс. Никаких подтверждений того, чего не делали.<span class="cursor" aria-hidden="true"></span></p>
        </aside>
      </div>
      <footer class="home-footer">
        <span>[ ПОДСКАЗКА ] нажмите <b>/</b> вне поля ввода, чтобы перейти к адресу</span>
        <span>часть семейства low-* · тот же котик, тот же low:~$</span>
      </footer>
    </section>
  </div>`;
}

export function aboutPage() {
  return `<article class="document-page">
    ${breadcrumbs("about")}
    ${pageHeader("[ LOW://ABOUT · РОДСТВЕННАЯ ДУША ]", "НЕ ПРОСТО ЗЕЛЁНЫЙ. ТОТ ЖЕ ХАРАКТЕР.", "LOW-BROWSER продолжает low-cli-agent: тот же терминальный ритм, ASCII-котик, приглашение low:~$ и уважение к человеку по ту сторону экрана.")}

    <section class="doc-section">
      <h2 class="section-heading"><span>01 /</span> ФИЛОСОФИЯ</h2>
      <div class="principles">
        <div class="principle"><span class="principle-tag">[ LOCAL ]</span><h3>Локально по умолчанию</h3><p>Настройки и закладки остаются на этом устройстве. История живёт только до конца сеанса. Никакой аналитики, аккаунтов и фоновых отчётов.</p></div>
        <div class="principle"><span class="principle-tag">[ HONEST ]</span><h3>Не утверждай без подтверждения</h3><p>В low-cli-agent модель не говорит «сделано», пока инструмент не ответил. В LOW-BROWSER статусная строка правдива так же: «загружаю», «ok» или ошибка — ничего выдуманного.</p></div>
        <div class="principle"><span class="principle-tag">[ CALM ]</span><h3>Тихий интерфейс</h3><p>Нет ленты рекомендаций, всплывающих предложений и бесконечных уведомлений. Только вкладки, адрес и нужная страница. Команды читаются как текст.</p></div>
      </div>
    </section>

    <section class="doc-section">
      <h2 class="section-heading"><span>02 /</span> ОДНА СЕМЬЯ</h2>
      <table class="compare-table">
        <thead><tr><th>ПРИЗНАК</th><th>LOW-CLI-AGENT</th><th>LOW-BROWSER</th></tr></thead>
        <tbody>
          <tr><td>Приглашение</td><td>low:~$</td><td>low:~$</td></tr>
          <tr><td>Язык</td><td>русский</td><td>русский</td></tr>
          <tr><td>Палитра</td><td>зелёный ANSI (32m) на чёрном</td><td>та же, плюс amber/mono по желанию</td></tr>
          <tr><td>Проводник</td><td>статичный ASCII-котик с клубком</td><td>тот же ASCII-арт, байт в байт</td></tr>
          <tr><td>Память</td><td>история одного запуска</td><td>история одного сеанса</td></tr>
          <tr><td>Действия</td><td>/команда текстом, подтверждение опасного</td><td>те же /команды; видимые действия, без скрытых</td></tr>
          <tr><td>Честность</td><td>не утверждай, пока инструмент не ответил</td><td>не показывай «готово», пока страница не загрузилась</td></tr>
          <tr><td>Цель</td><td>лёгкая сборка для слабых ПК, 32-битный Windows</td><td>лёгкая статическая сборка; открывается где угодно</td></tr>
        </tbody>
      </table>
    </section>

    <section class="doc-section">
      <h2 class="section-heading"><span>03 /</span> ЧЕСТНО О СБОРКАХ</h2>
      <div class="text-block">
        <p>Desktop-сборка использует Chromium через Electron: сайты открываются как настоящие страницы, без ограничений iframe. Интерфейс при этом остаётся локальным, а Node.js не передаётся веб-страницам.</p>
        <p>Обычная веб-версия удобна для знакомства и запуска на любом статическом хостинге. Некоторые сайты запрещают показ внутри iframe — для них в верхней панели есть честная кнопка «открыть снаружи».</p>
      </div>
      <div class="doc-note"><strong>БЕЗ ОБЕЩАНИЙ НЕВОЗМОЖНОГО.</strong><br>Интерфейс не видит и не изменяет содержимое чужих сайтов. HTTPS остаётся HTTPS, а запрет встраивания остаётся решением владельца сайта.</div>
    </section>
  </article>`;
}

export function helpPage() {
  const commands = [
    ["/home", "Открыть стартовую страницу"],
    ["/about", "Философия и устройство"],
    ["/bookmarks", "Список закладок"],
    ["/history", "История текущего сеанса"],
    ["/settings", "Настройки браузера"],
    ["/keys", "Сочетания клавиш"],
    ["/theme green|amber|mono", "Сменить палитру"],
    ["/scanlines on|off", "Включить или выключить строки развёртки"],
    ["/open <адрес>", "Открыть адрес или домен"],
    ["/search <запрос>", "Искать через выбранный поисковик"],
    ["/save", "Добавить или убрать текущую страницу"],
    ["/clear", "Очистить историю сеанса"],
    ["/close", "Закрыть текущую вкладку"]
  ];

  return `<article class="document-page">
    ${breadcrumbs("help")}
    ${pageHeader("[ LOW://HELP · СПРАВКА ]", "ГОВОРИТЕ С БРАУЗЕРОМ ТЕКСТОМ.", "Введите команду в адресной строке или на стартовой странице. Для обычного адреса или поиска достаточно ввести текст и нажать Enter.")}
    <section class="doc-section">
      <h2 class="section-heading"><span>01 /</span> КОМАНДЫ</h2>
      <table class="commands-table">
        <thead><tr><th>КОМАНДА</th><th>ДЕЙСТВИЕ</th></tr></thead>
        <tbody>${commands.map(([command, description]) => `<tr><td>${e(command)}</td><td>${e(description)}</td></tr>`).join("")}</tbody>
      </table>
    </section>
    <section class="doc-section">
      <h2 class="section-heading"><span>02 /</span> АДРЕСНАЯ СТРОКА</h2>
      <div class="text-block">
        <p><b>github.com</b> превратится в https://github.com. <b>low://about</b> откроет внутреннюю страницу. Текст без домена станет поисковым запросом.</p>
        <p>Поисковик можно сменить в <button class="text-button" type="button" data-nav="low://settings">настройках</button>. История поиска и посещений никуда не отправляется этим интерфейсом.</p>
      </div>
    </section>
  </article>`;
}

export function keysPage() {
  const keys = [
    ["Alt + T", "Новая вкладка"],
    ["Alt + W", "Закрыть текущую вкладку"],
    ["Alt + D", "Перейти к адресной строке"],
    ["Alt + B", "Добавить или убрать закладку"],
    ["Alt + ← / Alt + →", "Назад / вперёд по истории вкладки"],
    ["Alt + Home", "Домашняя страница"],
    ["/", "Быстрый ввод адреса вне поля"],
    ["?", "Эта справка"],
    ["Esc", "Убрать фокус с поля ввода"]
  ];

  return `<article class="document-page">
    ${breadcrumbs("keys")}
    ${pageHeader("[ LOW://KEYS · БЫСТРЫЙ ДОСТУП ]", "РУКИ ОСТАЮТСЯ НА КЛАВИАТУРЕ.", "Сочетания используют Alt, чтобы не спорить с привычными командами системного браузера.")}
    <section class="doc-section">
      <h2 class="section-heading"><span>01 /</span> СОЧЕТАНИЯ</h2>
      <table class="keys-table">
        <thead><tr><th>КЛАВИШИ</th><th>ДЕЙСТВИЕ</th></tr></thead>
        <tbody>${keys.map(([key, action]) => `<tr><td><span class="key">${e(key)}</span></td><td>${e(action)}</td></tr>`).join("")}</tbody>
      </table>
      <div class="doc-note"><strong>ПОДСКАЗКА.</strong><br>Кнопки навигации, вкладки, закладки и команды полностью доступны мышью. Клавиатура здесь — короткий путь, а не обязанность.</div>
    </section>
  </article>`;
}

export function settingsPage({ settings, bookmarkCount, historyCount }) {
  return `<article class="document-page">
    ${breadcrumbs("settings")}
    ${pageHeader("[ LOW://SETTINGS · КОНФИГУРАЦИЯ ]", "ТОЛЬКО НУЖНЫЕ ПЕРЕКЛЮЧАТЕЛИ.", "Настройки и закладки сохраняются локально. История намеренно не переживает закрытие приложения.")}
    <form data-settings-form>
      <input type="hidden" name="theme" value="${e(settings.theme)}" />
      <section class="doc-section settings-form">
        <div class="setting-row">
          <label class="setting-label">ПАЛИТРА<small>Родной зелёный ANSI, тёплый amber или строгий monochrome.</small></label>
          <div class="setting-control segmented">
            ${[["green", "GREEN"], ["amber", "AMBER"], ["mono", "MONO"]].map(([value, label]) => `<button class="segment ${settings.theme === value ? "active" : ""}" type="button" data-theme-value="${value}">${label}</button>`).join("")}
          </div>
        </div>
        <div class="setting-row">
          <label class="setting-label" for="setting-search">ПОИСК ПО УМОЛЧАНИЮ<small>Используется, когда введённый текст не похож на адрес.</small></label>
          <div class="setting-control">
            <select id="setting-search" name="search">
              ${Object.entries(SEARCH_ENGINES).map(([value, engine]) => `<option value="${value}" ${settings.search === value ? "selected" : ""}>${e(engine.name)}</option>`).join("")}
            </select>
          </div>
        </div>
        <div class="setting-row">
          <span class="setting-label">СТРОКИ РАЗВЁРТКИ<small>Едва заметный CRT-эффект. Можно выключить.</small></span>
          <div class="setting-control">
            <label class="toggle"><input type="checkbox" name="scanlines" ${settings.scanlines ? "checked" : ""} /><span class="toggle-box"></span><span>SCANLINES ${settings.scanlines ? "ON" : "OFF"}</span></label>
          </div>
        </div>
        <div class="setting-row">
          <label class="setting-label" for="setting-homepage">ДОМАШНЯЯ СТРАНИЦА<small>Например low://home или https://example.com.</small></label>
          <div class="setting-control"><input id="setting-homepage" name="homepage" type="text" value="${e(settings.homepage)}" spellcheck="false" /></div>
        </div>
      </section>
      <div class="form-actions">
        <button class="action-button" type="submit">[ СОХРАНИТЬ ]</button>
        <button class="action-button" type="button" data-reset-settings>СБРОСИТЬ</button>
      </div>
    </form>

    <section class="doc-section">
      <h2 class="section-heading"><span>02 /</span> ЛОКАЛЬНЫЕ ДАННЫЕ</h2>
      <div class="session-list">
        <div class="session-row"><dt>закладок</dt><dd>${bookmarkCount}</dd></div>
        <div class="session-row"><dt>записей в истории сеанса</dt><dd>${historyCount}</dd></div>
        <div class="session-row"><dt>телеметрия</dt><dd class="ok">НЕТ</dd></div>
      </div>
      <div class="form-actions">
        <button class="action-button danger" type="button" data-clear-history>ОЧИСТИТЬ ИСТОРИЮ</button>
        <button class="action-button danger" type="button" data-clear-bookmarks>УДАЛИТЬ ВСЕ ЗАКЛАДКИ</button>
      </div>
    </section>
  </article>`;
}

export function bookmarksPage({ bookmarks }) {
  return `<article class="document-page">
    ${breadcrumbs("bookmarks")}
    ${pageHeader("[ LOW://BOOKMARKS · СОХРАНЁННОЕ ]", "ТОЛЬКО ТО, ЧТО ВЫБРАЛИ ВЫ.", "Закладки хранятся локально. Никаких синхронизирующих серверов и рекомендованных страниц.")}
    <section class="doc-section">
      <h2 class="section-heading"><span>01 /</span> СПИСОК <span>${bookmarks.length}</span></h2>
      <div class="item-list">
        ${bookmarks.length ? bookmarks.map(item => `
          <div class="list-item">
            <span class="bookmark-symbol">&gt;_</span>
            <div class="list-item-main">
              <button class="text-button list-item-title" type="button" data-bookmark-open="${e(item.id)}">${e(item.title)}</button>
              <span class="list-item-url">${e(item.url)}</span>
            </div>
            <button class="small-button" type="button" data-bookmark-open="${e(item.id)}">ОТКРЫТЬ</button>
            <button class="small-button danger" type="button" data-bookmark-delete="${e(item.id)}">УДАЛИТЬ</button>
          </div>`).join("") : `<div class="empty-state"><pre>${e(CAT)}</pre>Закладок пока нет. Откройте страницу и нажмите ★ в адресной строке.</div>`}
      </div>
    </section>
  </article>`;
}

export function historyPage({ history }) {
  return `<article class="document-page">
    ${breadcrumbs("history")}
    ${pageHeader("[ LOW://HISTORY · ТОЛЬКО ЭТОТ СЕАНС ]", "ПОМНИМ, ПОКА ОТКРЫТО.", "После закрытия приложения эта история исчезнет. Так задумано: не каждый шаг должен становиться архивом.")}
    <section class="doc-section">
      <h2 class="section-heading"><span>01 /</span> НЕДАВНЕЕ <span>${history.length}</span></h2>
      <div class="item-list">
        ${history.length ? history.map(item => `
          <div class="list-item">
            <span class="bookmark-symbol">&gt;_</span>
            <div class="list-item-main">
              <button class="text-button list-item-title" type="button" data-history-open="${e(item.id)}">${e(item.title)}</button>
              <span class="list-item-url">${e(item.url)}</span>
            </div>
            <span class="list-item-time">${e(formatTime(item.time))}</span>
          </div>`).join("") : `<div class="empty-state"><pre>${e(CAT)}</pre>История пуста. Котик ничего не записывал.</div>`}
      </div>
      ${history.length ? `<div class="list-actions"><button class="action-button danger" type="button" data-clear-history>ОЧИСТИТЬ ИСТОРИЮ</button></div>` : ""}
    </section>
  </article>`;
}

export function notFoundPage(url) {
  return `<article class="document-page">
    ${breadcrumbs("404")}
    <div class="not-found">
      <pre>${e(CAT)}</pre>
      <div class="page-kicker">[ ОШИБКА 404 · ТАКИХ СТРАНИЦ НЕТ ]</div>
      <h1>ЗДЕСЬ ТОЛЬКО ТИШИНА.</h1>
      <p>${e(url)} не является внутренней страницей LOW-BROWSER.</p>
      <button class="action-button" type="button" data-nav="${HOME}">[ ВЕРНУТЬСЯ ДОМОЙ ]</button>
    </div>
  </article>`;
}