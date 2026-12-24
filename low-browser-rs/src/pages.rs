//! Внутренние страницы low://… — статический HTML без JS-зависимостей.
//! Отдаются по кастомному протоколу `low`, см. engine::build_protocol_handler.

use crate::assets::{INTERNAL_CSS, THEME_CSS};
use crate::store::{Bookmark, HistoryEntry, Settings, Theme};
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
        "energy" if crate::preview_enabled() => crate::energy::preview_for(
            ctx.settings.effective_theme(),
            ctx.settings.active_palette(),
        ),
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

/// Legacy saved URLs are data, not executable links. An imported or manually
/// modified state file must not create javascript:/data: anchors in a
/// privileged LOW document. Keep the title and removal control for recovery.
fn saved_link(url: &str, title: &str) -> String {
    let title = escape(title);
    if crate::ipc_policy::trusted_link(crate::ipc_policy::Source::Internal, url) {
        format!("<a href=\"{}\">{title}</a>", escape(url))
    } else {
        format!("<span class=\"muted\">{title} [недопустимый адрес]</span>")
    }
}

fn shell(title: &str, crumb: &str, content: String, settings: &Settings) -> String {
    format!(
        "<!doctype html>\n<html lang=\"ru\" data-theme=\"{theme}\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>{title} — LOW-BROWSER</title>\n<style>{palette}\n{custom}\n{css}</style>\n</head>\n<body class=\"page-{crumb}\">\n\
         <nav class=\"crumb\"><span class=\"prompt\">low:~$</span> low://{crumb}</nav>\n\
         <main>{content}</main>\n\
         <footer>LOW-BROWSER · тихо, локально, без метрик · <a href=\"low://help\">/help</a></footer>\n\
         <script>function send(o) {{ if(window.lowInternalSend)window.lowInternalSend(o);else window.ipc.postMessage(JSON.stringify(o)); }}
         document.addEventListener('click', e => {{
           const link=e.target.closest('a[href]');
           if(link && /^(low|https?):/.test(link.protocol)) {{
             e.preventDefault(); send({{cmd:'open',value:link.getAttribute('href')}});
           }}
         }});</script>\n\
         </body>\n</html>\n",
        title = escape(title),
        crumb = escape(crumb),
        content = content,
        theme = settings.effective_theme().as_str(),
        custom = settings.active_palette().map(|palette| palette.css()).unwrap_or_default(),
        palette = THEME_CSS,
        css = INTERNAL_CSS
    )
}

fn page_home(ctx: &PageCtx) -> String {
    let bookmarks = if ctx.bookmarks.is_empty() {
        "<p class=\"muted\">Закладок пока нет. Нажмите ★ на нужной странице.</p>".to_string()
    } else {
        let mut out = String::from("<ul class=\"list\">");
        for b in ctx.bookmarks.iter().take(6) {
            out.push_str(&format!("<li>{}</li>", saved_link(&b.url, &b.title)));
        }
        out.push_str("</ul>");
        out
    };
    let (portal, cols, rows) = ctx
        .settings
        .ascii_art
        .as_ref()
        .and_then(|art| {
            let (cols, rows) = art.size();
            art.html().map(|html| (html, cols, rows))
        })
        .unwrap_or_else(|| {
            (
                include_str!("../assets/ascii-portal.html").to_string(),
                69,
                32,
            )
        });
    let content = format!(
        r#"<div class="home-grid"><div class="home-main"><header class="hero"><h1>{wordmark}</h1>
        <div class="session"><i></i> {session} &nbsp; / &nbsp; {search}</div></header>
        <form class="promptline" onsubmit="event.preventDefault(); const v=this.q.value.trim(); if(v)send({{cmd:'open',value:v}})">
        <label class="prompt" for="q">low:~$</label>
        <input id="q" name="q" type="text" autocomplete="off" spellcheck="false" placeholder="Поиск, адрес или /команда" autofocus>
        <button type="submit" aria-label="Открыть">↵</button></form>
        <nav class="quick"><a href="low://bookmarks">Закладки</a><a href="low://history">История</a><a href="low://keys">Клавиши</a><a href="low://settings">Настройки</a></nav>
        <section><h2>ИЗБРАННОЕ <span> / {n:02}</span></h2>{bookmarks}</section>
        <div class="stats">Вкладки <b>{tabs}</b> · Заблокировано <b>{blocked}</b></div></div>
        <figure class="ascii-field"><pre class="ascii-portal" style="--ascii-font-ratio:{ratio:.3}cqi" aria-hidden="true">{portal}</pre>
        <figcaption><span>LOW / ASCII FIELD</span><span>{cols} × {rows}</span></figcaption></figure></div>"#,
        wordmark = include_str!("../assets/wordmark.svg"),
        portal = portal,
        cols = cols,
        rows = rows,
        ratio = 166.2 / cols as f64,
        session = escape(&format!(
            "{} · {}",
            ctx.session,
            crate::profiles::active_info().label
        )),
        search = escape(&ctx.settings.search),
        n = ctx.bookmarks.len(),
        tabs = ctx.tab_count,
        blocked = ctx.blocked
    );
    shell("Новая вкладка", "home", content, &ctx.settings)
}

