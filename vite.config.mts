// The UI of the Tauri app.
// It talks to Rust through src/renderer/shared/platform/appApi.ts.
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
      "@renderer": resolve(import.meta.dirname, "src/renderer"),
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
    outDir: "../../dist",
    emptyOutDir: true,
    target: "es2022",
    // The app loads its files from disk, not over the network, so one larger chunk is fine.
    // The limit still flags a sudden jump.
    chunkSizeWarningLimit: 750,
  },
});
