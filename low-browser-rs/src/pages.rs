//! Внутренние страницы low://… — статический HTML без JS-зависимостей.
//! Отдаются по кастомному протоколу `low`, см. engine::build_protocol_handler.

use crate::assets::INTERNAL_CSS;
use crate::store::{Bookmark, HistoryEntry, Settings};
use std::time::{SystemTime, UNIX_EPOCH};

const CAT: &str = "      /\\_/\\\n     ( o.o )    ~~~o\n      > ^ <  _/    @@@\n     /     \\       @\n    (_/   \\_)";

pub struct PageCtx {
    pub session: String,
    pub tab_count: usize,
    pub blocked: u64,
    pub blocklist_size: usize,
    pub settings: Settings,
    pub bookmarks: Vec<Bookmark>,
    pub history: Vec<HistoryEntry>,
}

pub fn render(url: &str, ctx: &PageCtx) -> String {
    let path = url
        .trim_start_matches("low://")
        .trim_matches('/')
        .to_ascii_lowercase();
    match path.as_str() {
        "home" => page_home(ctx),
        "about" => page_about(ctx),
        "help" => page_help(ctx),
        "keys" => page_keys(ctx),
        "settings" => page_settings(ctx),
        "bookmarks" => page_bookmarks(ctx),
        "history" => page_history(ctx),
        _ => page_not_found(url, ctx),
    }
}

pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn shell(title: &str, crumb: &str, content: String) -> String {
    format!(
        "<!doctype html>\n<html lang=\"ru\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>{title} — LOW-BROWSER</title>\n<style>{css}</style>\n</head>\n<body>\n\
         <nav class=\"crumb\"><span class=\"prompt\">low:~$</span> cat low://{crumb}</nav>\n\
         <main>{content}</main>\n\
         <footer>LOW-BROWSER · тихо, локально, без метрик · <a href=\"low://help\">/help</a></footer>\n\
         <script>function send(o) {{ window.ipc.postMessage(JSON.stringify(o)); }}</script>\n\
         </body>\n</html>\n",
        title = escape(title),
        crumb = escape(crumb),
        content = content,
        css = INTERNAL_CSS
    )
}

fn page_home(ctx: &PageCtx) -> String {
    let bookmarks = if ctx.bookmarks.is_empty() {
        "<p class=\"muted\">Закладок пока нет. Нажмите ★ на нужной странице.</p>".to_string()
    } else {
        let mut out = String::from("<ul class=\"list\">");
        for b in ctx.bookmarks.iter().take(6) {
            out.push_str(&format!(
                "<li><a href=\"{url}\">{title}</a></li>",
                url = escape(&b.url),
                title = escape(&b.title)
            ));
        }
        out.push_str("</ul>");
        out
    };
    let content = format!(
        "<pre class=\"cat\">{cat}</pre>\n\
         <div class=\"banner\">LOW-BROWSER / TERMINAL · v0.3.0</div>\n\
         <form class=\"promptline\" onsubmit=\"event.preventDefault(); const v = this.q.value.trim(); if (v) send({{cmd:'open', value:v}});\">\n  \
           <label class=\"prompt\" for=\"q\">low:~$</label>\n  \
           <input id=\"q\" name=\"q\" type=\"text\" autocomplete=\"off\" autocapitalize=\"off\" spellcheck=\"false\" placeholder=\"адрес, запрос или /команда…\" autofocus>\n\
         </form>\n\
         <p class=\"muted\">Обычный текст уходит в выбранный поиск. Команды начинаются с <b>/</b> — см. <a href=\"low://help\">/help</a>.</p>\n\
         <h2>[ ЗАКЛАДКИ ] <span class=\"muted\">{n}</span></h2>\n{bookmarks}\n\
         <p class=\"muted small\">сеанс {session} · вкладок {tabs} · заблокировано навигаций: {blocked} · в списке блокировки {list} доменов</p>",
        cat = CAT,
        bookmarks = bookmarks,
        n = ctx.bookmarks.len(),
        session = escape(&ctx.session),
        tabs = ctx.tab_count,
        blocked = ctx.blocked,
        list = ctx.blocklist_size
    );
    shell("Новая вкладка", "home", content)
}