fn page_about(ctx: &PageCtx) -> String {
    let content = format!(
        r#"<h1>LOW-BROWSER v{}</h1>
        <p class="lead">Терминальный браузер с командами в адресной строке и настраиваемыми вкладками.</p>
        <h2>ПАНЕЛЬ ВКЛАДОК</h2>
        <p>В <a href="low://settings">настройках</a> выберите верхний, нижний, левый или правый край окна. Компактная боковая панель раскрывается при наведении.</p>
        <h2>⚡ LOW ADAPTIVE ENERGY POWER</h2>
        <p>Откройте ⚡ рядом со звездой. Защитите важные вкладки от выгрузки. В Windows здесь можно выбрать режим и задать мягкие бюджеты CPU и памяти. После полной выгрузки при возврате страница загружается заново.</p>
        <h2>ДАННЫЕ</h2>
        <p>Браузер сохраняет закладки и настройки в state.json. Список посещений хранится до выхода. Движок сайтов отдельно сохраняет данные профиля, включая cookies.</p>
        <p><a href="low://help">Команды</a> · <a href="https://github.com/Ladan444/low-browser">GitHub</a></p>"#,
        env!("CARGO_PKG_VERSION")
    );
    shell("О браузере", "about", content, &ctx.settings)
}

fn page_help(ctx: &PageCtx) -> String {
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
    shell("Команды", "help", content, &ctx.settings)
}

fn page_keys(ctx: &PageCtx) -> String {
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
    shell("Клавиши", "keys", content, &ctx.settings)
}

