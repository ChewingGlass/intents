// The settings of the devnet stack that belong to one machine. Each one comes from the environment,
// else from `devnet/.env.local`, which git ignores:
//
//     KORA_DIR=<folder with fee-payer.json and api-key>      default target/devnet/kora
//     KORA_BIN=<the Kora binary>                             default target/kora-bin/kora
//     BUNKER_SPONSOR_OWNERS=<owner>,<owner> | any | none     the owners of sponsored registrations
//     BUNKER_SPONSOR_BUDGET=<lamports>                       their total budget
//     WALLET_URL, WALLET_SMOKE_*                             the wallet's smoke suite, see
//                                                            apps/wallet/README.md, "Smoke suite"
//
// `any` gives every owner one sponsored registration, which the service allows only on devnet.
// `none` stops sponsorship on purpose. An unset `BUNKER_SPONSOR_OWNERS` is not `none`: a restart
// refuses to drop the sponsorship of a running service.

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

/// `undefined` when nothing names the owners. Otherwise `{ kind: "none" }`, `{ kind: "any", budget }`
/// or `{ kind: "listed", owners, budget }`.
function sponsorOf(values) {
  const owners = values.BUNKER_SPONSOR_OWNERS?.trim();
  if (owners === undefined || owners === "") return undefined;
  if (owners === "none") return { kind: "none" };

  const budget = values.BUNKER_SPONSOR_BUDGET?.trim();
  if (!budget || !/^\d+$/.test(budget)) {
    throw new Error(
      `BUNKER_SPONSOR_OWNERS is set, so BUNKER_SPONSOR_BUDGET must be lamports. See ${FILE}`
    );
  }

  return owners === "any"
    ? { kind: "any", budget }
    : { kind: "listed", owners: owners.split(",").map((owner) => owner.trim()), budget };
}

export function localConfig() {
  const values = { ...fileValues(), ...process.env };

  return {
    file: FILE,
    koraDir: values.KORA_DIR ?? `${ROOT}target/devnet/kora`,
    koraBin: values.KORA_BIN ?? `${ROOT}target/kora-bin/kora`,
    sponsor: sponsorOf(values),
    smokeEnv: Object.fromEntries(
      Object.entries(values).filter(
        ([name]) => name === "WALLET_URL" || name.startsWith("WALLET_SMOKE_")
      )
    ),
  };
}

/// The service's flags of a sponsorship.
export function sponsorFlags(sponsor) {
  switch (sponsor.kind) {
    case "none":
      return [];
    case "any":
      return ["--bunker-sponsor-any-owner", "--bunker-sponsor-budget", sponsor.budget];
    case "listed":
      return [
        ...sponsor.owners.flatMap((owner) => ["--bunker-sponsor-owner", owner]),
        "--bunker-sponsor-budget",
        sponsor.budget,
      ];
    default:
      throw new Error(`unknown sponsorship ${sponsor.kind}`);
  }
}

/// A sponsorship in words, such as `any owner with 50000000 lamports`.
export function describeSponsor(sponsor) {
  switch (sponsor.kind) {
    case "none":
      return "no owners";
    case "any":
      return `any owner with ${sponsor.budget} lamports`;
    case "listed":
      return `${sponsor.owners.length} ${sponsor.owners.length === 1 ? "owner" : "owners"} with ${sponsor.budget} lamports`;
    default:
      throw new Error(`unknown sponsorship ${sponsor.kind}`);
  }
}
