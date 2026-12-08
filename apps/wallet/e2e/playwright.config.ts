import { defineConfig } from "@playwright/test";

// The smoke suite drives the wallet against devnet with the test key of a Chromium profile. The
// cases share that key, so they run in order on one worker. See the README, "Smoke suite".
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
});