fn profile_controls() -> String {
    let current = crate::profiles::active_info();
    let mut list = String::new();
    for (id, label) in crate::profiles::available_profiles() {
        let active = id == current.id;
        list.push_str(&format!(
            r#"<button class="choice{class}" {disabled} onclick="send({{cmd:'open-profile',value:'{id}'}})">{label}{suffix}</button>"#,
            class = if active { " active" } else { "" },
            disabled = if active { "disabled aria-current=\"true\"" } else { "" },
            label = escape(&label),
            suffix = if active { " · открыто здесь" } else { "" },
        ));
    }
    format!(
        r#"<h2>ЛОКАЛЬНЫЕ ПРОФИЛИ</h2>
      <p>Текущее окно: <b>{current}</b>. В каждом профиле собственные настройки, закладки и сессии сайтов. Профили открываются одновременно в отдельных окнах.</p>
      <div class="choices" aria-label="Локальные профили">{list}</div>
      <form class="rowline" onsubmit="event.preventDefault();send({{cmd:'create-profile',value:this.profile.value.trim()}})">
        <input name="profile" type="text" required maxlength="32" pattern="[a-z0-9][a-z0-9_\-]{{0,31}}" placeholder="Например, work" aria-label="Имя нового профиля" autocomplete="off" spellcheck="false">
        <button type="submit">[ СОЗДАТЬ ПРОФИЛЬ ]</button>
      </form>
      <p class="muted">1–32 строчных латинских букв, цифр, дефисов или подчёркиваний. Нет удалённой регистрации или синхронизации. Обновлятор Windows доступен в основном профиле; перед обновлением закройте остальные окна.</p>
      <div class="choices"><button onclick="send({{cmd:'open-temporary-profile'}})">[ ВРЕМЕННОЕ ОКНО ]</button></div>
      <p class="muted">Временное окно хранит настройки и закладки только в памяти, а данные сайтов — в отдельной временной папке. LOW попытается удалить её при закрытии и повторит очистку после сбоя. Это не гарантирует удаление всех следов на устройстве.</p>"#,
        current = escape(&current.label)
    )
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
    let layout = serde_json::to_string(&s.layout).expect("serializable tab layout");
    let mut theme_html = String::new();
    for (theme, label) in [
        (Theme::Dark, "Тёмная"),
        (Theme::Light, "Светлая"),
        (Theme::Custom, "Своя тема"),
    ] {
        if theme == Theme::Custom && s.custom_palette.is_none() {
            continue;
        }
        let active = theme == s.effective_theme();
        theme_html.push_str(&format!(
            r#"<button class="choice{class}" aria-pressed="{active}" onclick="send({{cmd:'set-theme',value:'{id}'}})">{label}</button>"#,
            class = if active { " active" } else { "" },
            id = theme.as_str(),
        ));
    }
    // Only validated palette/ASCII fields are embedded, never raw image data or user HTML.
    let appearance = format!(
        r#"{}<script id="appearanceState" type="application/json">{}</script><script>{}</script>"#,
        include_str!("../assets/appearance.html"),
        serde_json::json!({
            "theme": s.effective_theme().as_str(),
            "palette": s.custom_palette.as_ref().filter(|p| p.valid()),
            "ascii": s.ascii_art.as_ref().filter(|a| a.valid()).map(|a| &a.rows),
        }),
        include_str!("../assets/appearance.js"),
    );
    let bookmark_import = format!(
        "{}<script>{}</script>",
        include_str!("../assets/bookmark-import.html"),
        include_str!("../assets/bookmark-import.js")
    );
    let installed_css = s
        .css_extension
        .as_ref()
        .map(|p| {
            format!(
                "<p>Установлен: <b>{}</b> · {} · {}</p>",
                escape(&p.name),
                escape(&p.version),
                escape(&p.origins().join(", "))
            )
        })
        .unwrap_or_else(|| "<p>CSS-пакет не установлен.</p>".into());
    let css_extension = format!(
        "{}{}<script>{}</script>",
        installed_css,
        include_str!("../assets/css-extension.html"),
        include_str!("../assets/css-extension.js")
    );
    let zapret_info = format!(
        "{}<script>{}</script>",
        include_str!("../assets/zapret-info.html"),
        include_str!("../assets/zapret-info.js")
    );
    let block_label = if s.block_ads { "ВКЛ" } else { "ВЫКЛ" };
    let block_cmd = if s.block_ads { "false" } else { "true" };
    let content = format!(
        "<h1>Настройки</h1>\n\
         <p class=\"lead\">Настройки относятся к текущему локальному профилю на этом устройстве.</p>\n\
         {profiles}\n\
         <h2>ОФОРМЛЕНИЕ / DITHER NOIR</h2>\n\
         <div class=\"choices\" aria-label=\"Тема браузера\">{themes}</div>\n\
         <p class=\"muted\">Тема меняет только интерфейс LOW и внутренние страницы, не содержимое сайтов.</p>\n\
         {appearance}\n\
         <h2>ПАНЕЛЬ ВКЛАДОК</h2>
         <div class=\"choices\" id=\"edges\"><button data-edge=\"top\">Сверху</button><button data-edge=\"bottom\">Снизу</button><button data-edge=\"left\">Слева</button><button data-edge=\"right\">Справа</button></div>
         <label class=\"compact-option\"><input type=\"checkbox\" id=\"compact\"> Компактная боковая панель с раскрытием при наведении</label>
         <label class=\"width-field\">Ширина горизонтальных вкладок <output id=\"tab-size\"></output>
            <input id=\"tab-width\" type=\"range\" min=\"112\" max=\"340\" step=\"2\">
         </label>
         <p class=\"muted\">Тяните внутренний край боковой панели, чтобы изменить её ширину. Двойной щелчок вернёт исходный размер.</p>
         <script>
         const layout={layout}, box=document.getElementById('compact');
         const range=document.getElementById('tab-width'), size=document.getElementById('tab-size');
         window.lowLayout=next=>{{ Object.assign(layout,next); renderLayout(); }};
         range.oninput=()=>{{size.textContent=range.value+' px'}};
         range.onchange=()=>{{layout.tab_width=Number(range.value);saveLayout()}};
         function renderLayout() {{
           range.value=layout.tab_width;
           range.oninput();
           document.querySelectorAll('[data-edge]').forEach(el=>{{
             el.classList.toggle('active',el.dataset.edge===layout.edge);
             el.setAttribute('aria-pressed',el.dataset.edge===layout.edge);
             el.onclick=()=>{{layout.edge=el.dataset.edge;saveLayout()}};
           }});
           box.checked=layout.compact;
           box.disabled=['top','bottom'].includes(layout.edge);
         }}
         function saveLayout(){{renderLayout();send({{cmd:'tab-layout',value:layout}})}}
         box.onchange=()=>{{layout.compact=box.checked;saveLayout()}};
         renderLayout();
         </script>
         <h2>[ ПОИСК ПО УМОЛЧАНИЮ ]</h2>\n<div class=\"choices\">{engines}</div>\n\
         <h2>[ ДОМАШНЯЯ СТРАНИЦА ]</h2>\n\
         <form onsubmit=\"event.preventDefault(); send({{cmd:'set-homepage', value:this.home.value}}); return false;\" class=\"rowline\">\n  \
           <input name=\"home\" type=\"text\" value=\"{home}\" spellcheck=\"false\" aria-label=\"Домашняя страница\">\n  \
           <button type=\"submit\">[ СОХРАНИТЬ ]</button>\n</form>\n\
         <p class=\"muted\">Например <b>low://home</b> или <b>https://example.com</b>.</p>\n\
         <h2>[ БЛОКИРОВКА РЕКЛАМЫ ]</h2>\n\
         <p>Диагностика: {list} доменов в активном словаре (встроенный и пользовательский). Пользовательский файл: <code>blocklist.txt</code> в каталоге данных. \
         Рекламные блоки скрываются автоматически и до загрузки страницы (насколько это позволяет системный движок).</p>\n\
         <div class=\"choices\"><button class=\"choice{active}\" onclick=\"send({{cmd:'set-block-ads', value:'{next}'}})\">БЛОКИРОВКА: {state}</button></div>\n\
         {bookmark_import}\n\
         {css_extension}\n\
         {zapret_info}\n\
         <h2>[ ДАННЫЕ ]</h2>\n\
         <div class=\"choices\">\n  \
           <button onclick=\"send({{cmd:'clear-history'}})\">ОЧИСТИТЬ ИСТОРИЮ</button>\n  \
           <button class=\"danger\" onclick=\"send({{cmd:'clear-bookmarks'}})\">УДАЛИТЬ ВСЕ ЗАКЛАДКИ</button>\n  \
           <button class=\"danger\" onclick=\"send({{cmd:'clear-browsing-data'}})\">ОЧИСТИТЬ КУКИ И КЭШ</button>\n\
         </div>\n\
         <p class=\"muted small\">файл состояния: state.json в папке текущего постоянного профиля (см. about)</p>",
        profiles = profile_controls(),
        bookmark_import = bookmark_import,
        css_extension = css_extension,
        zapret_info = zapret_info,
        engines = engine_html,
        themes = theme_html,
        appearance = appearance,
        home = escape(&s.homepage),
        list = ctx.blocklist_size,
        active = if s.block_ads { " active" } else { "" },
        next = block_cmd,
        state = block_label
    );
    shell("Настройки", "settings", content, &ctx.settings)
}

