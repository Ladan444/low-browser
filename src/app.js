import "./styles.css";
import {
  HOME,
  INTERNAL_PAGES,
  SEARCH_ENGINES,
  escapeHTML as e,
  hostName,
  pageTitle,
  safeHttpUrl
} from "./data.js";
import {
  aboutPage,
  bookmarksPage,
  helpPage,
  historyPage,
  homePage,
  keysPage,
  notFoundPage,
  settingsPage
} from "./pages.js";

const DEFAULT_SETTINGS = {
  theme: "green",
  search: "duckduckgo",
  scanlines: true,
  homepage: HOME
};

const STARTER_BOOKMARKS = [
  {
    id: "starter-cli-agent",
    title: "low-cli-agent на GitHub",
    url: "https://github.com/Ladan444/low-cli-agent"
  },
  {
    id: "starter-about",
    title: "Философия LOW-BROWSER",
    url: "low://about"
  }
];

const $ = selector => document.querySelector(selector);
const dom = {
  tabs: $("#tabs"),
  viewport: $("#viewport"),
  address: $("#address-input"),
  addressState: $("#address-state"),
  back: $("#back"),
  forward: $("#forward"),
  bookmark: $("#bookmark-toggle"),
  statusMode: $("#status-mode"),
  statusUrl: $("#status-url"),
  tabCount: $("#tab-count"),
  toast: $("#toast")
};

let sequence = 0;
let toastTimer;

function uid(prefix) {
  sequence += 1;
  return `${prefix}-${Date.now().toString(36)}-${sequence.toString(36)}`;
}

function readStorage(key, fallback) {
  try {
    const value = localStorage.getItem(key);
    return value ? JSON.parse(value) : fallback;
  } catch {
    return fallback;
  }
}

function writeStorage(key, value) {
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    // Браузер может запретить хранилище. Сеанс продолжит работать без него.
  }
}

function loadSettings() {
  const saved = readStorage("low-browser.settings.v1", {});
  return {
    theme: ["green", "amber", "mono"].includes(saved.theme) ? saved.theme : DEFAULT_SETTINGS.theme,
    search: Object.hasOwn(SEARCH_ENGINES, saved.search) ? saved.search : DEFAULT_SETTINGS.search,
    scanlines: typeof saved.scanlines === "boolean" ? saved.scanlines : DEFAULT_SETTINGS.scanlines,
    homepage: typeof saved.homepage === "string" && saved.homepage.trim() ? saved.homepage : DEFAULT_SETTINGS.homepage
  };
}

function loadBookmarks() {
  const saved = readStorage("low-browser.bookmarks.v1", STARTER_BOOKMARKS);
  if (!Array.isArray(saved)) return [...STARTER_BOOKMARKS];
  return saved.filter(item =>
    item && typeof item.id === "string" && typeof item.title === "string" && typeof item.url === "string"
  ).slice(0, 500);
}

const state = {
  settings: loadSettings(),
  bookmarks: loadBookmarks(),
  history: [],
  tabs: [],
  activeId: null,
  sessionId: `LW-${Math.random().toString(36).slice(2, 6).toUpperCase()}-${Date.now().toString(36).slice(-3).toUpperCase()}`
};

function isWeb(url) {
  return url.startsWith("http://") || url.startsWith("https://");
}

function makeTab(url = HOME) {
  return {
    id: uid("tab"),
    url,
    title: pageTitle(url),
    history: [url],
    cursor: 0,
    loading: isWeb(url)
  };
}

const firstTab = makeTab(HOME);
state.tabs.push(firstTab);
state.activeId = firstTab.id;

function currentTab() {
  return state.tabs.find(tab => tab.id === state.activeId) || state.tabs[0];
}

function findTab(id) {
  return state.tabs.find(tab => tab.id === id);
}

function nowTime() {
  return new Date().toLocaleTimeString("ru-RU", { hour: "2-digit", minute: "2-digit" });
}

