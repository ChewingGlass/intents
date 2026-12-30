import { basename, dirname } from "node:path";
import { defineConfig } from "@playwright/test";

import smoke from "./playwright.config";

// Runs the one spec file that `WALLET_SPEC` names, with the settings of the smoke suite.
// `scripts/wallet-spec.mjs` sets it. A spec outside `e2e` never joins the smoke suite.
const spec = process.env.WALLET_SPEC;
if (!spec) throw new Error("Set WALLET_SPEC to a spec file. See scripts/wallet-spec.mjs.");

export default defineConfig({
  ...smoke,
  testDir: dirname(spec),
  testMatch: basename(spec),
  outputDir: "../test-results/spec",
});
