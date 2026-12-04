import tailwindcss from "@tailwindcss/vite";
import { defineConfig } from "vite";

// The dev server forwards `/api` to a local intents service, so the page needs no CORS. A build
// for devnet reads the service's URL from `VITE_SERVICE_URL` instead.
export default defineConfig({
  resolve: { alias: { "@": new URL("./src", import.meta.url).pathname } },
  esbuild: { jsx: "automatic" },
  plugins: [tailwindcss()],
  server: {
    port: 5180,
    proxy: {
      "/api": {
        target: "http://127.0.0.1:8790",
        rewrite: (path) => path.replace(/^\/api/, ""),
      },
    },
  },
});