fn page_about(_ctx: &PageCtx) -> String {
    let content = format!(
        "<h1>НЕ ПРОСТО ЗЕЛЁНЫЙ. ТОТ ЖЕ ХАРАКТЕР.</h1>\n\
         <p class=\"lead\">LOW-BROWSER — родной брат low-cli-agent: тот же ASCII-котик, то же приглашение <b>low:~$</b>, тот же русский язык и та же честность про то, что происходит.</p>\n\
         <h2>[ ОБЩЕЕ С CLI-АГЕНТОМ ]</h2>\n\
         <table>\n\
           <tr><th>low-cli-agent</th><th>LOW-BROWSER</th></tr>\n\
           <tr><td>low:~$ и ANSI-зелёный на чёрном</td><td>тот же low:~$, та же сдержанная монохромная палитра</td></tr>\n\
           <tr><td>Приветствие в рамке с котиком</td><td>то же приветствие на стартовой странице</td></tr>\n\
           <tr><td>История только одного запуска</td><td>история только одного сеанса, очищается при выходе</td></tr>\n\
           <tr><td>«Не утверждай, пока инструмент не ответил»</td><td>никогда не показывает «готово», пока страница не загрузилась</td></tr>\n\
           <tr><td>Локально, без телеметрии и аккаунта</td><td>то же: один JSON-файл на диске или портативная папка</td></tr>\n\
           <tr><td>Русский интерфейс</td><td>русский интерфейс</td></tr>\n\
         </table>\n\
         <h2>[ ЧЕСТНО ОБ УСТРОЙСТВЕ ]</h2>\n\
         <p>Это не «ещё один хром в обёртке». Интерфейс, вкладки, история, закладки и блокировка написаны на чистом Rust. Рендеринг страницы делает системный движок операционной системы (WebView2 на Windows — это Chromium с кодеками; WKWebView на macOS; WebKitGTK на Linux). Отдельного браузерного движка мы не тянем и не маскируем.</p>\n\
         <p>Так браузер остаётся лёгким: нет встроенного Chromium на 200+ МБ, нет Node.js, нет фоновых обновлений и учётной записи.</p>\n\
         <p class=\"muted\">Сайт: github.com/Ladan444/low-browser · inspirer: low-cli-agent</p>"
    );
    shell("О браузере", "about", content)
}

fn page_help(_ctx: &PageCtx) -> String {
    let content = "<h1>ГОВОРИТЕ С БРАУЗЕРОМ ТЕКСТОМ.</h1>\n\
         <p class=\"lead\">Команды вводятся в адресной строке или на стартовой странице. Обычный текст — поиск.</p>\n\
         <table>\n\
           <tr><th>Команда</th><th>Действие</th></tr>\n\
           <tr><td>/home</td><td>Стартовая страница</td></tr>\n\
           <tr><td>/about</td><td>Философия и устройство</td></tr>\n\
           <tr><td>/help</td><td>Эта справка</td></tr>\n\
           <tr><td>/keys</td><td>Сочетания клавиш</td></tr>\n\
           <tr><td>/settings</td><td>Настройки</td></tr>\n\
           <tr><td>/bookmarks</td><td>Закладки</td></tr>\n\
           <tr><td>/history</td><td>История текущего сеанса</td></tr>\n\
           <tr><td>/save</td><td>Добавить / убрать текущую страницу из закладок</td></tr>\n\
           <tr><td>/clear</td><td>Очистить историю сеанса</td></tr>\n\
           <tr><td>/open &lt;адрес&gt;</td><td>Открыть адрес или домен</td></tr>\n\
           <tr><td>/search &lt;запрос&gt;</td><td>Поиск выбранным поисковиком</td></tr>\n\
           <tr><td>/close</td><td>Закрыть вкладку</td></tr>\n\
           <tr><td>/exit</td><td>Завершить сеанс (как Ctrl+Q в терминале)</td></tr>\n\
         </table>\n\
         <p class=\"muted\">Заметка: блокировка действует автоматически — см. <a href=\"low://settings\">/settings</a>. Вкладки, закладки и история видны в адресной строке, ничего не прячем.</p>".to_string();
    shell("Команды", "help", content)
}

