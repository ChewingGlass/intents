// Moves every old bunker on devnet to a bunker at a create-key address, with the bunker program's
// temporary `migrate_bunker`, `migrate_vault_tokens` and `close_migrated_bunker`:
//
//     node devnet/migrate-bunkers.mjs --dry-run [--doppler]
//
// `--dry-run` sends nothing. It lists each old bunker, its owner kind, its scope, and what its
// vault holds: SOL, each SPL and Token-2022 account with the reasons that it cannot move, each stake
// account, each authority that the vault holds, and each Squads multisig that has the vault as a
// member. The migration moves only SOL and tokens. The script refuses to run without `--dry-run`
// until the migration instructions deploy.
//
// The RPC comes from `scripts/rpc.mjs`.

import { parseArgs } from "node:util";

// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the RPC client.
import { base58, rpcClient, TOKEN_PROGRAM } from "../e2e/surfnet.mjs";
// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the RPC resolver.
import { redactor, resolveRpc } from "../scripts/rpc.mjs";
import {
  accountsWith,
  BUNKER_PROGRAM,
  BUNKER_V1,
  discriminator,
  OWNER_KINDS,
  oldBunker,
  oldLookup,
  oldVault,
  ownerKeyAddress,
  REGISTRY_PROGRAM,
  WALLET_LOOKUP,
} from "./bunker-accounts.mjs";

const { values: args } = parseArgs({
  options: {
    doppler: { type: "boolean" },
    "dry-run": { type: "boolean" },
  },
});

// biome-ignore lint/security/noSecrets: The value is the Token-2022 program's public address.
const TOKEN_2022 = "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb";
// biome-ignore lint/security/noSecrets: The value is the Squads v4 program's public address.
const SQUADS_V4 = "SQDS4ep65T869zMMBKyuUq6aD6EgTu8psMjkvj52pCf";
const STAKE_PROGRAM = "Stake11111111111111111111111111111111111111";
// biome-ignore lint/security/noSecrets: The value is the upgradeable loader's public address.
const UPGRADEABLE_LOADER = "BPFLoaderUpgradeab1e11111111111111111111111";
/// Where a stake account holds its staker and its withdrawer.
const STAKER_AT = 12;
const WITHDRAWER_AT = 44;
/// A Squads v4 multisig: the config authority, the threshold, then an optional rent collector,
/// the bump, and the members, each a key and a permission mask.
const SQUADS = { configAuthority: 40, threshold: 72, rentCollector: 94 };
const VOTE = 2;
const LAMPORTS_PER_SOL = 1_000_000_000;

if (!args["dry-run"])
  throw new Error("only --dry-run runs: the migration instructions are not deployed yet");

const url = await resolveRpc("devnet");
const redact = redactor(url);
const rpc = rpcClient(url);

/// The reasons that a token account's full balance cannot move to the new vault and close.
function tokenBlockers(account, mint) {
  const extension = (list, name) => list?.find((each) => each.extension === name)?.state;
  const own = account.extensions;
  const mints = mint?.extensions;
  const fee = extension(mints, "transferFeeConfig");
  const feePoints = [fee?.newerTransferFee, fee?.olderTransferFee].map(
    (each) => each?.transferFeeBasisPoints ?? 0
  );
  const hook = extension(mints, "transferHook");

  return [
    account.state === "frozen" && "frozen",
    extension(mints, "nonTransferable") !== undefined && "non-transferable",
    feePoints.some((points) => points > 0) && `transfer fee ${Math.max(...feePoints)} bps`,
    Number(extension(own, "transferFeeAmount")?.withheldAmount ?? 0) > 0 && "withheld fee",
    hook?.programId && `transfer hook ${hook.programId}`,
    extension(mints, "pausableConfig")?.paused && "paused",
    extension(mints, "defaultAccountState")?.accountState === "frozen" && "new accounts frozen",
    extension(own, "cpiGuard")?.lockCpi && "CPI guard",
  ].filter(Boolean);
}

async function mintsOf(addresses) {
  const unique = [...new Set(addresses)];
  const chunks = Array.from({ length: Math.ceil(unique.length / 100) }, (_, index) =>
    unique.slice(index * 100, index * 100 + 100)
  );
  const found = await Promise.all(
    chunks.map((chunk) => rpc("getMultipleAccounts", [chunk, { encoding: "jsonParsed" }]))
  );
  const values = found.flatMap(({ value }) => value);

  return new Map(unique.map((mint, index) => [mint, values[index]?.data?.parsed?.info]));
}

async function tokenAccounts(vault) {
  const lists = await Promise.all(
    [TOKEN_PROGRAM, TOKEN_2022].map(async (programId) => {
      const { value } = await rpc("getTokenAccountsByOwner", [
        vault,
        { programId },
        { encoding: "jsonParsed" },
      ]);
      return value.map(({ pubkey, account }) => ({
        address: pubkey,
        programId,
        ...account.data.parsed.info,
      }));
    })
  );

  return lists.flat();
}

