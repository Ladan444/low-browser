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
        "player" => page_player(ctx),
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
         <title>{title} — LOW-BROWSER</title>\n<style>{palette}\n{custom}\n{css}</style>\n</head>\n<body class=\"page-{crumb}{home_class}\">\n\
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
        home_class = if crumb == "home" && settings.home_backdrop.is_some() { " home-custom-backdrop" } else { "" },
        theme = settings.effective_theme().as_str(),
        custom = settings.active_palette().map(|palette| palette.css()).unwrap_or_default(),
        palette = THEME_CSS,
        css = INTERNAL_CSS
    )
}

/// Exact internal player only; Wry maps low://player on Windows to http://low.player.
pub fn is_player_url(url: &str) -> bool {
    matches!(
        url,
        "low://player" | "low://player/" | "http://low.player" | "http://low.player/"
    )
}

/// The default internal CSP denies all media. Only the exact player may decode
/// a user-selected Blob; network media, data: audio, frames and connections remain denied.
pub fn content_security_policy(url: &str) -> &'static str {
    if is_player_url(url) {
        "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; media-src blob:; connect-src 'none'; frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
    } else {
        "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; connect-src 'none'; frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
    }
}

// The synthetic silent decoder fixture is compiled only into test binaries
// and enabled only for the dedicated ignored native test. Release pages use
// the original script verbatim; they cannot expose the fixture boundary.
#[cfg(test)]
static PLAYER_SILENT_FIXTURE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

#[cfg(test)]
pub(crate) fn enable_player_silent_fixture(enabled: bool) {
    PLAYER_SILENT_FIXTURE.store(enabled, std::sync::atomic::Ordering::SeqCst);
}

fn player_script() -> std::borrow::Cow<'static, str> {
    let source = include_str!("../assets/player.js");
    #[cfg(test)]
    if PLAYER_SILENT_FIXTURE.load(std::sync::atomic::Ordering::SeqCst) {
        return include_str!("../tools/fixtures/player-silent-native-test-only.js")
            .replace("/* EXACT_PRODUCTION_PLAYER_SCRIPT */", source)
            .into();
    }
    source.into()
}

fn page_player(ctx: &PageCtx) -> String {
    let content = format!(
        "<style>{}</style><style id=\"playerDynamicPalette\"></style>{}<script>{}</script>",
        include_str!("../assets/player.css"),
        include_str!("../assets/player.html"),
        player_script()
    );
    shell("Локальный плеер", "player", content, &ctx.settings)
}

fn home_greeting(profile: &crate::profiles::ProfileInfo) -> String {
    // Only the current named local profile contributes a label. Default and
    // temporary windows use the generic greeting and expose no nickname.
    let label = if profile.temporary || profile.id == "default" {
        ""
    } else {
        &profile.label
    };
    format!(
        r#"<div id="home-greeting-row" class="home-greeting-row" data-profile="{}" hidden><p id="home-greeting" class="home-greeting"></p><button id="home-greeting-toggle" type="button" aria-controls="home-greeting" aria-expanded="true">Скрыть</button></div>"#,
        escape(label)
    )
}

fn home_dev_signature(bookmarks: &[Bookmark]) -> &'static str {
    // Match the exact subset rendered below; do not show a signature for an
    // empty list or a list containing only rejected legacy destinations.
    if bookmarks
        .iter()
        .take(6)
        .any(|b| crate::ipc_policy::trusted_link(crate::ipc_policy::Source::Internal, &b.url))
    {
        r#"<p id="home-dev-signature" class="home-dev-signature" hidden></p>"#
    } else {
        ""
    }
}

fn home_clock(settings: &Settings) -> (String, String) {
    if !settings.home_clock {
        return (String::new(), String::new());
    }
    let potato = settings.power.mode == crate::energy::Mode::Potato;
    (
        format!(
            r#"<aside id="home-clock" class="home-clock" aria-label="Локальные часы" data-potato="{potato}" hidden><time id="home-clock-time" class="home-clock-time"></time><div><time id="home-clock-date"></time><small id="home-clock-hint"></small></div></aside>"#
        ),
        format!(
            "<script>{}</script>",
            include_str!("../assets/home-clock.js")
        ),
    )
}

