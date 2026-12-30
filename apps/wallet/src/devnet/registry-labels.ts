import { base58, fromBase58, fromBase64 } from "@intents/client/encoding";
import type { LabelEntry } from "@intents/client/service";
import { DEVNET_VECTOR_PROGRAMS } from "@intents/client/vector-create-review";

import { dataView, hash, utf8 } from "@/devnet/bytes";
import { fail } from "@/devnet/errors";
import { accountInfo } from "@/devnet/rpc";
import { programAddress } from "@/devnet/verifier";

export const REGISTRY = DEVNET_VECTOR_PROGRAMS.registry;
/// `LABELS_DISCRIMINATOR` of the spec crate: a book of `LabelsV2`, whose entries are sorted.
const LABELS_V2 = [66, 216, 161, 228, 157, 235, 55, 252];
const HEADER_BYTES = 112;
const KIND_BYTES = 32;
const ENTRY_BYTES = 64;
const decoder = new TextDecoder("utf-8", { fatal: true });

function malformed(): never {
  return fail({ kind: "wallet", reason: "The registry label account is invalid." });
}

export function parseLabels(bytes: Uint8Array, owner: string, nameHash: Uint8Array): LabelEntry[] {
  const kinds = bytes[104];
  if (
    bytes.length < HEADER_BYTES ||
    kinds === undefined ||
    !LABELS_V2.every((byte, index) => byte === bytes[index]) ||
    base58(bytes.subarray(8, 40)) !== owner ||
    base58(bytes.subarray(40, 72)) !== owner ||
    !nameHash.every((byte, index) => byte === bytes[72 + index]) ||
    bytes.subarray(105, 108).some((byte) => byte !== 0)
  )
    return malformed();

  const tailBytes = dataView(bytes).getUint32(108, true);
  const entries = HEADER_BYTES + kinds * KIND_BYTES;
  const count = (bytes.length - entries) / ENTRY_BYTES;
  if (bytes.length !== HEADER_BYTES + tailBytes || !Number.isInteger(count) || count < 0)
    return malformed();

  const kindNames = Array.from({ length: kinds }, (_, index) => {
    const start = HEADER_BYTES + index * KIND_BYTES;
    const length = bytes[start + KIND_BYTES - 1];
    if (length === undefined || length === 0 || length >= KIND_BYTES) return malformed();

    const kind = decoder.decode(bytes.subarray(start, start + length));
    return /^[a-z0-9.]+$/.test(kind) ? kind : malformed();
  });

  return Array.from({ length: count }, (_, index) => {
    const start = entries + index * ENTRY_BYTES;
    const kind = kindNames[bytes[start + 62] ?? -1];
    const length = bytes[start + 63];
    if (kind === undefined || length === undefined || length === 0 || length > 30)
      return malformed();

    const label = decoder.decode(bytes.subarray(start + 32, start + 32 + length));
    if (label.trim() !== label || !/^[ -~]+$/.test(label) || /[|{}]/.test(label))
      return malformed();

    return { address: base58(bytes.subarray(start, start + 32)), label, kind };
  });
}

async function registryLabels(owner: string, name: string): Promise<LabelEntry[]> {
  const nameHash = await hash(utf8(name));
  const address = await programAddress(REGISTRY, [utf8("labels"), fromBase58(owner), nameHash]);
  const account = await accountInfo(address);
  if (account === null) return [];

  if (account.owner !== REGISTRY || account.data[1] !== "base64") return malformed();

  return parseLabels(fromBase64(account.data[0]), owner, nameHash);
}

export async function readBook(vault: string) {
  const labels = await registryLabels(vault, "");
  return labels.map(({ address, label, kind }) => ({ address, name: label, kind }));
}

export async function readLabelList(id: string): Promise<LabelEntry[]> {
  const [organization, name, extra] = id.split("/");
  if (!organization || !name || extra !== undefined) return malformed();

  const owner = await programAddress(REGISTRY, [utf8("org"), await hash(utf8(organization))]);
  return registryLabels(owner, name);
}
