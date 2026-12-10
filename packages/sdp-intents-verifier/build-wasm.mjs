// Builds the verifier crate for WebAssembly and copies the module to `wasm/verifier.wasm`. Cargo
// runs in the repository root, so it uses the toolchain that `rust-toolchain.toml` pins.

import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync } from "node:fs";

const ROOT = new URL("../../", import.meta.url).pathname;
const TARGET = "wasm32-unknown-unknown";
const BUILT = `${ROOT}target/${TARGET}/release/sdp_intents_verifier_wasm.wasm`;
const OUT = new URL("./wasm/", import.meta.url).pathname;

execFileSync(
  "cargo",
  ["build", "--locked", "--release", "-p", "sdp-intents-verifier-wasm", "--target", TARGET],
  { cwd: ROOT, stdio: "inherit" }
);
mkdirSync(OUT, { recursive: true });
copyFileSync(BUILT, `${OUT}verifier.wasm`);
