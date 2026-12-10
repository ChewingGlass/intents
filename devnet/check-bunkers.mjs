// Reports the layout of every bunker account on devnet, and the `bunker` registry organization, and
// fails on a finding:
//
//     node devnet/check-bunkers.mjs [--doppler]
//
// A finding is a `BunkerV2`, a bunker in the layout before create-key addresses, a `BunkerV1` that
// does not parse, an old bunker whose entries permit an admin intent that its mode did not allow,
// a `bunker` organization whose authority is not the bunker program's upgrade authority, or a
// pinned authority in `devnet/organizations/bunker.json` that is not the upgrade authority. The
// migration keeps an old bunker's entries, so such an entry widens what its owner can change. The
// RPC comes from `scripts/rpc.mjs`. The script sends nothing.

// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the RPC client.
import { rpcClient } from "../e2e/surfnet.mjs";
// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the RPC resolver.
import { redactor, resolveRpc } from "../scripts/rpc.mjs";
import {
  accountsWith,
  BUNKER_PROGRAM,
  BUNKER_V1,
  discriminator,
  isCurrentBunker,
  oldBunker,
  organizationFinding,
  pinFinding,
  pinnedAuthority,
  widenedAdminIntents,
} from "./bunker-accounts.mjs";

const BUNKER_V2 = discriminator("account:BunkerV2");
const MIGRATE =
  "node devnet/migrate-bunkers.mjs --doppler --keypair <payer> moves each old bunker. See devnet/README.md.";

const url = await resolveRpc("devnet");
const redact = redactor(url);
const rpc = rpcClient(url);

function bunkerFindings(current) {
  const old = current.map((bunker) => oldBunker(bunker.address, bunker.data)).filter(Boolean);
  const oldAddresses = new Set(old.map((bunker) => bunker.address));
  const invalid = current.filter(
    (bunker) => !oldAddresses.has(bunker.address) && !isCurrentBunker(bunker.address, bunker.data)
  );
  const widened = old
    .map((bunker) => ({ bunker, intents: widenedAdminIntents(bunker) }))
    .filter(({ intents }) => intents.length > 0);

  return [
    ...old.map((bunker) => `old layout ${bunker.address}`),
    ...invalid.map((bunker) => `BunkerV1 that does not parse ${bunker.address}`),
    ...widened.map(
      ({ bunker, intents }) =>
        `${bunker.address} in mode ${bunker.mode} has entries that permit ${intents.join(", ")}`
    ),
  ];
}

try {
  const old = await accountsWith(rpc, BUNKER_PROGRAM, BUNKER_V2);
  const current = await accountsWith(rpc, BUNKER_PROGRAM, BUNKER_V1);
  const organization = [await organizationFinding(rpc), await pinFinding(rpc, pinnedAuthority())];
  const bunkers = [
    ...old.map((bunker) => `BunkerV2 ${bunker.address}`),
    ...bunkerFindings(current),
  ];
  const findings = [...bunkers, ...organization.filter(Boolean)];
  console.log(`${current.length} BunkerV1, ${old.length} BunkerV2`);
  for (const finding of findings) console.log(`  ${finding}`);

  if (bunkers.some((finding) => finding.startsWith("old layout "))) console.log(MIGRATE);
  if (findings.length > 0) throw new Error(`${findings.length} findings`);
} catch (error) {
  console.error(redact(error.stack ?? `${error}`));
  process.exit(1);
}
