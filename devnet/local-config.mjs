// The settings of the devnet stack that belong to one machine. Each one comes from the environment,
// else from `devnet/.env.local`, which git ignores:
//
//     KORA_DIR=<folder with fee-payer.json and api-key>      default target/devnet/kora
//     KORA_BIN=<the Kora binary>                             default target/kora-bin/kora
//     WALLET_URL, WALLET_SMOKE_*                             the wallet's smoke suite, see
//                                                            apps/wallet/README.md, "Smoke suite"
//     REGISTRY_SMOKE_*                                       the registry's smoke suite, see
//                                                            apps/intents-playground/README.md

import { readFileSync } from "node:fs";
import { parseEnv } from "node:util";

const ROOT = new URL("..", import.meta.url).pathname;
const FILE = `${ROOT}devnet/.env.local`;

function fileValues() {
  try {
    return parseEnv(readFileSync(FILE, "utf8"));
  } catch (error) {
    if (error.code === "ENOENT") return {};
    throw error;
  }
}

export function localConfig() {
  const values = { ...fileValues(), ...process.env };

  return {
    file: FILE,
    koraDir: values.KORA_DIR ?? `${ROOT}target/devnet/kora`,
    koraBin: values.KORA_BIN ?? `${ROOT}target/kora-bin/kora`,
    smokeEnv: Object.fromEntries(
      Object.entries(values).filter(
        ([name]) =>
          name === "WALLET_URL" ||
          name.startsWith("WALLET_SMOKE_") ||
          name.startsWith("REGISTRY_SMOKE_")
      )
    ),
  };
}
