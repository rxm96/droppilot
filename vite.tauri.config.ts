// Renderer-only build for the Tauri app (no Electron main/preload plugins).
// The UI talks to Rust through src/renderer/shared/platform/tauriBridge.ts.
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import { execSync } from "node:child_process";
import { resolve } from "node:path";

const gitSha = (() => {
  try {
    return execSync("git rev-parse --short HEAD").toString().trim();
  } catch {
    return "";
  }
})();

export default defineConfig({
  root: "src/renderer",
  resolve: {
    alias: {
      "@renderer": resolve(__dirname, "src/renderer"),
    },
  },
  server: {
    host: "127.0.0.1",
    port: 5174,
    strictPort: true,
  },
  clearScreen: false,
  plugins: [react()],
  define: {
    __GIT_SHA__: JSON.stringify(gitSha),
  },
  build: {
    outDir: "../../dist/tauri-ui",
    emptyOutDir: true,
    target: "es2022",
  },
});
