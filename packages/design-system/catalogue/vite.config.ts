import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

export default defineConfig({
  root: "catalogue",
  plugins: [react(), tailwindcss()],
  build: {
    outDir: "../dist-catalogue",
    emptyOutDir: true,
  },
});