fn page_home(ctx: &PageCtx) -> String {
    let profile = crate::profiles::active_info();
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
    let (clock, clock_script) = home_clock(&ctx.settings);
    // Generic custom-protocol HTML must never include a note, even in a
    // hidden element or script. The exact active Home document explicitly
    // requests its saved text via a separate native-bound IPC.
    let (note, note_script) = if ctx.settings.home_note.enabled() {
        (
            include_str!("../assets/home-note.html"),
            format!(
                "<script>{}</script>",
                include_str!("../assets/home-note.js")
            ),
        )
    } else {
        ("", String::new())
    };
    let backdrop = ctx
        .settings
        .home_backdrop
        .as_ref()
        .map(|background| {
            format!(
                r#"<div class="home-backdrop" style="{}" aria-hidden="true"></div>"#,
                background.css()
            )
        })
        .unwrap_or_default();
    let side_graphic = if let Some(animation) = &ctx.settings.home_animation {
        let (w, h) = animation.size();
        format!(
            r#"<figure class="ascii-field home-animation-field"><img id="home-animated-frame" src="{}" width="{w}" height="{h}" alt="" aria-hidden="true"><figcaption><span>LOW / GIF FIELD</span><span>{w} × {h} · {} кадров</span></figcaption></figure>
        <script id="home-animation-data" type="application/json">{}</script><script>{}</script>"#,
            animation.first_uri(),
            animation.frame_count(),
            animation.frames_json(),
            include_str!("../assets/home-animation.js")
        )
    } else {
        format!(
            r#"<figure class="ascii-field"><pre class="ascii-portal" style="--ascii-font-ratio:{ratio:.3}cqi" aria-hidden="true">{portal}</pre>
        <figcaption><span>LOW / ASCII FIELD</span><span>{cols} × {rows}</span></figcaption></figure>"#,
            ratio = 166.2 / cols as f64
        )
    };
    let content = format!(
        r#"{backdrop}<div class="home-grid"><div class="home-main"><header class="hero"><h1>{wordmark}</h1>
        <div class="session"><i></i> {session} &nbsp; / &nbsp; {search}</div>{greeting}{clock}</header>
        <form class="promptline" onsubmit="event.preventDefault(); const v=this.q.value.trim(); if(v)send({{cmd:'open',value:v}})">
        <label class="prompt" for="q">low:~$</label>
        <input id="q" name="q" type="text" autocomplete="off" spellcheck="false" placeholder="Поиск, адрес или /команда" autofocus>
        <button type="submit" aria-label="Открыть">↵</button></form>
        <nav class="quick"><a href="low://bookmarks">Закладки</a><a href="low://history">История</a><a href="low://keys">Клавиши</a><a href="low://settings">Настройки</a><a href="low://player">Плеер</a></nav>
        <section id="home-bookmarks"><h2>ИЗБРАННОЕ <span> / {n:02}</span></h2>{bookmarks}{signature}</section>
        <div class="stats">Вкладки <b>{tabs}</b> · Заблокировано <b>{blocked}</b></div></div>
        {side_graphic}</div>{note}
        <script>{personalization}</script>{clock_script}{note_script}"#,
        wordmark = include_str!("../assets/wordmark.svg"),
        session = escape(&format!("{} · {}", ctx.session, profile.label)),
        greeting = home_greeting(&profile),
        signature = home_dev_signature(&ctx.bookmarks),
        personalization = include_str!("../assets/home-personalization.js"),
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
           <tr><td>/player</td><td>Локальный аудиоплеер (выберите файл)</td></tr>\n\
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
      <p>Текущий профиль: <b>{current}</b>. Настройки, закладки и сессии изолированы; профили открываются в отдельных окнах.</p>
      <div class="choices" aria-label="Локальные профили">{list}</div>
      {create_dialog}<script>{create_script}</script>
      <div class="choices"><button onclick="send({{cmd:'open-temporary-profile'}})">Открыть временное окно</button></div>
      <p class="muted">Настройки и закладки временного окна остаются в памяти, данные сайтов — в отдельной папке. LOW удаляет её при закрытии или повторяет очистку после сбоя; отсутствие всех следов не гарантируется.</p>"#,
        current = escape(&current.label),
        create_dialog = include_str!("../assets/profile-create-dialog.html"),
        create_script = include_str!("../assets/profile-create-dialog.js")
    )
}

