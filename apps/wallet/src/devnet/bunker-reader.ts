import { fromBase64 } from "@sdp/intents-client/encoding";

import { BUNKER_PROGRAM } from "@/data";
import type { AccountReader } from "@/devnet/bunker-discovery";
import { hasBunkerDiscriminator } from "@/devnet/bunker-state";
import { accountInfo } from "@/devnet/rpc";

async function programAccount(address: string): Promise<Uint8Array | null> {
  const account = await accountInfo(address);
  if (account?.owner !== BUNKER_PROGRAM || account.data[1] !== "base64") return null;

  return fromBase64(account.data[0]);
}

/// Reads accounts of the bunker program from devnet.
export const bunkerProgramReader: AccountReader = {
  readKeyAccount: programAccount,
  async readBunker(address) {
    const data = await programAccount(address);

    return data !== null && (await hasBunkerDiscriminator(data)) ? data : null;
  },
};
