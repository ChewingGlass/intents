import tailwindcss from "@tailwindcss/vite";
import { defineConfig } from "vite";

// The primer is a second page, so `dist/primer.html` serves `/primer` on Pages without the wallet's
// code. The dev server forwards `/api` to a local intents service, so the page needs no CORS. The
// service is at `WALLET_SERVICE_URL`, or on port 8790. A build
// for devnet reads the service's URL from `VITE_SERVICE_URL` instead.
export default defineConfig({
  resolve: { alias: { "@": new URL("./src", import.meta.url).pathname } },
  esbuild: { jsx: "automatic" },
  plugins: [tailwindcss()],
  build: {
    rollupOptions: {
      input: {
        wallet: new URL("./index.html", import.meta.url).pathname,
        primer: new URL("./primer.html", import.meta.url).pathname,
      },
    },
  },
  server: {
    port: 5180,
    proxy: {
      "/api": {
        target: process.env.WALLET_SERVICE_URL ?? "http://127.0.0.1:8790",
        rewrite: (path) => path.replace(/^\/api/, ""),
      },
    },
  },
});
