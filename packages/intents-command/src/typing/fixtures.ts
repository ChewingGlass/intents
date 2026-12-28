// The fixtures of the typing walks: the world, and one tape of service calls for each walk. The live
// mode reads the world from devnet and records each tape. The CI mode replays them, with no network.

import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type { CommandContext, Scope } from "#/context";
import type { CommandService } from "#/fill/service";
import { NO_LOOKUPS } from "#/lookups";
import { NO_PROBES } from "#/probes";
import { NO_QUOTES } from "#/quotes";
import { type LiveSource, liveOffered, liveService, liveWallet } from "./live";
import { commandServiceOf, recording, replaying, type TapeJson } from "./tape";
import { type World, type WorldJson, worldJson, worldOf } from "./world";

const DIRECTORY = join(fileURLToPath(new URL(".", import.meta.url)), "fixtures");
const WORLD = join(DIRECTORY, "world.json");

export const LIVE = process.env.TYPING_LIVE === "1";
/// The walks that a live run records again over the saved world. Empty records every walk and the world.
const LIVE_WALKS = (process.env.TYPING_LIVE_WALKS ?? "").split(",").filter((name) => name !== "");

// biome-ignore lint/security/noSecrets: the public address of the devnet test vault.
const TEST_VAULT = "GmnjKgLVDNbwmKscwcpmVqiz4otgz9LQxwRhvyvsZdPE";

export const LIVE_SOURCE: LiveSource = {
  service: process.env.TYPING_SERVICE ?? "http://127.0.0.1:8790",
  rpc: process.env.TYPING_RPC ?? "https://api.devnet.solana.com",
  vault: process.env.TYPING_VAULT ?? TEST_VAULT,
  organizations: ["solana.org", "chewing.glass"],
  symbols: { DRB4cEAA8DmnsWRTas8JvR16iZjUTrgTp3tKxSW4Z3C6: "BNKR" },
};

const readJson = (path: string): unknown => JSON.parse(readFileSync(path, "utf8"));

function writeJson(path: string, value: unknown) {
  mkdirSync(DIRECTORY, { recursive: true });
  writeFileSync(path, `${JSON.stringify(value, null, 2)}\n`);
}

/// The world that the walks run against: read live and saved, or read from the saved fixture.
export async function loadWorld(): Promise<World> {
  if (!LIVE || LIVE_WALKS.length > 0) {
    // The fixture is the JSON that `worldJson` wrote.
    return worldOf(readJson(WORLD) as WorldJson);
  }

  const offered = await liveOffered(LIVE_SOURCE);
  const wallet = await liveWallet(LIVE_SOURCE, offered);
  writeJson(WORLD, worldJson(LIVE_SOURCE.service, offered, wallet));
  return { offered, wallet };
}

export interface Tape {
  service: CommandService;
  /// Saves what the live mode recorded. The CI mode saves nothing.
  save: () => void;
}

/// The service of one walk: recorded live into its tape, or replayed from it.
export function tapeOf(name: string): Tape {
  const path = join(DIRECTORY, `${name}.json`);
  if (!LIVE || (LIVE_WALKS.length > 0 && !LIVE_WALKS.includes(name))) {
    // The fixture is the JSON that `recording` wrote.
    const tape = readJson(path) as TapeJson;
    return { service: commandServiceOf(replaying(tape)), save: () => undefined };
  }

  const tape: TapeJson = {};
  return {
    service: commandServiceOf(recording(liveService(LIVE_SOURCE), tape)),
    save: () => writeJson(path, tape),
  };
}

/// A second organization that publishes a send, so walks can type a verb that two organizations
/// share. It has no implementation, so its commands do not plan.
export const OVERLAP_ORGANIZATION = "team.test";

function overlapping(world: World): World["offered"]["definitions"] {
  const transfer = world.offered.definitions.get("solana.org/token.transfer");
  if (transfer === undefined) return world.offered.definitions;

  const theirs = { ...transfer, id: `${OVERLAP_ORGANIZATION}/token.transfer` };
  return new Map([...world.offered.definitions, [theirs.id, theirs]]);
}

/// `organizations` is the enabled organizations, the highest ranked first.
export function contextOf(world: World, scope: Scope, organizations: readonly string[]) {
  const enabled = (id: string) => organizations.includes(id.split("/")[0] ?? "");
  const all = organizations.includes(OVERLAP_ORGANIZATION)
    ? overlapping(world)
    : world.offered.definitions;
  const definitions = new Map([...all].filter(([id]) => enabled(id)));
  const offered = { ...world.offered, definitions, chosen: organizations };
  const context: CommandContext = {
    wallet: { ...world.wallet, offered },
    offered,
    scope,
    matches: new Map(),
    fits: new Map(),
    quotes: NO_QUOTES,
    lookups: NO_LOOKUPS,
    probes: NO_PROBES,
    recent: [],
  };

  return context;
}
