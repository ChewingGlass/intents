// The owner's wallet signs a bunker's text as it is. The page checks the signature before it
// continues, because a wallet that signs other bytes would only fail onchain.

import { type Connected, signMessageChecked } from "@sdp/intents-client/browser-wallet";
import { base58 } from "@sdp/intents-client/encoding";

export async function signOwnerText(owner: Connected, text: string): Promise<string> {
  const signature = await signMessageChecked(
    owner,
    new TextEncoder().encode(text),
    "the text, so the page does not send it"
  );

  return base58(signature);
}
