// The owner's bunker on devnet. The owner's wallet signs texts, and the service's Kora relay sends
// the transaction of each one, so the page holds no key. Opening the bunker creates its account and
// its wallet lookup, which the service reads to find the owner of a vault, and labels the vault
// "my vault" in its own book.

import { fromBase58 } from "@sdp/intents-client/encoding";
import { OWNER_ED25519, signedFormWire } from "@sdp/intents-client/owner-signature";
import type { Bunker, RelayQuote, SignedOpen } from "@sdp/intents-client/service";

import { BUNKER_PROGRAM } from "@/data";
import { utf8 } from "@/devnet/bytes";
import { CLUSTER, service } from "@/devnet/config";
import { fail } from "@/devnet/errors";
import type { Instruction } from "@/devnet/legacy-message";
import { type OwnerSigner, signOwnerTextOfKind } from "@/devnet/owner";
import { REGISTRY } from "@/devnet/registry-labels";
import { sleep } from "@/devnet/rpc";
import { serviceCall } from "@/devnet/service-call";
import { sendFromWallet, transfer } from "@/devnet/transfer";
import { bunkerAddresses, programAddress, reviewOwnerAuthorization } from "@/devnet/verifier";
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

/// Opens and registers the bunker through the relay. Kora pays the rent of both accounts. A bunker
/// that is not open asks for the owner's signature of its open text first.
export async function openThroughRelay(owner: OwnerSigner): Promise<RelayedBunker> {
  const { vault } = await bunkerAddresses(owner.address);
  const asked = await serviceCall(() => service.createBunkerWallet(owner.address, null));
  const created =
    asked.openText === null
      ? asked
      : await signedOpen(owner, vault, asked.openText).then((open) =>
          serviceCall(() => service.createBunkerWallet(owner.address, null, open))
        );
  if (created.wallet.address !== vault)
    fail({ kind: "wallet", reason: "The setup names another vault." });

  return registered(owner.address);
}

/// The owner's signature of the open text that the page renders. The service's text must be the
/// same, so a service cannot have the owner sign another text as an open. The open names the kind
/// that the verifier read from the owner's key account, not the wallet's.
async function signedOpen(owner: OwnerSigner, vault: string, served: string): Promise<SignedOpen> {
  const review = await reviewOwnerAuthorization(
    { kind: "open", owner: owner.address, vault, cluster: CLUSTER },
    served
  );

  return signOwnerTextOfKind(owner, review);
}

/// One transaction that the owner's wallet signs and pays for. It opens and registers the bunker
/// where either is missing, and moves `lamports` into the vault.
export async function openFromWallet(
  owner: OwnerSigner,
  bunker: RelayedBunker,
  lamports: bigint
): Promise<RelayedBunker> {
  const payer = owner.address;
  const opening = bunker.opened
    ? []
    : [await openInstruction(payer, bunker, await ownOpen(owner, bunker))];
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

/// The owner's signature of the open text, for an open that the owner's wallet pays for.
async function ownOpen(owner: OwnerSigner, bunker: Bunker): Promise<SignedOpen> {
  const asked = await serviceCall(() => service.createBunkerWallet(owner.address, owner.address));
  const served =
    asked.openText ?? fail({ kind: "wallet", reason: "The service names no open text." });

  return signedOpen(owner, bunker.vault, served);
}

/// `open` also labels the vault "my vault" in the vault's own book, through the registry.
async function openInstruction(
  payer: string,
  bunker: Bunker,
  open: SignedOpen
): Promise<Instruction> {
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
      {
        address: await ownerKeyAccount(open.ownerKind, bunker.owner),
        signer: false,
        writable: false,
      },
    ],
    data: Uint8Array.from([...(await discriminator("open")), ...openArgs(bunker.owner, open)]),
  };
}

/// The owner's key account, or the bunker program in its place for an Ed25519 owner, which stores
/// no key.
export async function ownerKeyAccount(kind: number, owner: string): Promise<string> {
  return kind === OWNER_ED25519
    ? BUNKER_PROGRAM
    : programAddress(BUNKER_PROGRAM, [utf8("owner-key"), Uint8Array.of(kind), fromBase58(owner)]);
}

/// `OpenArgs`: the owner, its kind, then the envelope, the signature's kind and the signature, each
/// slice after its `u32` length.
export function openArgs(owner: string, open: SignedOpen): Uint8Array {
  const signature = fromBase58(open.signature);

  return Uint8Array.from([
    ...fromBase58(owner),
    open.ownerKind,
    ...lengthPrefixed(signedFormWire(open.signedForm)),
    open.ownerKind,
    ...lengthPrefixed(signature),
  ]);
}

function lengthPrefixed(bytes: Uint8Array): number[] {
  const length = new Uint8Array(4);
  new DataView(length.buffer).setUint32(0, bytes.length, true);

  return [...length, ...bytes];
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
