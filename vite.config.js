import { defineConfig } from "vite";

// Песочница Arena открывает dev-сервер через внешний preview-домен.
export default defineConfig({
  server: {
    host: "0.0.0.0",
    allowedHosts: true
  },
  preview: {
    host: "0.0.0.0",
    allowedHosts: true
  }
});