/// The stake accounts whose staker or withdrawer is `vault`. The public RPC limits
/// `getProgramAccounts`, so the two reads run one after the other.
async function stakeAccounts(vault) {
  const read = (offset) =>
    rpc("getProgramAccounts", [
      STAKE_PROGRAM,
      {
        encoding: "base64",
        dataSlice: { offset: 0, length: 0 },
        filters: [{ memcmp: { offset, bytes: vault } }],
      },
    ]);
  const staker = await read(STAKER_AT);
  const withdrawer = await read(WITHDRAWER_AT);
  const found = new Map([...staker, ...withdrawer].map((each) => [each.pubkey, each.account]));
  const has = (list, address) => list.some((each) => each.pubkey === address);

  return [...found].map(([address, account]) => ({
    address,
    lamports: account.lamports,
    roles: [has(staker, address) && "staker", has(withdrawer, address) && "withdrawer"].filter(
      Boolean
    ),
  }));
}

/// The programs whose accounts can name `vault` as an authority that no token move carries to the
/// new vault, and the offset of that authority. The RPC refuses such a read of the token programs,
/// so the mint authorities come from the mints that the vault holds.
const AUTHORITIES = [
  { role: "upgrade authority", program: UPGRADEABLE_LOADER, offset: 13, prefix: [3, 0, 0, 0] },
  {
    role: "registry organization authority",
    program: REGISTRY_PROGRAM,
    offset: 8,
    prefix: discriminator("account:OrganizationV1"),
  },
];

/// The authorities that `vault` holds over each mint of `mints`.
function mintAuthorities(vault, mints) {
  const extension = (mint, name) => mint?.extensions?.find((each) => each.extension === name)?.state;

  return [...mints].flatMap(([address, mint]) =>
    [
      mint?.mintAuthority === vault && "mint authority",
      mint?.freezeAuthority === vault && "freeze authority",
      extension(mint, "tokenMetadata")?.updateAuthority === vault && "metadata update authority",
      extension(mint, "metadataPointer")?.authority === vault && "metadata pointer authority",
    ]
      .filter(Boolean)
      .map((role) => ({ role, address }))
  );
}

/// The authorities that `vault` holds. A read that the RPC refuses is a finding, not a failure.
async function authorities(vault, mints) {
  const held = mintAuthorities(vault, mints);
  for (const { role, program, offset, prefix } of AUTHORITIES) {
    const filters = [
      { memcmp: { offset: 0, bytes: base58(Buffer.from(prefix)) } },
      { memcmp: { offset, bytes: vault } },
    ];
    try {
      const found = await rpc("getProgramAccounts", [
        program,
        { encoding: "base64", dataSlice: { offset: 0, length: 0 }, filters },
      ]);
      held.push(...found.map((each) => ({ role, address: each.pubkey })));
    } catch (error) {
      held.push({ role: `${role} not checked`, address: `${program}: ${error.message}` });
    }
  }

  return held;
}

/// Each Squads v4 multisig: its config authority, its threshold, and its members.
function multisig(address, data) {
  const collector = data[SQUADS.rentCollector] === 1 ? 32 : 0;
  const lengthAt = SQUADS.rentCollector + 1 + collector + 1;
  const count = data.readUInt32LE(lengthAt);
  const members = Array.from({ length: count }, (_, index) => {
    const at = lengthAt + 4 + index * 33;
    return { key: base58(data.subarray(at, at + 32)), permissions: data[at + 32] };
  });

  return {
    address,
    configAuthority: base58(data.subarray(SQUADS.configAuthority, SQUADS.configAuthority + 32)),
    threshold: data.readUInt16LE(SQUADS.threshold),
    members,
  };
}

/// The multisigs in which `vault` is a member or the config authority. A member's vote is needed
/// when the other voters cannot reach the threshold.
function memberships(multisigs, vault) {
  return multisigs
    .map((each) => ({ each, member: each.members.find((member) => member.key === vault) }))
    .filter(({ each, member }) => member !== undefined || each.configAuthority === vault)
    .map(({ each, member }) => {
      const voters = each.members.filter((other) => (other.permissions & VOTE) !== 0).length;
      const votes = member !== undefined && (member.permissions & VOTE) !== 0;
      return {
        address: each.address,
        threshold: each.threshold,
        voters,
        permissions: member?.permissions ?? 0,
        configAuthority: each.configAuthority === vault,
        voteNeeded: votes && voters - 1 < each.threshold,
      };
    });
}

