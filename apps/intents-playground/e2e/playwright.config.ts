/// <reference types="node" />

import { defineConfig } from "@playwright/test";

/// The registry that the suite opens: a deployed origin, else the dev server that the suite starts.
const TARGET = process.env.REGISTRY_SMOKE_URL;
const DEV_PORT = 5182;
const PUBLIC_DEVNET = "https://api.devnet.solana.com";

// The smoke suite reads the registry in headless Chromium and signs nothing. Without
// `REGISTRY_SMOKE_URL` it starts the playground's dev server as the hosted build runs: against the
// devnet service, with the browser on public devnet. See the README, "Smoke suite".
export default defineConfig({
  testDir: ".",
  testMatch: "*.e2e.ts",
  outputDir: "../test-results/smoke",
  fullyParallel: false,
  workers: 1,
  retries: 0,
  timeout: 90_000,
  expect: { timeout: 30_000 },
  reporter: [["list"]],
  use: { baseURL: TARGET ?? `http://localhost:${DEV_PORT}` },
  ...(TARGET === undefined
    ? {
        webServer: {
          command: `vite --port ${DEV_PORT} --strictPort`,
          cwd: new URL("..", import.meta.url).pathname,
          url: `http://localhost:${DEV_PORT}/`,
          reuseExistingServer: false,
          timeout: 120_000,
          env: {
            VITE_PLAYGROUND_SERVICE: process.env.REGISTRY_SMOKE_SERVICE ?? "http://127.0.0.1:8790",
            VITE_PLAYGROUND_RPC: PUBLIC_DEVNET,
            VITE_PLAYGROUND_PAGE_RPC: PUBLIC_DEVNET,
          },
        },
      }
    : {}),
});
