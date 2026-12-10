// Reports the layout of every bunker account on devnet, and the `bunker` registry organization, and
// fails on a finding:
//
//     node devnet/check-bunkers.mjs [--doppler]
//
// A finding is a `BunkerV1` that does not parse, a `bunker` organization whose authority is not the
// bunker program's upgrade authority, or a pinned authority in `devnet/organizations/bunker.json`
// that is not the upgrade authority. The RPC comes from `scripts/rpc.mjs`. The script sends nothing.

// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the RPC client.
import { rpcClient } from "../e2e/surfnet.mjs";
// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the RPC resolver.
import { redactor, resolveRpc } from "../scripts/rpc.mjs";
import {
  accountsWith,
  BUNKER_PROGRAM,
  BUNKER_V1,
  isBunker,
  organizationFinding,
  pinFinding,
  pinnedAuthority,
} from "./bunker-accounts.mjs";

const url = await resolveRpc("devnet");
const redact = redactor(url);
const rpc = rpcClient(url);

try {
  const bunkers = await accountsWith(rpc, BUNKER_PROGRAM, BUNKER_V1);
  const invalid = bunkers.filter((bunker) => !isBunker(bunker.address, bunker.data));
  const organization = [await organizationFinding(rpc), await pinFinding(rpc, pinnedAuthority())];
  const findings = [
    ...invalid.map((bunker) => `BunkerV1 that does not parse ${bunker.address}`),
    ...organization.filter(Boolean),
  ];
  console.log(`${bunkers.length} BunkerV1`);
  for (const finding of findings) console.log(`  ${finding}`);

  if (findings.length > 0) throw new Error(`${findings.length} findings`);
} catch (error) {
  console.error(redact(error.stack ?? `${error}`));
  process.exit(1);
}