async function inventory(bunker, context) {
  const vault = oldVault(bunker.owner);
  const balance = await rpc("getBalance", [vault]);
  const tokens = await tokenAccounts(vault);
  const stakes = await stakeAccounts(vault);
  const mints = await mintsOf(tokens.map((token) => token.mint));
  const held = await authorities(vault, mints);

  return {
    ...bunker,
    vault,
    lamports: balance.value,
    lookup: context.lookups.has(oldLookup(vault)) ? oldLookup(vault) : undefined,
    ownerKey: context.accounts.has(ownerKeyAddress(bunker.kind, bunker.owner))
      ? ownerKeyAddress(bunker.kind, bunker.owner)
      : undefined,
    tokens: tokens.map((token) => ({
      ...token,
      blockers: tokenBlockers(token, mints.get(token.mint)),
    })),
    stakes,
    authorities: held,
    multisigs: memberships(context.multisigs, vault),
  };
}

function print(entry) {
  const sol = (lamports) => `${lamports / LAMPORTS_PER_SOL} SOL`;
  const migrated = entry.migratedTo ? ` migrated to ${entry.migratedTo}` : "";
  console.log(
    `  ${entry.address} ${OWNER_KINDS[entry.kind] ?? `kind ${entry.kind}`} owner ${base58(entry.owner)}${migrated}`
  );
  console.log(
    `    scope ${entry.mode}, ${entry.entries.length} entries, age ${entry.age} s, lookup ${entry.lookup ?? "none"}, key account ${entry.ownerKey ?? "none"}`
  );
  for (const name of entry.entries) console.log(`      entry ${name}`);
  console.log(`    vault ${entry.vault} ${sol(entry.lamports)}`);
  for (const token of entry.tokens) {
    const program = token.programId === TOKEN_2022 ? "Token-2022" : "SPL";
    const blockers =
      token.blockers.length === 0 ? "moves" : `cannot move: ${token.blockers.join(", ")}`;
    console.log(
      `      ${program} ${token.address} mint ${token.mint} ${token.tokenAmount.uiAmountString}, ${blockers}`
    );
  }
  for (const stake of entry.stakes)
    console.log(
      `      stake ${stake.address} ${sol(stake.lamports)} as ${stake.roles.join(" and ")}`
    );
  for (const each of entry.authorities) console.log(`      ${each.role} of ${each.address}`);
  for (const each of entry.multisigs) {
    const role = each.configAuthority ? "config authority" : `member ${each.permissions}`;
    const vote = each.voteNeeded ? "its vote is needed" : "its vote is not needed";
    console.log(
      `      squads ${each.address} ${role}, threshold ${each.threshold} of ${each.voters} voters, ${vote}`
    );
  }
}

function summary(entries) {
  const count = (test) => entries.filter(test).length;
  const tokens = entries.flatMap((entry) => entry.tokens);
  const blocked = tokens.filter((token) => token.blockers.length > 0);
  const multisigs = entries.flatMap((entry) => entry.multisigs);
  const needed = multisigs.filter((each) => each.voteNeeded);
  const held = entries.flatMap((entry) => entry.authorities);
  const kinds = OWNER_KINDS.map((name, kind) => `${count((entry) => entry.kind === kind)} ${name}`);
  const scoped = count((entry) => entry.entries.length > 0);
  const closed = count((entry) => entry.mode !== "open");

  console.log(
    [
      `${entries.length} old bunkers (${kinds.join(", ")}), ${count((entry) => entry.migratedTo)} migrated`,
      `${scoped} with scope entries, ${closed} not open`,
      `${tokens.length} token accounts, ${blocked.length} that cannot move`,
      `${entries.flatMap((entry) => entry.stakes).length} stake accounts`,
      `${held.length} authorities that the vault holds`,
      `${multisigs.length} multisig memberships, ${needed.length} that need the vault's vote`,
    ].join("\n")
  );
}

try {
  const bunkers = await accountsWith(rpc, BUNKER_PROGRAM, BUNKER_V1);
  const lookups = await accountsWith(rpc, BUNKER_PROGRAM, WALLET_LOOKUP);
  const accounts = await rpc("getProgramAccounts", [
    BUNKER_PROGRAM,
    { encoding: "base64", dataSlice: { offset: 0, length: 0 } },
  ]);
  const squads = await accountsWith(rpc, SQUADS_V4, discriminator("account:Multisig"));
  const old = bunkers.map((bunker) => oldBunker(bunker.address, bunker.data)).filter(Boolean);
  const context = {
    lookups: new Set(lookups.map((lookup) => lookup.address)),
    accounts: new Set(accounts.map((account) => account.pubkey)),
    multisigs: squads.map((each) => multisig(each.address, each.data)),
  };
  const entries = [];
  for (const bunker of old) entries.push(await inventory(bunker, context));

  console.log(
    `${bunkers.length} BunkerV1 accounts, ${old.length} in the old layout, ${context.multisigs.length} Squads multisigs read`
  );
  for (const entry of entries) print(entry);
  summary(entries);
} catch (error) {
  console.error(redact(error.stack ?? `${error}`));
  process.exit(1);
}
