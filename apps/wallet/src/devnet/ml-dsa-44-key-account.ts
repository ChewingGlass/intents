import { fromBase64 } from "@sdp/intents-client/encoding";
import { OWNER_ML_DSA_44 } from "@sdp/owner-keys/signers/ml-dsa-44";

import { BUNKER_PROGRAM } from "@/data";
import { ownerKeyAccount } from "@/devnet/bunker";
import { accountInfo } from "@/devnet/rpc";

/// The header, the 1,312-byte public key and its 20,544-byte prepared form. The list of the key's
/// bunkers follows, so an account with a bunker is longer.
const ML_DSA_44_KEY_FIXED_LEN = 21_864;

/// Whether the bunker program holds the complete ML-DSA-44 key of `owner`. A shorter account is a
/// registration that has not finished.
export async function mlDsa44KeyRegistered(owner: string): Promise<boolean> {
  const account = await accountInfo(await ownerKeyAccount(OWNER_ML_DSA_44, owner));

  return (
    account !== null &&
    account.owner === BUNKER_PROGRAM &&
    fromBase64(account.data[0]).length >= ML_DSA_44_KEY_FIXED_LEN
  );
}