fn page_bookmarks(ctx: &PageCtx) -> String {
    let mut content = format!(
        "<h1>ТОЛЬКО ТО, ЧТО ВЫБРАЛИ ВЫ.</h1>\n<p class=\"lead\">Закладки на этом устройстве. Удаление мгновенное.</p>\n<h2>[ СПИСОК ] <span class=\"muted\">{}</span></h2>",
        ctx.bookmarks.len()
    );
    if ctx.bookmarks.is_empty() {
        content.push_str(
            "<p class=\"muted\">Закладок пока нет. Нажмите ★ на нужной странице или /save.</p>",
        );
    } else {
        content.push_str("<ul class=\"list\">");
        for b in &ctx.bookmarks {
            content.push_str(&format!(
                "<li class=\"row\">{link}<span class=\"muted\">{host}</span>\
                 <button class=\"danger\" data-remove=\"{enc}\">УДАЛИТЬ</button></li>",
                link = saved_link(&b.url, &b.title),
                host = escape(
                    &crate::privacy::Blocklist::host_of(&b.url).unwrap_or_else(|| b.url.clone())
                ),
                enc = escape(&b.url)
            ));
        }
        content.push_str("</ul>\n<script>document.addEventListener('click', function (e) { var t = e.target.closest('[data-remove]'); if (t) { send({ cmd: 'bookmark-remove', value: t.getAttribute('data-remove') }); } });</script>");
    }
    shell("Закладки", "bookmarks", content, &ctx.settings)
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
                "<li class=\"row\">{link}<span class=\"muted\">{time}</span></li>",
                link = saved_link(&h.url, &h.title),
                time = format_time(h.time)
            ));
        }
        content.push_str("</ul>");
        content.push_str(
            "<div class=\"choices\"><button class=\"danger\" onclick=\"send({cmd:'clear-history'})\">ОЧИСТИТЬ ИСТОРИЮ</button></div>",
        );
    }
    shell("История", "history", content, &ctx.settings)
}

