import { resolve } from "node:path";
import { defineConfig } from "vitest/config";
import { releaseCsp, screens } from "./dev/vite-plugins.ts";

const page = (path: string) => resolve(import.meta.dirname, path);

export default defineConfig(({ mode }) => ({
  plugins: [screens(), ...(mode === "csp" ? [releaseCsp()] : [])],
  // Tauri expects a fixed port and no clearing of its log output.
  server: { port: 1420, strictPort: true, host: "127.0.0.1" },
  preview: { port: 1421, strictPort: true, host: "127.0.0.1" },
  clearScreen: false,
  build: {
    target: "es2022",
    rollupOptions: {
      // The app ships its page only. The harnesses are built for the e2e
      // suite's release-CSP check (`--mode csp`); the dev server serves
      // them in any mode.
      input: {
        main: page("index.html"),
        ...(mode === "csp" && { harness: page("src/dev/harness.html"), workspace: page("src/dev/workspace.html") }),
      } as Record<string, string>,
    },
  },
  test: {
    include: ["src/**/*.test.ts", "dev/**/*.test.ts"],
    environment: "node",
  },
}));