function saveSettings() {
  writeStorage("low-browser.settings.v1", state.settings);
}

function saveBookmarks() {
  writeStorage("low-browser.bookmarks.v1", state.bookmarks);
}

function applySettings() {
  document.documentElement.dataset.theme = state.settings.theme;
  document.body.classList.toggle("scanlines", state.settings.scanlines);
  document.querySelector('meta[name="theme-color"]').content = {
    green: "#050805",
    amber: "#090703",
    mono: "#080808"
  }[state.settings.theme];
}

function toast(message, error = false) {
  clearTimeout(toastTimer);
  dom.toast.textContent = message;
  dom.toast.classList.toggle("error", error);
  dom.toast.classList.add("visible");
  toastTimer = setTimeout(() => dom.toast.classList.remove("visible"), 3400);
}

function normalizeHomepage(value) {
  const input = value.trim();
  if (input.startsWith("low://")) return INTERNAL_PAGES[input] ? input : HOME;
  if (safeHttpUrl(input)) return safeHttpUrl(input);
  if (/^(localhost|(?:\d{1,3}\.){3}\d{1,3}|[\w-]+(?:\.[\w-]+)+)(?::\d+)?(?:[/?#].*)?$/i.test(input)) {
    return `https://${input}`;
  }
  return HOME;
}

function resolveInput(raw) {
  const input = raw.trim();
  if (!input) return null;
  if (input.startsWith("/")) return { command: input };

  if (input.startsWith("low://")) {
    return { url: input.toLowerCase() };
  }

  if (/^https?:\/\//i.test(input)) {
    const safe = safeHttpUrl(input);
    return safe ? { url: safe } : { url: SEARCH_ENGINES[state.settings.search].url(input) };
  }

  if (/^(localhost|(?:\d{1,3}\.){3}\d{1,3}|[\w-]+(?:\.[\w-]+)+)(?::\d+)?(?:[/?#].*)?$/i.test(input)) {
    return { url: `https://${input}` };
  }

  return { url: SEARCH_ENGINES[state.settings.search].url(input) };
}

function recordHistory(tab) {
  if (!tab.url || tab.url === HOME) return;
  const previous = state.history[0];
  if (previous && previous.url === tab.url && Date.now() - previous.time < 1500) return;
  state.history.unshift({
    id: uid("history"),
    title: tab.title || pageTitle(tab.url),
    url: tab.url,
    time: Date.now()
  });
  state.history = state.history.slice(0, 250);
}

function navigate(raw, options = {}) {
  const resolved = resolveInput(raw);
  if (!resolved) return;
  if (resolved.command) {
    executeCommand(resolved.command);
    return;
  }

  const tab = findTab(options.tabId) || currentTab();
  const url = resolved.url;
  const sameUrl = tab.url === url;

  if (!sameUrl) {
    if (options.replace) {
      tab.history[tab.cursor] = url;
    } else {
      tab.history = tab.history.slice(0, tab.cursor + 1);
      tab.history.push(url);
      tab.cursor = tab.history.length - 1;
    }
  }

  tab.url = url;
  tab.title = pageTitle(url);
  tab.loading = isWeb(url);
  if (!sameUrl && options.record !== false) recordHistory(tab);
  state.activeId = tab.id;
  dom.address.blur();
  render();
}

function travel(direction) {
  const tab = currentTab();
  const next = tab.cursor + direction;
  if (next < 0 || next >= tab.history.length) return;
  tab.cursor = next;
  tab.url = tab.history[next];
  tab.title = pageTitle(tab.url);
  tab.loading = isWeb(tab.url);
  render();
}

function newTab(requestedUrl) {
  const target = requestedUrl || state.settings.homepage || HOME;
  const tab = makeTab(HOME);
  state.tabs.push(tab);
  state.activeId = tab.id;
  if (target !== HOME) {
    navigate(target, { tabId: tab.id, replace: true, record: false });
  } else {
    render();
  }
}

function closeTab(id = state.activeId) {
  const index = state.tabs.findIndex(tab => tab.id === id);
  if (index === -1) return;
  const wasActive = state.activeId === id;
  state.tabs.splice(index, 1);

  if (!state.tabs.length) {
    const replacement = makeTab(HOME);
    state.tabs.push(replacement);
    state.activeId = replacement.id;
  } else if (wasActive) {
    const next = state.tabs[Math.min(index, state.tabs.length - 1)];
    state.activeId = next.id;
  }
  render();
}

function isBookmarked(url) {
  return state.bookmarks.some(item => item.url === url);
}

function toggleBookmark() {
  const tab = currentTab();
  const index = state.bookmarks.findIndex(item => item.url === tab.url);
  if (index >= 0) {
    const [removed] = state.bookmarks.splice(index, 1);
    toast(`[ ok ] удалено из закладок: ${removed.title}`);
  } else {
    state.bookmarks.unshift({
      id: uid("bookmark"),
      title: tab.title || pageTitle(tab.url),
      url: tab.url
    });
    toast(`[ ok ] сохранено локально: ${tab.title || pageTitle(tab.url)}`);
  }
  saveBookmarks();
  render();
}

function deleteBookmark(id) {
  const index = state.bookmarks.findIndex(item => item.id === id);
  if (index === -1) return;
  const [removed] = state.bookmarks.splice(index, 1);
  saveBookmarks();
  toast(`[ ok ] закладка удалена: ${removed.title}`);
  render();
}

function clearHistory() {
  state.history = [];
  toast("[ ok ] история сеанса очищена");
  render();
}

function executeCommand(raw) {
  const [command, ...rest] = raw.trim().split(/\s+/);
  const argument = rest.join(" ").trim();
  const routes = {
    "/home": HOME,
    "/about": "low://about",
    "/help": "low://help",
    "/keys": "low://keys",
    "/settings": "low://settings",
    "/bookmarks": "low://bookmarks",
    "/history": "low://history"
  };

  if (routes[command]) {
    navigate(routes[command]);
    return;
  }

  switch (command.toLowerCase()) {
    case "/theme": {
      if (!["green", "amber", "mono"].includes(argument.toLowerCase())) {
        toast("Использование: /theme green|amber|mono", true);
        return;
      }
      state.settings.theme = argument.toLowerCase();
      saveSettings();
      applySettings();
      render();
      toast(`[ ok ] палитра: ${state.settings.theme}`);
      break;
    }
    case "/scanlines": {
      if (!["on", "off"].includes(argument.toLowerCase())) {
        toast("Использование: /scanlines on|off", true);
        return;
      }
      state.settings.scanlines = argument.toLowerCase() === "on";
      saveSettings();
      applySettings();
      toast(`[ ok ] scanlines: ${argument.toLowerCase()}`);
      break;
    }
    case "/open":
      if (!argument) toast("Использование: /open <адрес>", true);
      else navigate(argument);
      break;
    case "/search":
      if (!argument) toast("Использование: /search <запрос>", true);
      else navigate(SEARCH_ENGINES[state.settings.search].url(argument));
      break;
    case "/save":
      toggleBookmark();
      break;
    case "/clear":
      clearHistory();
      break;
    case "/close":
      closeTab();
      break;
    case "/exit":
      toast("LOW-BROWSER не держит вас. Закройте окно, когда закончите.");
      break;
    default:
      toast(`Ошибка: неизвестная команда ${command}. Введите /help`, true);
  }
}

function renderTabs() {
  dom.tabs.innerHTML = state.tabs.map(tab => `
    <div class="tab ${tab.id === state.activeId ? "active" : ""}" role="tab" tabindex="0" aria-selected="${tab.id === state.activeId}" data-tab-id="${tab.id}" title="${e(tab.title)} — ${e(tab.url)}">
      <span class="tab-glyph">${tab.loading ? "..." : "&gt;_"}</span>
      <span class="tab-title">${e(tab.title)}</span>
      <button class="tab-close" type="button" data-close-tab="${tab.id}" aria-label="Закрыть вкладку" title="Закрыть"><svg><use href="#i-close" /></svg></button>
    </div>`).join("");
}

function renderNavigation(tab) {
  dom.back.disabled = tab.cursor <= 0;
  dom.forward.disabled = tab.cursor >= tab.history.length - 1;
  dom.address.value = tab.url;
  dom.address.title = tab.url;
  dom.addressState.innerHTML = `<svg><use href="${isWeb(tab.url) ? "#i-lock" : "#i-terminal"}" /></svg>`;
  dom.addressState.title = isWeb(tab.url) ? "Удалённая страница" : "Локальная страница";
  dom.bookmark.classList.toggle("saved", isBookmarked(tab.url));
  dom.bookmark.title = isBookmarked(tab.url) ? "Удалить из закладок" : "Добавить в закладки";
}

function renderStatus(tab) {
  dom.statusMode.textContent = tab.loading ? "[ ... ] загружаю" : "[ ok ] готов";
  dom.statusUrl.textContent = tab.url;
  dom.tabCount.textContent = `ВКЛАДОК: ${state.tabs.length}`;
  document.title = `${tab.title} — LOW-BROWSER`;
}

function webPage(tab) {
  const wrapper = document.createElement("section");
  wrapper.className = "web-page";

  const notice = document.createElement("div");
  notice.className = "web-notice";
  notice.innerHTML = `
    <span class="web-label">[ WEB / ${e(hostName(tab.url))} ]</span>
    <span class="web-message">${window.lowBrowser?.isDesktop ? "Независимый Chromium-просмотр. Интерфейс не получает доступ к странице." : "Если страница пуста, сайт запрещает встраивание. Откройте её снаружи."}</span>
    <button type="button" data-external="${e(tab.url)}">OPEN EXTERNAL ↗</button>`;
  wrapper.append(notice);

  if (window.lowBrowser?.isDesktop) {
    const view = document.createElement("webview");
    view.setAttribute("src", tab.url);
    view.setAttribute("partition", "persist:low-browser");
    view.setAttribute("webpreferences", "contextIsolation=yes, nodeIntegration=no, sandbox=yes");
    view.setAttribute("allowpopups", "");
    view.style.width = "100%";
    view.style.height = "100%";

    view.addEventListener("did-start-loading", () => {
      tab.loading = true;
      updateWebChrome(tab);
    });
    view.addEventListener("did-stop-loading", () => {
      tab.loading = false;
      updateWebChrome(tab);
    });
    view.addEventListener("page-title-updated", event => {
      if (event.title) tab.title = event.title;
      updateWebChrome(tab);
    });
    const syncNavigation = event => {
      if (!event.url || event.url === tab.url) return;
      tab.url = event.url;
      tab.title = pageTitle(event.url);
      tab.history = tab.history.slice(0, tab.cursor + 1);
      tab.history.push(event.url);
      tab.cursor = tab.history.length - 1;
      recordHistory(tab);
      updateWebChrome(tab);
    };
    view.addEventListener("did-navigate", syncNavigation);
    view.addEventListener("did-navigate-in-page", syncNavigation);
    view.addEventListener("did-fail-load", event => {
      if (event.errorCode === -3) return;
      tab.loading = false;
      updateWebChrome(tab);
      if (tab.id === state.activeId) toast(`[ web ] ${event.errorDescription || "Не удалось загрузить страницу"}`, true);
    });
    view.addEventListener("new-window", event => {
      if (event.url) newTab(event.url);
    });
    wrapper.append(view);
  } else {
    const frame = document.createElement("iframe");
    frame.className = "web-frame";
    frame.src = tab.url;
    frame.title = tab.title;
    frame.referrerPolicy = "strict-origin-when-cross-origin";
    frame.setAttribute("sandbox", "allow-downloads allow-forms allow-modals allow-pointer-lock allow-popups allow-popups-to-escape-sandbox allow-same-origin allow-scripts");
    frame.addEventListener("load", () => {
      tab.loading = false;
      updateWebChrome(tab);
    });
    wrapper.append(frame);
  }

  return wrapper;
}

function updateWebChrome(tab) {
  renderTabs();
  if (tab.id !== state.activeId) return;
  renderStatus(tab);
  if (document.activeElement !== dom.address) dom.address.value = tab.url;
  dom.bookmark.classList.toggle("saved", isBookmarked(tab.url));
}

function renderViewport(tab) {
  dom.viewport.scrollTop = 0;
  if (!tab.url.startsWith("low://")) {
    dom.viewport.replaceChildren(webPage(tab));
    return;
  }

  const pages = {
    "low://home": () => homePage({
      bookmarks: state.bookmarks,
      settings: state.settings,
      tabCount: state.tabs.length,
      sessionId: state.sessionId,
      now: nowTime()
    }),
    "low://about": aboutPage,
    "low://help": helpPage,
    "low://keys": keysPage,
    "low://settings": () => settingsPage({
      settings: state.settings,
      bookmarkCount: state.bookmarks.length,
      historyCount: state.history.length
    }),
    "low://bookmarks": () => bookmarksPage({ bookmarks: state.bookmarks }),
    "low://history": () => historyPage({ history: state.history })
  };

  dom.viewport.innerHTML = pages[tab.url] ? pages[tab.url]() : notFoundPage(tab.url);
}

function render() {
  const tab = currentTab();
  if (!tab) return;
  state.activeId = tab.id;
  renderTabs();
  renderNavigation(tab);
  renderStatus(tab);
  renderViewport(tab);
}

function openExternal(rawUrl) {
  const url = safeHttpUrl(rawUrl);
  if (!url) {
    toast("Можно открыть снаружи только HTTP/HTTPS-адрес", true);
    return;
  }
  if (window.lowBrowser?.openExternal) window.lowBrowser.openExternal(url);
  else window.open(url, "_blank", "noopener,noreferrer");
}

$("#new-tab").addEventListener("click", () => newTab());
$("#quick-help").addEventListener("click", () => navigate("low://help"));
$("#back").addEventListener("click", () => travel(-1));
$("#forward").addEventListener("click", () => travel(1));
$("#home").addEventListener("click", () => navigate(state.settings.homepage || HOME));
$("#reload").addEventListener("click", () => {
  const tab = currentTab();
  if (isWeb(tab.url)) tab.loading = true;
  render();
  toast("[ ok ] страница обновлена");
});
$("#bookmark-toggle").addEventListener("click", toggleBookmark);

$("#nav-form").addEventListener("submit", event => {
  event.preventDefault();
  navigate(dom.address.value);
});

dom.address.addEventListener("focus", () => dom.address.select());
dom.address.addEventListener("keydown", event => {
  if (event.key === "Escape") {
    dom.address.value = currentTab().url;
    dom.address.blur();
  }
});

document.addEventListener("submit", event => {
  const homeForm = event.target.closest("[data-home-command]");
  if (homeForm) {
    event.preventDefault();
    const input = homeForm.elements.command;
    if (input.value.trim()) navigate(input.value);
    return;
  }

  const settingsForm = event.target.closest("[data-settings-form]");
  if (settingsForm) {
    event.preventDefault();
    const data = new FormData(settingsForm);
    state.settings = {
      theme: ["green", "amber", "mono"].includes(data.get("theme")) ? data.get("theme") : "green",
      search: Object.hasOwn(SEARCH_ENGINES, data.get("search")) ? data.get("search") : "duckduckgo",
      scanlines: data.get("scanlines") === "on",
      homepage: normalizeHomepage(String(data.get("homepage") || HOME))
    };
    saveSettings();
    applySettings();
    render();
    toast("[ ok ] настройки сохранены локально");
  }
});

document.addEventListener("click", event => {
  const close = event.target.closest("[data-close-tab]");
  if (close) {
    event.stopPropagation();
    closeTab(close.dataset.closeTab);
    return;
  }

  const tab = event.target.closest("[data-tab-id]");
  if (tab) {
    state.activeId = tab.dataset.tabId;
    render();
    return;
  }

  const nav = event.target.closest("[data-nav]");
  if (nav) {
    navigate(nav.dataset.nav);
    return;
  }

  const bookmark = event.target.closest("[data-bookmark-open]");
  if (bookmark) {
    const item = state.bookmarks.find(entry => entry.id === bookmark.dataset.bookmarkOpen);
    if (item) navigate(item.url);
    return;
  }

  const bookmarkDelete = event.target.closest("[data-bookmark-delete]");
  if (bookmarkDelete) {
    deleteBookmark(bookmarkDelete.dataset.bookmarkDelete);
    return;
  }

  const historyItem = event.target.closest("[data-history-open]");
  if (historyItem) {
    const item = state.history.find(entry => entry.id === historyItem.dataset.historyOpen);
    if (item) navigate(item.url);
    return;
  }

  const external = event.target.closest("[data-external]");
  if (external) {
    openExternal(external.dataset.external);
    return;
  }

  if (event.target.closest("[data-clear-history]")) {
    clearHistory();
    return;
  }

  if (event.target.closest("[data-clear-bookmarks]")) {
    if (state.bookmarks.length && window.confirm("Удалить все закладки LOW-BROWSER?")) {
      state.bookmarks = [];
      saveBookmarks();
      render();
      toast("[ ok ] закладки удалены");
    }
    return;
  }

  const theme = event.target.closest("[data-theme-value]");
  if (theme) {
    const form = theme.closest("[data-settings-form]");
    form.elements.theme.value = theme.dataset.themeValue;
    form.querySelectorAll("[data-theme-value]").forEach(button => {
      button.classList.toggle("active", button === theme);
    });
    return;
  }

  if (event.target.closest("[data-reset-settings]")) {
    state.settings = { ...DEFAULT_SETTINGS };
    saveSettings();
    applySettings();
    render();
    toast("[ ok ] настройки сброшены");
  }
});

document.addEventListener("keydown", event => {
  const tag = event.target.tagName;
  const typing = tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || event.target.isContentEditable;

  if (event.altKey && !event.ctrlKey && !event.metaKey) {
    const key = event.key.toLowerCase();
    if (key === "t") {
      event.preventDefault();
      newTab();
    } else if (key === "w") {
      event.preventDefault();
      closeTab();
    } else if (key === "d") {
      event.preventDefault();
      dom.address.focus();
      dom.address.select();
    } else if (key === "b") {
      event.preventDefault();
      toggleBookmark();
    } else if (event.key === "ArrowLeft") {
      event.preventDefault();
      travel(-1);
    } else if (event.key === "ArrowRight") {
      event.preventDefault();
      travel(1);
    } else if (event.key === "Home") {
      event.preventDefault();
      navigate(state.settings.homepage || HOME);
    }
    return;
  }

  if (typing || event.ctrlKey || event.metaKey) return;
  if (event.key === "/") {
    event.preventDefault();
    dom.address.focus();
    dom.address.select();
  } else if (event.key === "?") {
    event.preventDefault();
    navigate("low://keys");
  } else if (event.key === "Escape") {
    dom.viewport.focus();
  }
});

dom.tabs.addEventListener("keydown", event => {
  if ((event.key === "Enter" || event.key === " ") && event.target.matches("[data-tab-id]")) {
    event.preventDefault();
    state.activeId = event.target.dataset.tabId;
    render();
  }
});

window.lowBrowser?.onNewWindow?.(url => newTab(url));

setInterval(() => {
  document.querySelectorAll("[data-clock]").forEach(clock => {
    clock.textContent = nowTime();
  });
}, 30000);

applySettings();
render();