fn page_not_found(url: &str, ctx: &PageCtx) -> String {
    let content = format!(
        "<pre class=\"cat\">{CAT}</pre>\n<h1>ЗДЕСЬ ТОЛЬКО ТИШИНА.</h1>\n<p class=\"lead\">{url} не является внутренней страницей LOW-BROWSER.</p>\n<p><a href=\"low://home\">[ ВЕРНУТЬСЯ ДОМОЙ ]</a></p>",
        CAT = CAT,
        url = escape(url)
    );
    shell("404", "404", content, &ctx.settings)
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
        "energy" if crate::preview_enabled() => "⚡ LOW Energy",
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_keeps_search_and_navigation_below_local_wordmark() {
        let home = render(
            "low://home",
            &PageCtx {
                session: "test".into(),
                tab_count: 1,
                blocked: 0,
                blocklist_size: 0,
                settings: Settings::default(),
                bookmarks: vec![],
                history: vec![],
            },
        );
        let (header, below) = home.split_once("</header>").unwrap();
        assert!(header.contains(r#"role="img" aria-label="LOW-BROWSER""#));
        assert!(header.contains(include_str!("../assets/wordmark.svg")));
        assert!(below.contains(r#"id="q" name="q""#));
        assert!(below.contains("cmd:'open',value:v"));
        assert!(below.contains("low://settings"));
        assert!(below.contains(r#"class="ascii-portal""#));
        assert!(!home.contains("Правила <b>"));
        assert!(home.contains(r#"data-theme="dark""#));
        assert!(home.contains(THEME_CSS));
    }
    #[test]
    fn light_theme_is_applied_to_internal_pages_and_settings() {
        let ctx = PageCtx {
            session: "test".into(),
            tab_count: 2,
            blocked: 0,
            blocklist_size: 10,
            settings: Settings {
                theme: Theme::Light,
                ..Settings::default()
            },
            bookmarks: vec![Bookmark {
                title: "Test <unsafe>".into(),
                url: "https://example.org/".into(),
            }],
            history: vec![],
        };
        for url in [
            "low://home",
            "low://settings",
            "low://bookmarks",
            "low://help",
        ] {
            assert!(render(url, &ctx).contains(r#"data-theme="light""#));
        }
        let settings = render("low://settings", &ctx);
        assert!(settings.contains("set-theme"));
        assert!(settings
            .contains(r#"aria-pressed="true" onclick="send({cmd:'set-theme',value:'light'})""#));
        let home = render("low://home", &ctx);
        assert!(home.contains("Test &lt;unsafe&gt;"));
        assert!(home.contains("https://example.org/"));
        assert!(home.contains("69 × 32"));
    }
    #[test]
    fn personal_home_and_settings_use_validated_local_appearance() {
        let ctx = PageCtx {
            session: "test".into(),
            tab_count: 2,
            blocked: 3,
            blocklist_size: 54,
            settings: Settings {
                theme: Theme::Custom,
                custom_palette: Some(crate::appearance::Palette::preset(false)),
                ascii_art: Some(crate::appearance::AsciiArt {
                    rows: vec![" .,:;irsXA25hM#@".into()],
                }),
                ..Settings::default()
            },
            bookmarks: vec![],
            history: vec![],
        };
        let home = render("low://home", &ctx);
        assert!(home.contains(r#"data-theme="custom""#));
        assert!(home.contains("16 × 1"));
        assert!(!home.contains("Правила <b>"));
        assert!(home.contains("Заблокировано <b>3"));
        let settings = render("low://settings", &ctx);
        assert!(settings.contains("54 доменов"));
        assert!(settings.contains("appearanceState"));
        assert!(settings.contains("set-custom-theme"));
        assert!(settings.contains("set-ascii-art"));
    }
    #[test]
    fn legacy_urls_are_not_executable_links() {
        let invalid = [
            "javascript:alert(1)",
            "data:text/html,test",
            "file:///tmp/test",
            "https://user:pass@example.test/",
        ];
        let valid = [
            "http://example.test/",
            "https://example.test/",
            "low://help",
        ];
        let bookmarks = invalid
            .iter()
            .chain(valid.iter())
            .map(|url| Bookmark {
                title: "<legacy>".into(),
                url: (*url).into(),
            })
            .collect::<Vec<_>>();
        let history = bookmarks
            .iter()
            .map(|b| HistoryEntry {
                title: b.title.clone(),
                url: b.url.clone(),
                time: 0,
            })
            .collect();
        let ctx = PageCtx {
            session: "test".into(),
            tab_count: 1,
            blocked: 0,
            blocklist_size: 0,
            settings: Settings::default(),
            bookmarks,
            history,
        };
        for url in ["low://home", "low://bookmarks", "low://history"] {
            let html = render(url, &ctx);
            for bad in invalid {
                assert!(
                    !html.contains(&format!("href=\"{}\"", escape(bad))),
                    "{url}: {bad}"
                );
            }
            assert!(html.contains("недопустимый адрес"));
            // Home only lists the first six items; other pages list all.
            for ok in valid
                .into_iter()
                .take(if url == "low://home" { 2 } else { 3 })
            {
                assert!(
                    html.contains(&format!("href=\"{}\"", escape(ok))),
                    "{url}: {ok}"
                );
            }
            if url == "low://bookmarks" {
                for bad in invalid {
                    assert!(
                        html.contains(&format!("data-remove=\"{}\"", escape(bad))),
                        "legacy entry remains removable"
                    );
                }
            }
        }
        assert!(!saved_link("java\nscript:alert(1)", "<legacy>").contains("href="));
        assert!(saved_link("low://help", "Help").contains("href=\"low://help\""));
    }
}