fn page_keys(_ctx: &PageCtx) -> String {
    let content = "<h1>РУКИ ОСТАЮТСЯ НА КЛАВИАТУРЕ.</h1>\n\
         <p class=\"lead\">Сочетания Alt+… работают в оболочке и на страницах (внедряются автоматически); обычный набор текста в полях не перехватывается.</p>\n\
         <table>\n\
           <tr><th>Клавиши</th><th>Действие</th></tr>\n\
           <tr><td>Alt + T</td><td>Новая вкладка</td></tr>\n\
           <tr><td>Alt + W</td><td>Закрыть вкладку</td></tr>\n\
           <tr><td>Alt + D</td><td>Адресная строка</td></tr>\n\
           <tr><td>Alt + B</td><td>Закладка вкл/выкл</td></tr>\n\
           <tr><td>Alt + ← / Alt + →</td><td>Назад / вперёд</td></tr>\n\
           <tr><td>Alt + Home</td><td>Домой</td></tr>\n\
           <tr><td>/</td><td>Быстрый ввод адреса (вне полей ввода)</td></tr>\n\
           <tr><td>?</td><td>Справка</td></tr>\n\
         </table>\n\
         <p class=\"muted\">Мышью можно всё — клавиатура лишь короче путь.</p>".to_string();
    shell("Клавиши", "keys", content)
}

fn page_settings(ctx: &PageCtx) -> String {
    let s = &ctx.settings;
    let engines = [
        ("duckduckgo", "DuckDuckGo"),
        ("google", "Google"),
        ("brave", "Brave Search"),
    ];
    let mut engine_html = String::new();
    for (id, label) in engines {
        let active = if s.search == id { " active" } else { "" };
        engine_html.push_str(&format!(
            "<button class=\"choice{active}\" onclick=\"send({{cmd:'set-search', value:'{id}'}})\">{label}</button>"
        ));
    }
    let block_label = if s.block_ads { "ВКЛ" } else { "ВЫКЛ" };
    let block_cmd = if s.block_ads { "false" } else { "true" };
    let content = format!(
        "<h1>ТОЛЬКО НУЖНЫЕ ПЕРЕКЛЮЧАТЕЛИ.</h1>\n\
         <p class=\"lead\">Настройки хранятся в одном JSON-файле на этом устройстве. Никаких аккаунтов и синхронизации.</p>\n\
         <h2>[ ПОИСК ПО УМОЛЧАНИЮ ]</h2>\n<div class=\"choices\">{engines}</div>\n\
         <h2>[ ДОМАШНЯЯ СТРАНИЦА ]</h2>\n\
         <form onsubmit=\"event.preventDefault(); send({{cmd:'set-homepage', value:this.home.value}}); return false;\" class=\"rowline\">\n  \
           <input name=\"home\" type=\"text\" value=\"{home}\" spellcheck=\"false\" aria-label=\"Домашняя страница\">\n  \
           <button type=\"submit\">[ СОХРАНИТЬ ]</button>\n</form>\n\
         <p class=\"muted\">Например <b>low://home</b> или <b>https://example.com</b>.</p>\n\
         <h2>[ БЛОКИРОВКА РЕКЛАМЫ ]</h2>\n\
         <p>Словарь: {list} доменов + пользовательский <code>blocklist.txt</code> в каталоге данных. \
         Рекламные блоки скрываются автоматически и до загрузки страницы (насколько это позволяет системный движок).</p>\n\
         <div class=\"choices\"><button class=\"choice{active}\" onclick=\"send({{cmd:'set-block-ads', value:'{next}'}})\">БЛОКИРОВКА: {state}</button></div>\n\
         <h2>[ ДАННЫЕ ]</h2>\n\
         <div class=\"choices\">\n  \
           <button onclick=\"send({{cmd:'clear-history'}})\">ОЧИСТИТЬ ИСТОРИЮ</button>\n  \
           <button class=\"danger\" onclick=\"send({{cmd:'clear-bookmarks'}})\">УДАЛИТЬ ВСЕ ЗАКЛАДКИ</button>\n  \
           <button class=\"danger\" onclick=\"send({{cmd:'clear-browsing-data'}})\">ОЧИСТИТЬ КУКИ И КЭШ</button>\n\
         </div>\n\
         <p class=\"muted small\">файл состояния: каталог данных/low-browser/state.json (см. about)</p>",
        engines = engine_html,
        home = escape(&s.homepage),
        list = ctx.blocklist_size,
        active = if s.block_ads { " active" } else { "" },
        next = block_cmd,
        state = block_label
    );
    shell("Настройки", "settings", content)
}

