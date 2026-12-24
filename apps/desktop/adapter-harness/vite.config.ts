import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

export default defineConfig({
  root: "adapter-harness",
  base: "./",
  plugins: [react(), tailwindcss()],
  clearScreen: false,
  server: { port: 5181, strictPort: true, host: "127.0.0.1" },
  build: {
    outDir: "../dist-adapter-harness",
    emptyOutDir: true,
    target: "es2022",
    chunkSizeWarningLimit: 900,
  },
});
