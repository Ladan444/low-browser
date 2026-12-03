# low-browser

**Тихий терминальный браузер на чистом Rust — родной брат [low-cli-agent](https://github.com/Ladan444/low-cli-agent).**

Не «хакерская» сборка, а спокойный монохромный моноширинный терминал: низкая контрастность, `low:~$`, ASCII-котик, русский интерфейс. Никаких аккаунтов, метрик, рекомендаций и лишних панелей.

**Всё живёт в [`low-browser-rs/`](low-browser-rs/)** — нативный браузер, написанный на Rust (снаружи — ничего, кроме статических внутренних страниц):

- системный движок ОС через wry (WebView2 на **Windows** — первая платформа, WKWebView на macOS, WebKitGTK на Linux);
- вкладки-дочерние webview, оболочка вкладок и адресная строка — свой статический HTML поверх `window.ipc`;
- автоматическая блокировка рекламы (навигация + косметический CSS + пользовательский `blocklist.txt`);
- внутренние страницы `low://home`, `low://about`, `low://help`, `low://keys`, `low://settings`, `low://bookmarks`, `low://history`;
- история только в памяти сеанса; закладки и настройки — одним JSON-файлом;
- HTML5-видео/аудио и YouTube из коробки на Windows;
- портативный режим (`--portable` или `portable.txt` рядом с `.exe`);
- CI на каждый пуш: тесты + релизные сборки Windows/macOS/Linux (артефакты).

## Сборка

```bash
cd low-browser-rs
cargo build --release
```

Нужен Rust stable (≥ 1.92); на Linux — `libgtk-3-dev libwebkit2gtk-4.1-dev`. Готовые бинарники — из артефактов GitHub Actions на каждый коммит (см. вкладку Actions), а также инструкция по переносному `.exe` в [low-browser-rs/README.md](low-browser-rs/README.md).

## Честность

Мы не прячем ограничения: WebView2 нужен на Windows, Wayland нестабилен, блокировка подзапросов зависит от платформы, код не подписан. Как у low-cli-agent — меньше слов, больше проверяемого.
