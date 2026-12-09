// The owner's bunker on devnet. The owner's wallet signs texts, and the service's Kora relay sends
// the transaction of each one, so the page holds no key. Opening the bunker creates its account and
// its wallet lookup, which the service reads to find the owner of a vault, and labels the vault
// "my vault" in its own book.

import { fromBase58 } from "@sdp/intents-client/encoding";
import { OWNER_ED25519 } from "@sdp/intents-client/owner-signature";
import type { Bunker, RelayQuote } from "@sdp/intents-client/service";

import { BUNKER_PROGRAM } from "@/data";
import { utf8 } from "@/devnet/bytes";
import { service } from "@/devnet/config";
import { fail } from "@/devnet/errors";
import type { Instruction } from "@/devnet/legacy-message";
import type { OwnerSigner } from "@/devnet/owner";
import { REGISTRY } from "@/devnet/registry-labels";
import { sleep } from "@/devnet/rpc";
import { serviceCall } from "@/devnet/service-call";
import { sendFromWallet, transfer } from "@/devnet/transfer";
import { bunkerAddresses, programAddress } from "@/devnet/verifier";
import { SYSTEM_PROGRAM } from "@/tokens";

const SLOT_HASHES = "SysvarS1otHashes111111111111111111111111111";
const REGISTRATION_POLL_MS = 500;
const REGISTRATION_ATTEMPTS = 40;

export type RelayedBunker = Bunker & { relay: RelayQuote };

/// The owner's bunker as the service reads it. The service's addresses must equal the ones the page
/// derives, and the service must run the relay that sends every text.
export async function servedBunker(owner: string): Promise<RelayedBunker> {
  const [served, derived] = await Promise.all([
    serviceCall(() => service.bunker(owner)),
    bunkerAddresses(owner),
  ]);

  if (served.bunker !== derived.bunker || served.vault !== derived.vault) {
    fail({
      kind: "wallet",
      reason: "The service names another bunker than the owner's key derives.",
    });
  }

  const { relay } = served;
  if (relay === undefined || relay === null)
    return fail({ kind: "wallet", reason: "The service runs no Kora relay, so no text can run." });

  return { ...served, relay };
}

/// Opens and registers the bunker through the relay. Kora pays the rent of both accounts.
export async function openThroughRelay(owner: string): Promise<RelayedBunker> {
  const { vault } = await bunkerAddresses(owner);
  const created = await serviceCall(() => service.createBunkerWallet(owner, null));
  if (created.wallet.address !== vault)
    fail({ kind: "wallet", reason: "The setup names another vault." });

  return registered(owner);
}

/// One transaction that the owner's wallet signs and pays for. It opens and registers the bunker
/// where either is missing, and moves `lamports` into the vault.
export async function openFromWallet(
  owner: OwnerSigner,
  bunker: RelayedBunker,
  lamports: bigint
): Promise<RelayedBunker> {
  const payer = owner.address;
  const opening = bunker.opened ? [] : [await openInstruction(payer, bunker)];
  const registering = bunker.walletRegistered ? [] : [await registerInstruction(payer, bunker)];
  await sendFromWallet(owner, [
    ...opening,
    ...registering,
    transfer(payer, bunker.vault, lamports),
  ]);

  return registered(bunker.owner);
}

async function registered(owner: string): Promise<RelayedBunker> {
  for (let attempt = 0; attempt < REGISTRATION_ATTEMPTS; attempt++) {
    const bunker = await servedBunker(owner);
    if (bunker.walletRegistered) return bunker;

    await sleep(REGISTRATION_POLL_MS);
  }

  return fail({ kind: "notOnDevnet", reason: "The bunker's registration has not appeared yet." });
}

/// The first 8 bytes of `sha256("global:<name>")`, as Anchor names an instruction.
async function discriminator(name: string): Promise<Uint8Array> {
  const hash = await crypto.subtle.digest("SHA-256", Uint8Array.from(utf8(`global:${name}`)));

  return new Uint8Array(hash).slice(0, 8);
}

/// `open` also labels the vault "my vault" in the vault's own book, through the registry.
async function openInstruction(payer: string, bunker: Bunker): Promise<Instruction> {
  return {
    program: BUNKER_PROGRAM,
    accounts: [
      { address: payer, signer: true, writable: true },
      { address: bunker.bunker, signer: false, writable: true },
      { address: SYSTEM_PROGRAM, signer: false, writable: false },
      { address: SLOT_HASHES, signer: false, writable: false },
      { address: bunker.vault, signer: false, writable: false },
      { address: bunker.book, signer: false, writable: true },
      { address: REGISTRY, signer: false, writable: false },
      // An Ed25519 owner stores no key, so the bunker program stands in for its key account.
      { address: BUNKER_PROGRAM, signer: false, writable: false },
    ],
    data: Uint8Array.from([
      ...(await discriminator("open")),
      ...fromBase58(bunker.owner),
      OWNER_ED25519,
    ]),
  };
}

async function registerInstruction(payer: string, bunker: Bunker): Promise<Instruction> {
  const lookup = await programAddress(BUNKER_PROGRAM, [utf8("wallet"), fromBase58(bunker.vault)]);

  return {
    program: BUNKER_PROGRAM,
    accounts: [
      { address: payer, signer: true, writable: true },
      { address: bunker.bunker, signer: false, writable: false },
      { address: bunker.vault, signer: false, writable: false },
      { address: lookup, signer: false, writable: true },
      { address: SYSTEM_PROGRAM, signer: false, writable: false },
    ],
    data: await discriminator("register_wallet"),
  };
}
