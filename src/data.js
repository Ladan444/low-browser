export const VERSION = "0.2.0";
export const HOME = "low://home";

export const CAT = String.raw`      /\_/\
     ( o.o )    ~~~o
      > ^ <  _/    @@@
     /     \       @
    (_/   \_)`;

export const INTERNAL_PAGES = {
  "low://home": "Новая вкладка",
  "low://about": "Философия",
  "low://help": "Команды",
  "low://keys": "Клавиши",
  "low://settings": "Настройки",
  "low://bookmarks": "Закладки",
  "low://history": "История"
};

export const SEARCH_ENGINES = {
  duckduckgo: {
    name: "DuckDuckGo",
    url: query => `https://duckduckgo.com/?q=${encodeURIComponent(query)}`
  },
  google: {
    name: "Google",
    url: query => `https://www.google.com/search?q=${encodeURIComponent(query)}`
  },
  brave: {
    name: "Brave Search",
    url: query => `https://search.brave.com/search?q=${encodeURIComponent(query)}`
  }
};

export function escapeHTML(value) {
  return String(value ?? "").replace(/[&<>"']/g, char => ({
    "&": "&amp;",
    "<": "&lt;",
    ">": "&gt;",
    '"': "&quot;",
    "'": "&#39;"
  })[char]);
}

export function safeHttpUrl(value) {
  try {
    const url = new URL(value);
    return url.protocol === "http:" || url.protocol === "https:" ? url.href : null;
  } catch {
    return null;
  }
}

export function hostName(value) {
  try {
    return new URL(value).hostname.replace(/^www\./, "");
  } catch {
    return value;
  }
}

export function formatTime(timestamp) {
  return new Date(timestamp).toLocaleTimeString("ru-RU", {
    hour: "2-digit",
    minute: "2-digit"
  });
}

export function pageTitle(url) {
  if (INTERNAL_PAGES[url]) return INTERNAL_PAGES[url];
  if (url.startsWith("low://")) return "Страница не найдена";
  return hostName(url);
}