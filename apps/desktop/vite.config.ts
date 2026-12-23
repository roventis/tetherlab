import { defineConfig, loadEnv } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

// No @types/node in these workspaces; declare only what the warning uses.
declare const process: {
  cwd(): string;
  env: Record<string, string | undefined>;
};

// VITE_API_URL must be explicit for production: the app fails closed at
// runtime (visible configuration error) when it is missing, loopback, or
// non-HTTPS. The build only warns so local production-bundle scans can run
// with e.g. VITE_API_URL=https://api.example.invalid
function warnOnProductionApiUrl(mode: string): void {
  if (mode !== "production") return;
  const env = loadEnv(mode, process.cwd(), "");
  const value = (process.env.VITE_API_BASE_URL ?? process.env.VITE_API_URL ?? env.VITE_API_BASE_URL ?? env.VITE_API_URL)?.trim();
  let problem: string | null = null;
  if (!value) {
    problem = "VITE_API_URL/VITE_API_BASE_URL is not set";
  } else if (value.startsWith("/") && !value.startsWith("//")) {
    problem = null; // same-origin relative API base (InfinityFree hosting)
  } else {
    try {
      const url = new URL(value);
      const host = url.hostname.toLowerCase();
      const loopback =
        host === "localhost" || host.endsWith(".localhost") || host === "::1" ||
        host === "0.0.0.0" || /^127(?:\.\d{1,3}){3}$/.test(host);
      if (url.protocol !== "https:" || loopback) {
        problem = "VITE_API_URL must be a non-loopback HTTPS URL in production";
      }
    } catch {
      problem = "VITE_API_URL is not a valid URL";
    }
  }
  if (problem) {
    console.warn(
      `[tetherlab] WARNING: ${problem}. The production app will show a configuration error instead of silently using a fallback API.`,
    );
  }
}

// Tauri expects a fixed dev port and ignores src-tauri changes.
export default defineConfig(({ mode }) => {
  warnOnProductionApiUrl(mode);
  return {
    base: process.env.VITE_BASE_PATH || "/",
    plugins: [react(), tailwindcss()],
    clearScreen: false,
    server: { port: 5173, strictPort: true, host: "127.0.0.1" },
    build: { target: "es2022", chunkSizeWarningLimit: 900 },
  };
});