fn page_bookmarks(ctx: &PageCtx) -> String {
    let mut content = format!(
        "<h1>ТОЛЬКО ТО, ЧТО ВЫБРАЛИ ВЫ.</h1>\n<p class=\"lead\">Закладки на этом устройстве. Удаление мгновенное.</p>\n<h2>[ СПИСОК ] <span class=\"muted\">{}</span></h2>",
        ctx.bookmarks.len()
    );
    if ctx.bookmarks.is_empty() {
        content.push_str("<p class=\"muted\">Закладок пока нет. Нажмите ★ на нужной странице или /save.</p>");
    } else {
        content.push_str("<ul class=\"list\">");
        for b in &ctx.bookmarks {
            content.push_str(&format!(
                "<li class=\"row\"><a href=\"{url}\">{title}</a><span class=\"muted\">{host}</span>\
                 <button class=\"danger\" data-remove=\"{enc}\">УДАЛИТЬ</button></li>",
                url = escape(&b.url),
                title = escape(&b.title),
                host = escape(&crate::privacy::Blocklist::host_of(&b.url).unwrap_or_else(|| b.url.clone())),
                enc = escape(&b.url)
            ));
        }
        content.push_str("</ul>\n<script>document.addEventListener('click', function (e) { var t = e.target.closest('[data-remove]'); if (t) { send({ cmd: 'bookmark-remove', value: t.getAttribute('data-remove') }); } });</script>");
    }
    shell("Закладки", "bookmarks", content)
}

fn page_history(ctx: &PageCtx) -> String {
    let mut content = format!(
        "<h1>ПОМНИМ, ПОКА ОТКРЫТО.</h1>\n<p class=\"lead\">История сеанса. После выхода её не существует — так задумано.</p>\n<h2>[ НЕДАВНЕЕ ] <span class=\"muted\">{}</span></h2>",
        ctx.history.len()
    );
    if ctx.history.is_empty() {
        content.push_str("<p class=\"muted\">История пуста.</p>");
    } else {
        content.push_str("<ul class=\"list\">");
        for h in &ctx.history {
            content.push_str(&format!(
                "<li class=\"row\"><a href=\"{url}\">{title}</a><span class=\"muted\">{time}</span></li>",
                url = escape(&h.url),
                title = escape(&h.title),
                time = format_time(h.time)
            ));
        }
        content.push_str("</ul>");
        content.push_str(
            "<div class=\"choices\"><button class=\"danger\" onclick=\"send({cmd:'clear-history'})\">ОЧИСТИТЬ ИСТОРИЮ</button></div>",
        );
    }
    shell("История", "history", content)
}

fn page_not_found(url: &str, _ctx: &PageCtx) -> String {
    let content = format!(
        "<pre class=\"cat\">{CAT}</pre>\n<h1>ЗДЕСЬ ТОЛЬКО ТИШИНА.</h1>\n<p class=\"lead\">{url} не является внутренней страницей LOW-BROWSER.</p>\n<p><a href=\"low://home\">[ ВЕРНУТЬСЯ ДОМОЙ ]</a></p>",
        CAT = CAT,
        url = escape(url)
    );
    shell("404", "404", content)
}

fn format_time(secs: u64) -> String {
    const DAY: u64 = 86_400;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(secs);
    let diff = now.saturating_sub(secs);
    if diff < 60 {
        "только что".into()
    } else if diff < 3_600 {
        format!("{} мин назад", diff / 60)
    } else if diff < DAY {
        format!("{} ч назад", diff / 3_600)
    } else {
        format!("{} дн назад", diff / DAY)
    }
}

/// Человекочитаемый заголовок для внутренних страниц (для вкладок и истории).
pub fn page_title(url: &str) -> Option<String> {
    let path = url.strip_prefix("low://")?.trim_matches('/');
    let title = match path {
        "home" => "Новая вкладка",
        "about" => "О браузере",
        "help" => "Команды",
        "keys" => "Клавиши",
        "settings" => "Настройки",
        "bookmarks" => "Закладки",
        "history" => "История",
        _ => return None,
    };
    Some(title.to_string())
}
