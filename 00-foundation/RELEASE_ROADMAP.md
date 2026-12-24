# LOW Browser — Release Roadmap

**Русский** · [English](#english)

План тематических обновлений LOW Browser. Версии ниже задают направление и критерии приёмки, а не даты выхода. В релиз включаются только реализованные и проверенные возможности. Технические зависимости и ограничения: [ROADMAP.md](ROADMAP.md).

## Русский

### История и ближайший релиз

| Версия | Название | Главная тема |
|---|---|---|
| 0.0.1 | Foundation Update | Базовая версия браузера, настраиваемые вкладки и стартовый экран. |
| 0.0.2 | Workspace Update | Изменение размера панели, оконная рамка, обновление. |
| 0.0.3 | Adaptive Energy Update | Управление нагрузкой, Adaptive и Full Potato. |
| 0.0.4 | Performance Update | Оптимизация переключения вкладок и энергорежимов. |
| 0.0.5 | DITHER NOIR Update | Монохромный визуальный язык LOW. |
| 0.0.6 | Identity & Privacy Update | Локальные профили, хранилище паролей, HTML/CSV-импорт, персонализация, ограниченная CSS-совместимость, проверка метаданных Flowseal и мягкая экономия RAM на Linux. |

Актуальный статус опубликованных версий: [GitHub Releases](https://github.com/Ladan444/low-browser/releases).

### 0.0.7 — Personalization Update

- Домашняя страница: опциональная панель закладок, фоны, изображения и GIF, виджеты, приветствие с ником и подписи разработчиков. Ограниченный локальный цвет/PNG/JPEG и GIF-портал прошли чистые проверки и локальную отрисовку; нативная приёмка ожидается.
- Локальный музыкальный плеер и ASCII-визуализатор; пауза анимации в Potato Mode.
- Первый запуск: создание локального профиля, Windows Setup с сохранением portable-версии, новая ASCII-иконка браузера и установщика.
- Скрытая пасхалка: тестовый механизм отдельно; не подключён к браузеру, оригинал не включён, требуется разрешение на распространение.
- Проверки установки, обновления, сохранности профилей и расхода ресурсов.

### Следующие 10 версий

| Версия | Название | План |
|---|---|---|
| 0.0.8 | Connected Update | Синхронизация профилей, аккаунты, импорт данных, интеграции с внешними сервисами, развитие Flowseal. |
| 0.0.9 | Extension Update | Расширения, управление разрешениями, проверка совместимости Chrome/Firefox. |
| 0.0.10 | Workspace Update II | Группы вкладок, рабочие пространства, разделённый экран, сохранение сессий. |
| 0.0.11 | Performance II | Развитие Potato Mode, анализ нагрузки отдельных вкладок, оптимизация запуска и памяти. |
| 0.0.12 | Privacy Update | Разрешения сайтов, приватные профили, блокировка трекеров, очистка данных. |
| 0.0.13 | Developer Update | Инструменты разработчика, инспектор запросов, командная палитра и пользовательские команды. |
| 0.0.14 | Cross-Platform Update | Linux ARM64, Windows x86, улучшение Linux-поддержки, проверка macOS. |
| 0.0.15 | Accessibility Update | Клавиатурное управление, масштабирование, видимый фокус, читаемость. |
| 0.0.16 | LOW Ecosystem Update | Интеграции LOW CLI Agent и LOW Multi Space, общие темы и локальные рабочие процессы. |
| 0.0.17 | Stability Update | Аудит безопасности, регрессионные тесты, исправление дефектов и подготовка 0.1.0. |

### Правила выпуска

- Порядок может измениться по итогам тестирования и обратной связи.
- Не обещать OAuth-синхронизацию, универсальные WebExtensions или автоматические системные стратегии без подтверждённых возможностей движков и официальных интерфейсов.
- Не выдавать мягкие ресурсные цели за жёсткие лимиты ОС.
- Каждый релиз: проверенные Windows/Linux сборки, тесты, RU/EN описание изменений, честные ограничения и сохранность данных.

## English

[Русский](#русский) · **English**

The roadmap gives each LOW Browser update a clear theme and acceptance focus, not a release date. Only implemented and verified features belong in a release. For technical dependencies and constraints, see [ROADMAP.md](ROADMAP.md).

### Release history and current milestone

| Version | Name | Main theme |
|---|---|---|
| 0.0.1 | Foundation Update | Browser foundation, configurable tabs and home screen. |
| 0.0.2 | Workspace Update | Resizable tab panel, window frame and updater. |
| 0.0.3 | Adaptive Energy Update | Resource management, Adaptive and Full Potato. |
| 0.0.4 | Performance Update | Tab switching and energy-management optimization. |
| 0.0.5 | DITHER NOIR Update | LOW's monochrome visual identity. |
| 0.0.6 | Identity & Privacy Update | Local profiles, credential vault, HTML/CSV import, personalization, limited CSS compatibility, Flowseal metadata verification and soft RAM-saving policies on Linux. |

Published releases: [GitHub Releases](https://github.com/Ladan444/low-browser/releases).

### 0.0.7 — Personalization Update

- Home page: optional bookmarks bar, custom backgrounds, images and GIFs, widgets, personalized time-of-day greetings and developer remarks. Bounded local color/PNG/JPEG backgrounds and GIF portal have passed pure/local renderer checks; native acceptance remains pending.
- Local music player and ASCII music visualizer; pause animation in Potato Mode.
- First run: local profile creation, Windows Setup while keeping portable builds, new ASCII browser and installer icon.
- Hidden Easter egg: standalone test-only mechanism; not wired into the browser, no original image included, distribution permission pending.
- Validate installation, updating, profile preservation and resource usage.

### Next 10 versions

| Version | Name | Plan |
|---|---|---|
| 0.0.8 | Connected Update | Profile synchronization, accounts, data import, external service integrations and further Flowseal integration. |
| 0.0.9 | Extension Update | Extensions, permission management and verified Chrome/Firefox compatibility. |
| 0.0.10 | Workspace Update II | Tab groups, workspaces, split view and session restoration. |
| 0.0.11 | Performance II | Improved Potato Mode, per-tab resource analysis, startup and memory optimization. |
| 0.0.12 | Privacy Update | Site permissions, private profiles, tracker blocking and data cleanup. |
| 0.0.13 | Developer Update | Developer tools, request inspector, command palette and custom commands. |
| 0.0.14 | Cross-Platform Update | Linux ARM64, Windows x86, improved Linux support and macOS verification. |
| 0.0.15 | Accessibility Update | Keyboard navigation, scaling, visible focus and readability. |
| 0.0.16 | LOW Ecosystem Update | Integration with LOW CLI Agent and LOW Multi Space, shared themes and local workflows. |
| 0.0.17 | Stability Update | Security audit, regression testing, fixes and preparation for 0.1.0. |

### Release rules

- The order may change in response to testing and feedback.
- Do not promise OAuth synchronization, universal WebExtensions or automated system strategies without verified engine capabilities and official interfaces.
- Do not present soft resource targets as hard operating-system limits.
- Each release requires verified Windows/Linux builds, tests, RU/EN release notes, honest limitations and data preservation.
