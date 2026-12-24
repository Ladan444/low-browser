# low-browser

[English](README.md) · **Русский**

Браузер на Rust с терминальным интерфейсом, монохромной темой LOW DITHER NOIR и командами в адресной строке.

[Скачать последнюю версию](https://github.com/Ladan444/low-browser/releases/latest) · [v0.0.6](https://github.com/Ladan444/low-browser/releases/tag/v0.0.6) · [Инструкция по сборке](low-browser-rs/README.ru.md)

Для Windows x64 распакуйте ZIP и запустите `low-browser.exe` рядом с `portable.txt`. Нужен WebView2 Runtime.

Откройте **Настройки → Панель вкладок** или введите `/settings`. Панель можно разместить сверху, снизу, слева или справа. Компактная боковая панель раскрывается при наведении.

В настройках оформления можно переключить тёмную и светлую тему LOW DITHER NOIR; выбор запоминается локально. [Что изменилось в v0.0.5](releases/v0.0.5.md).

## ⚡ LOW Adaptive Energy Power

Кнопка ⚡ рядом с закладками открывает управление вкладками. Для Windows доступны бюджеты CPU и памяти, режимы Normal, Adaptive и Full Potato. Полную автоматическую выгрузку нужно разрешить отдельно. [Руководство](low-browser-rs/README.ru.md#low-adaptive-energy-power) · [Что изменилось в v0.0.4](releases/v0.0.4.md)

<a name="кандидат-006"></a>
## Версия 0.0.6

В версии 0.0.6 добавлены редактор тем, локальный конвертер изображений в ASCII, отдельные окна локальных профилей, ручное системное хранилище паролей, импорт закладок из HTML и локальный CSV-импорт паролей. Ограниченный локальный импорт CSS-пакетов расширений и сверка метаданных релиза/ZIP Flowseal прошли нативные тесты Windows и Linux на тестовых данных; замеры дерева процессов Linux и контролируемая выгрузка фоновых страниц также прошли нативную проверку. [Примечания к выпуску](releases/v0.0.6.md) · [Руководство](low-browser-rs/README.ru.md).

Импорт использует локальные HTML-экспорты закладок и CSV-экспорты паролей, а не OAuth Google/Mozilla или импорт истории. Совместимость расширений ограничена проверяемым поднабором CSS без JavaScript расширений. Запрос метаданных Flowseal и ручная локальная сверка ZIP не устанавливают и не запускают Zapret. Замеры CPU/RSS дерева процессов Linux и выгрузка допустимых фоновых страниц при превышении цели памяти по явному разрешению прошли нативные проверки; цели CPU/RAM не являются жёсткими лимитами ОС.

## План разработки

[Семь направлений, зависимости и критерии приёмки](00-foundation/ROADMAP.md) · [Тематический план версий (RU / EN)](00-foundation/RELEASE_ROADMAP.md) · Приоритет — Adaptive, изоляция профилей и защита данных.

[Видение](00-foundation/VISION.md) · [Спецификация](00-foundation/SPEC.md) · [Архитектура](00-foundation/ARCHITECTURE.md) · [Правила](00-foundation/AGENTS.md)

Этапы 00–05 формируют общую основу. После 05 можно независимо вести работу над данными, навигацией и интерфейсом. Автоматическую выгрузку подключать после появления сигналов загрузок и фоновой активности. Финальная приёмка объединяет все направления.

| Этап | Задачи | Приёмка | Статус |
|---|---|---|---|
| 00. Воспроизводимая исходная версия | [План](01-stages/00-foundation/PROMPT.md) | [Проверки](01-stages/00-foundation/CHECKLIST.md) | [В работе](01-stages/00-foundation/STATUS.md) |
| 01. Четыре сборки и надёжный CI | [План](01-stages/01-platforms-ci/PROMPT.md) | [Проверки](01-stages/01-platforms-ci/CHECKLIST.md) | [Запланирован](01-stages/01-platforms-ci/STATUS.md) |
| 02. Проверка возможностей движков | [План](01-stages/02-engine-validation/PROMPT.md) | [Проверки](01-stages/02-engine-validation/CHECKLIST.md) | [В работе](01-stages/02-engine-validation/STATUS.md) |
| 03. Команды, навигация и фокус | [План](01-stages/03-core-stabilization/PROMPT.md) | [Проверки](01-stages/03-core-stabilization/CHECKLIST.md) | [Запланирован](01-stages/03-core-stabilization/STATUS.md) |
| 04. Окна и жизненный цикл вкладок | [План](01-stages/04-window-tab-engine/PROMPT.md) | [Проверки](01-stages/04-window-tab-engine/CHECKLIST.md) | [В работе](01-stages/04-window-tab-engine/STATUS.md) |
| 05. Профили, приватность и запись настроек | [План](01-stages/05-privacy-storage/PROMPT.md) | [Проверки](01-stages/05-privacy-storage/CHECKLIST.md) | [Запланирован](01-stages/05-privacy-storage/STATUS.md) |
| 06. Первый запуск и восстановление | [План](01-stages/06-onboarding-sessions/PROMPT.md) | [Проверки](01-stages/06-onboarding-sessions/CHECKLIST.md) | [Запланирован](01-stages/06-onboarding-sessions/STATUS.md) |
| 07. Повседневные функции | [План](01-stages/07-browser-features/PROMPT.md) | [Проверки](01-stages/07-browser-features/CHECKLIST.md) | [Запланирован](01-stages/07-browser-features/STATUS.md) |
| 08. Командная строка и темы | [План](01-stages/08-terminal-themes/PROMPT.md) | [Проверки](01-stages/08-terminal-themes/CHECKLIST.md) | [В работе](01-stages/08-terminal-themes/STATUS.md) |
| 09. Управление памятью | [План](01-stages/09-memory-engine/PROMPT.md) | [Проверки](01-stages/09-memory-engine/CHECKLIST.md) | [В работе](01-stages/09-memory-engine/STATUS.md) |
| 10. Производительность и регрессии | [План](01-stages/10-performance/PROMPT.md) | [Проверки](01-stages/10-performance/CHECKLIST.md) | [В работе](01-stages/10-performance/STATUS.md) |
| 11. Выпуск | [План](01-stages/11-release/PROMPT.md) | [Проверки](01-stages/11-release/CHECKLIST.md) | [В работе](01-stages/11-release/STATUS.md) |

[Производительность](02-topics/performance/README.ru.md) · [Темы](02-topics/themes/README.ru.md) · [Иконки](02-topics/icons/README.ru.md) · [Доступность](02-topics/accessibility/README.ru.md)
