const { contextBridge, ipcRenderer } = require("electron");

contextBridge.exposeInMainWorld("lowBrowser", {
  isDesktop: true,
  openExternal(url) {
    if (typeof url === "string") ipcRenderer.send("low:open-external", url);
  },
  onNewWindow(callback) {
    const listener = (_event, url) => callback(url);
    ipcRenderer.on("low:new-window", listener);
    return () => ipcRenderer.removeListener("low:new-window", listener);
  }
});