import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

export default defineConfig({
  base: "/",
  plugins: [react()],
  server: {
    host: "127.0.0.1",
    port: 5174,
    strictPort: true,
    fs: { allow: ["../.."] },
    proxy: { "/api": { target: "http://127.0.0.1:47615", ws: true } },
  },
  build: { outDir: "dist", emptyOutDir: true, target: "safari16" },
});