fn home_media_controls(settings: &Settings) -> String {
    let backdrop = match &settings.home_backdrop {
        Some(media) => {
            if let Some(image) = media.image_data() {
                format!(
                    r#"<div class="home-media-preview"><img src="{image}" alt="Текущий локальный фон"><span>Локальный фон</span></div>"#
                )
            } else {
                format!(
                    r#"<div class="home-media-preview"><span class="home-color-sample" style="{}" aria-hidden="true"></span><span>Цвет фона</span></div>"#,
                    media.css()
                )
            }
        }
        None => r#"<p class="muted">Фон темы DITHER NOIR.</p>"#.into(),
    };
    let animation = match &settings.home_animation {
        Some(media) => {
            let (w, h) = media.size();
            format!(
                r#"<div class="home-media-preview"><img src="{}" alt="Первый кадр локального GIF"><span>{w} × {h} · {} кадров (предпросмотр без движения)</span></div>"#,
                media.first_uri(),
                media.frame_count()
            )
        }
        None => r#"<p class="muted">Используется ASCII-портал.</p>"#.into(),
    };
    let html = include_str!("../assets/home-media-settings.html")
        .replace("__LOW_BACKDROP_PREVIEW__", &backdrop)
        .replace(
            "__LOW_CURRENT_COLOR__",
            settings
                .home_backdrop
                .as_ref()
                .and_then(|b| b.color())
                .unwrap_or("#333333"),
        )
        .replace("__LOW_ANIMATION_PREVIEW__", &animation);
    format!(
        "{}<script>{}</script>",
        html,
        include_str!("../assets/home-media-settings.js")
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
    let appearance_state = serde_json::json!({
        "theme": s.effective_theme().as_str(),
        "palette": s.custom_palette.as_ref().filter(|p| p.valid()),
        "ascii": s.ascii_art.as_ref().filter(|a| a.valid()).map(|a| &a.rows),
    });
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
    let tab_layout = format!(
        r#"<h2>ПАНЕЛЬ ВКЛАДОК</h2>
         <div class="choices" id="edges"><button data-edge="top">Сверху</button><button data-edge="bottom">Снизу</button><button data-edge="left">Слева</button><button data-edge="right">Справа</button></div>
         <label class="compact-option"><input type="checkbox" id="compact"> Компактная боковая панель с раскрытием при наведении</label>
         <label class="width-field">Ширина горизонтальных вкладок <output id="tab-size"></output>
            <input id="tab-width" type="range" min="112" max="340" step="2">
         </label>
         <p class="muted">Тяните внутренний край боковой панели, чтобы изменить её ширину. Двойной щелчок вернёт исходный размер.</p>
         <label class="compact-option"><input type="checkbox" id="bookmark-bar-setting" {bookmark_bar}> Показывать панель закладок</label>
         <p class="muted">Первые 24 доступные закладки текущего профиля. Остальные — в разделе «Все закладки».</p>
         <script>
         const bookmarkBarBox=document.getElementById('bookmark-bar-setting');
         window.lowBookmarkBar=value=>{{bookmarkBarBox.checked=value;}};
         bookmarkBarBox.onchange=()=>{{send({{cmd:'set-bookmark-bar',value:bookmarkBarBox.checked}});}};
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
         </script>"#,
        bookmark_bar = if s.bookmark_bar { "checked" } else { "" },
    );
    let profiles = profile_controls();
    let appearance = format!(
        r#"<div class="settings-group"><h2>ТЕМА БРАУЗЕРА</h2>
        <div class="choices" aria-label="Тема браузера">{theme_html}</div>
        <p class="muted">Только интерфейс LOW и внутренние страницы, не сайты.</p></div>
        <div class="settings-group">{tab_layout}</div>
        <div class="settings-group">{}</div>"#,
        include_str!("../assets/appearance.html"),
    );
    let home = format!(
        r#"<div class="settings-group"><h2>АДРЕС НАЧАЛЬНОЙ СТРАНИЦЫ</h2>
        <form onsubmit="event.preventDefault(); send({{cmd:'set-homepage', value:this.home.value}}); return false;" class="rowline">
          <input name="home" type="text" value="{}" spellcheck="false" aria-label="Домашняя страница">
          <button type="submit">Сохранить</button>
        </form><p class="muted">Например <b>low://home</b> или <b>https://example.com</b>.</p></div>
        <div class="settings-group"><h2>ПОИСК ПО УМОЛЧАНИЮ</h2><div class="choices">{engine_html}</div></div>
        <div class="settings-group"><h2>ЛОКАЛЬНЫЕ ВИДЖЕТЫ</h2>
          <label class="compact-option"><input type="checkbox" id="home-clock-setting" {clock_checked}> Часы и дата</label>
          <p class="muted">Часы устройства, без сети и геолокации. Обновляются раз в минуту только на активной странице. Full Potato и уменьшенное движение показывают снимок времени.</p>
          <script>const homeClockBox=document.getElementById('home-clock-setting');window.lowHomeClockSetting=value=>{{homeClockBox.checked=value;}};homeClockBox.onchange=()=>send({{cmd:'set-home-clock',value:homeClockBox.checked}});</script>
          <label class="compact-option"><input type="checkbox" id="home-note-setting" {note_checked}> Локальная заметка</label>
          <p class="muted">До 2048 байт простого текста. Явное открытие, сохранение и очистка на домашней странице. Выключение скрывает заметку, но не удаляет её. Текст хранится в открытом виде, не для паролей; во временном окне только в памяти.</p>
          <script>const homeNoteBox=document.getElementById('home-note-setting');window.lowHomeNoteSetting=value=>{{homeNoteBox.checked=value;}};homeNoteBox.onchange=e=>{{if(e.isTrusted)send({{cmd:'set-home-note-enabled',value:homeNoteBox.checked}});}};</script>
        </div><div class="settings-group">{}</div><div class="settings-group">{}</div>"#,
        escape(&s.homepage),
        include_str!("../assets/ascii-editor.html"),
        home_media_controls(s),
        clock_checked = if s.home_clock { "checked" } else { "" },
        note_checked = if s.home_note.enabled() { "checked" } else { "" },
    );
    let passwords = r#"<div class="settings-group"><h2>ЛОКАЛЬНЫЕ ПАРОЛИ</h2>
      <p class="settings-hint"><strong>Откройте замок в верхней панели браузера.</strong> Там находятся сохранённые пароли текущего профиля, генератор, ручное добавление и CSV-импорт. Пароли хранятся через Windows Credential Manager или Linux Secret Service. Временный профиль или недоступное системное хранилище отключают эту функцию.</p>
      </div><div class="settings-group"><h2>ДАННЫЕ ТЕКУЩЕГО ПРОФИЛЯ</h2>
      <div class="choices"><button onclick="send({cmd:'clear-history'})">Очистить историю</button>
      <button class="danger" onclick="send({cmd:'clear-bookmarks'})">Удалить все закладки</button>
      <button class="danger" onclick="send({cmd:'clear-browsing-data'})">Очистить куки и кэш</button></div>
      <p class="muted">Настройки и закладки постоянного профиля хранятся в state.json; данные сайтов находятся отдельно в системном движке.</p></div>"#;
    let imports = format!(
        r#"{bookmark_import}
      <div class="settings-group"><h2>ИМПОРТ ПАРОЛЕЙ</h2><p class="settings-hint">Откройте замок в верхней панели и выберите CSV из Chrome/Firefox. Предпросмотр показывает только количество записей; сохранение после подтверждения. Исходный CSV содержит открытые пароли: удалите его самостоятельно после успешного импорта.</p>
      <p class="muted">Облачная синхронизация, OAuth, история и cookie не импортируются.</p></div>"#
    );
    let privacy = format!(
        r#"<div class="settings-group"><h2>БЛОКИРОВКА РЕКЛАМЫ</h2>
      <p>Диагностика: {} доменов в активном словаре (встроенный и пользовательский). Пользовательский файл: <code>blocklist.txt</code> в каталоге данных.</p>
      <p class="muted">Рекламные блоки скрываются автоматически в пределах возможностей системного движка.</p>
      <div class="choices"><button class="choice{}" onclick="send({{cmd:'set-block-ads', value:'{block_cmd}'}})">Блокировка: {block_label}</button></div>
      </div>"#,
        ctx.blocklist_size,
        if s.block_ads { " active" } else { "" }
    );
    let energy = r#"<div class="settings-group"><h2>LOW ADAPTIVE ENERGY POWER</h2>
      <p class="settings-hint"><strong>Откройте ⚡ рядом со звездой в верхней панели.</strong> Там доступны режимы, измерения, защита вкладок и мягкие ресурсные цели.</p>
      <p>Windows: Normal, Adaptive и Full Potato, мягкие бюджеты CPU/RAM. Linux: измерение дерева процессов CPU/RSS и выгрузка допустимых фоновых страниц при явном разрешении.</p>
      <p class="muted">Это не жёсткие лимиты ОС. Защищённые, активные и неизвестные страницы не должны выгружаться автоматически.</p></div>"#;
    let about = format!(
        r#"<div class="settings-group"><h2>LOW-BROWSER v{}</h2>
      <p>Windows x64: кнопка обновления в верхней панели основного профиля. Перед обновлением закройте остальные окна и сделайте резервную копию данных.</p>
      <p class="muted">На других поддерживаемых платформах используйте официальный релиз. Архивы не имеют независимой цифровой подписи.</p>
      <p><a href="low://about">О браузере</a> · <a href="low://help">Справка</a> · <a href="https://github.com/Ladan444/low-browser/releases/latest">Официальные релизы</a></p></div>"#,
        env!("CARGO_PKG_VERSION")
    );
    let sections = [
        ("profiles", "Профили", profiles),
        ("appearance", "Оформление", appearance),
        ("home", "Домашняя страница / ASCII", home),
        ("passwords", "Пароли и данные", passwords.into()),
        ("import", "Импорт", imports),
        ("privacy", "Приватность", privacy),
        ("extensions", "Расширения", css_extension),
        ("energy", "Энергия", energy.into()),
        ("flowseal", "Flowseal", zapret_info),
        ("about", "Обновления / О браузере", about),
    ];
    let mut nav = String::new();
    let mut mobile = String::new();
    let mut panels = String::new();
    for (index, (id, label, content)) in sections.into_iter().enumerate() {
        let first = index == 0;
        let n = index + 1;
        nav.push_str(&format!(
            r#"<button type="button" class="{}" data-settings-target="{id}" aria-controls="settings-{id}"{}><span class="nav-number" aria-hidden="true">{n:02}</span><span>{label}</span></button>"#,
            if first { "is-current" } else { "" },
            if first { r#" aria-current="page""# } else { "" },
        ));
        mobile.push_str(&format!(r#"<option value="{id}">{label}</option>"#));
        panels.push_str(&format!(r#"<section class="settings-panel" data-settings-panel="{id}" id="settings-{id}" aria-labelledby="settings-title-{id}"{}><h2 class="settings-title" id="settings-title-{id}">{label}</h2>{content}</section>"#, if first { "" } else { " hidden" }));
    }
    let content = format!(
        r#"<header class="settings-head"><h1>Настройки</h1><p class="lead">Локально · текущий профиль</p></header>
        <div class="settings-layout">
          <nav id="settingsNav" class="settings-nav" aria-label="Разделы настроек"><p class="settings-nav-label">LOW / РАЗДЕЛЫ</p>{nav}</nav>
          <div class="settings-mobile"><label for="settingsSection">Раздел настроек</label><select id="settingsSection">{mobile}</select></div>
          <div class="settings-content">{panels}</div>
        </div>
        <script id="appearanceState" type="application/json">{appearance_state}</script><script>{}</script><script>{}</script>"#,
        include_str!("../assets/appearance.js"),
        include_str!("../assets/settings-nav.js"),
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
        "player" => "Локальный плеер",
        _ => return None,
    };
    Some(title.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_player_only_allows_blob_media_and_exact_internal_open() {
        use crate::ipc_policy::{allow, page_source, Source};
        for (url, windows) in [
            ("low://player", false),
            ("low://player/", false),
            ("http://low.player/", true),
        ] {
            assert!(is_player_url(url));
            assert!(content_security_policy(url).contains("media-src blob:"));
            assert!(content_security_policy(url).contains("connect-src 'none'"));
            assert_eq!(page_source(url, windows), Source::Internal);
            assert!(allow(page_source(url, windows), "open"));
            for cmd in ["vault", "energy", "set-theme", "player-file", "player-play"] {
                assert!(!allow(page_source(url, windows), cmd));
            }
        }
        for bad in [
            "low://settings",
            "low://player/extra",
            "low://player?x",
            "http://low.player.evil/",
            "https://low.player/",
            "http://low.player:80/",
        ] {
            assert!(!is_player_url(bad));
            assert!(!content_security_policy(bad).contains("media-src"));
        }
        assert_eq!(
            crate::resolve::normalize_internal("low://player"),
            "low://player"
        );
        assert_eq!(
            page_title("low://player").as_deref(),
            Some("Локальный плеер")
        );
        assert!(!crate::energy::restorable("low://player"));
        let ctx = PageCtx {
            session: "fixture".into(),
            tab_count: 1,
            blocked: 0,
            blocklist_size: 0,
            settings: Settings::default(),
            bookmarks: vec![],
            history: vec![],
        };
        let html = render("low://player", &ctx);
        assert!(html.contains("id=\"playerFile\""));
        assert!(!html.contains("__lowSilentPlayerFixture"));
        assert!(!html.contains("synthetic-silent-pcm.wav"));
        assert!(html.contains("preload=\"metadata\""));
        assert!(!html.contains("autoplay"));
        assert!(!html.contains("<audio id=\"playerAudio\" src="));
    }

    #[test]
    fn home_media_is_local_and_preserves_ascii_after_reset() {
        let mut ctx = PageCtx {
            session: "test".into(),
            tab_count: 1,
            blocked: 0,
            blocklist_size: 0,
            settings: Settings {
                home_backdrop: Some(
                    crate::home_media::HomeBackdrop::from_color("#446688").unwrap(),
                ),
                home_animation: Some(
                    crate::home_media::HomeAnimation::from_gif(
                        &crate::home_media::synthetic_gif_fixture(),
                    )
                    .unwrap(),
                ),
                ascii_art: Some(crate::appearance::AsciiArt {
                    rows: vec![" .,:;irsXA25hM#@".into()],
                }),
                ..Settings::default()
            },
            bookmarks: vec![],
            history: vec![],
        };
        let home = render("low://home", &ctx);
        assert!(home.contains(r#"class="page-home home-custom-backdrop""#));
        assert!(home.contains("background-color:#446688"));
        assert!(home.contains(r#"id="home-animated-frame" src="data:image/png;base64,"#));
        assert!(!home.contains(r#"<pre class="ascii-portal""#));
        assert!(home.contains("let allowed = false"));
        assert!(home.contains(include_str!("../assets/wordmark.svg")));
        assert!(!render("low://about", &ctx).contains(r#"id="home-animated-frame""#));
        ctx.settings.home_animation = None;
        let home = render("low://home", &ctx);
        assert!(home.contains("16 × 1"));
        assert!(home.contains(r#"<pre class="ascii-portal""#));
    }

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
    fn home_note_markup_never_contains_saved_text_or_revision() {
        let mut store = crate::store::Store::in_memory();
        let mut ctx = PageCtx {
            session: "fixture".into(),
            tab_count: 1,
            blocked: 0,
            blocklist_size: 0,
            settings: Settings::default(),
            bookmarks: vec![],
            history: vec![],
        };
        assert!(!render("low://home", &ctx).contains(r#"id="home-note""#));
        assert!(store.set_home_note_enabled(true));
        let text = r#"SYNTHETIC_NOTE </textarea><script>alert('fixture')</script>"#;
        assert!(store.save_home_note(0, text).is_ok());
        // Even a direct caller giving render the *unsanitized* settings
        // cannot cause the protocol HTML to contain private text or revision.
        ctx.settings = store.settings().clone();
        let home = render("low://home", &ctx);
        assert!(home.contains(r#"id="home-note-text""#));
        assert!(home.contains(r#"id="home-note-open""#));
        assert!(!home.contains("SYNTHETIC_NOTE"));
        assert!(!home.contains("alert('fixture')"));
        assert!(!home.contains(r#"data-revision=""#));
        assert!(!render("low://settings", &ctx).contains("SYNTHETIC_NOTE"));
        assert!(!render("low://about", &ctx).contains(r#"id="home-note-text""#));
    }

    #[test]
    fn home_clock_markup_is_opt_in_and_home_only() {
        let mut ctx = PageCtx {
            session: "fixture".into(),
            tab_count: 1,
            blocked: 0,
            blocklist_size: 0,
            settings: Settings::default(),
            bookmarks: vec![],
            history: vec![],
        };
        let off = render("low://home", &ctx);
        assert!(!off.contains(r#"id="home-clock""#));
        assert!(!off.contains("nextMinuteDelay"));
        assert!(render("low://settings", &ctx).contains(r#"id="home-clock-setting" "#));
        ctx.settings.home_clock = true;
        let on = render("low://home", &ctx);
        assert!(on.contains(r#"id="home-clock""#));
        assert!(
            on.contains("greetingForHour")
                && on.contains("nextMinuteDelay")
                && on.contains("home-bookmarks")
                && on.contains("ascii-portal")
        );
        assert!(!render("low://about", &ctx).contains("nextMinuteDelay"));
        assert!(render("low://settings", &ctx).contains(r#"id="home-clock-setting" checked"#));
        ctx.settings.power.mode = crate::energy::Mode::Potato;
        assert!(render("low://home", &ctx).contains(r#"data-potato="true""#));
    }

    #[test]
    fn home_greeting_escapes_current_named_profile_and_omits_other_labels() {
        let mut profile = crate::profiles::ProfileInfo {
            id: "local".into(),
            label: r#"local"><script>alert(1)</script>"#.into(),
            temporary: false,
        };
        let greeting = home_greeting(&profile);
        assert!(greeting
            .contains(r#"data-profile="local&quot;&gt;&lt;script&gt;alert(1)&lt;/script&gt;""#));
        assert!(!greeting.contains("<script>"));
        profile.temporary = true;
        assert!(home_greeting(&profile).contains(r#"data-profile="""#));
        assert!(!home_greeting(&profile).contains("alert"));
        profile.temporary = false;
        profile.id = "default".into();
        assert!(home_greeting(&profile).contains(r#"data-profile="""#));
    }

    #[test]
    fn home_signature_only_follows_valid_rendered_bookmarks() {
        assert!(home_dev_signature(&[]).is_empty());
        let rejected = Bookmark {
            title: "Not executable".into(),
            url: "javascript:alert(1)".into(),
        };
        let real = Bookmark {
            title: "Real".into(),
            url: "https://example.test/".into(),
        };
        assert!(home_dev_signature(&[rejected.clone()]).is_empty());
        let mut bookmarks = vec![rejected; 6];
        bookmarks.push(real.clone());
        assert!(home_dev_signature(&bookmarks).is_empty());
        bookmarks.insert(0, real);
        assert!(home_dev_signature(&bookmarks).contains("home-dev-signature"));
        let ctx = PageCtx {
            session: "test".into(),
            tab_count: 1,
            blocked: 0,
            blocklist_size: 0,
            settings: Settings::default(),
            bookmarks,
            history: vec![],
        };
        let home = render("low://home", &ctx);
        let list_end = home.find("</ul>").unwrap();
        let signature = home.find(r#"id="home-dev-signature""#).unwrap();
        let section_end = home.find("</section>").unwrap();
        assert!(list_end < signature && signature < section_end);
        assert!(home.contains("greetingForHour"));
        assert!(!render("low://about", &ctx).contains("greetingForHour"));
        assert!(!render("low://about", &ctx).contains(r#"id="home-greeting""#));
    }

    #[test]
    fn profile_controls_use_local_modal_and_existing_actions() {
        let controls = profile_controls();
        assert!(
            controls.contains(r#"aria-haspopup="dialog" aria-controls="profile-create-dialog""#)
        );
        assert!(controls.contains(r#"<dialog id="profile-create-dialog""#));
        assert!(controls.contains(r#"aria-labelledby="profile-create-title""#));
        assert!(controls.contains(r#"for="profile-create-name""#));
        assert!(controls.contains(r#"required maxlength="32""#));
        assert!(controls.contains(r#"method="dialog""#));
        assert!(controls.contains("send({ cmd: 'create-profile', value })"));
        assert!(!controls.contains("value:this.profile.value.trim()"));
        assert!(controls.contains("cmd:'open-profile'"));
        assert!(controls.contains("cmd:'open-temporary-profile'"));
        assert!(!controls.contains(r#"type="password""#));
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
