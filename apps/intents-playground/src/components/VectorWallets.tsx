import { DEVNET_CHAIN } from "@sdp/intents-client/browser-wallet";
import { toBase64 } from "@sdp/intents-client/encoding";
import { mountVectorWallets } from "@sdp/intents-client/vector-wallets";
import { useEffect, useRef } from "react";

import { pageRpc, SIGNING_RPC } from "@/rpc";
import { verifier } from "@/verifier";

export function VectorWallets() {
  const panel = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const root = panel.current;
    if (root === null) return;

    let unmount: (() => void) | null = null;
    let active = true;
    verifier()
      .then((loaded) => {
        if (!active) return;

        unmount = mountVectorWallets(root, {
          service: "/api",
          chain: DEVNET_CHAIN,
          review: { verifier: loaded, rpc: SIGNING_RPC },
          send,
        });
      })
      .catch((error: unknown) => {
        root.textContent = String(error);
      });

    return () => {
      active = false;
      unmount?.();
    };
  }, []);

  return (
    <main className="vector-wallets">
      <a href="#registry">Back to registry</a>
      <div ref={panel} />
    </main>
  );
}

async function send(transaction: Uint8Array): Promise<string> {
  const answer = await pageRpc("sendTransaction", [
    toBase64(transaction),
    { encoding: "base64", preflightCommitment: "confirmed" },
  ]);
  const signature: unknown = Reflect.get(Object(answer), "result");
  if (typeof signature !== "string") throw new Error("The RPC refused the transaction.");

  for (let attempt = 0; attempt < 40; attempt++) {
    const reply = await pageRpc("getSignatureStatuses", [
      [signature],
      { searchTransactionHistory: true },
    ]);
    const statuses: unknown = Reflect.get(Object(Reflect.get(Object(reply), "result")), "value");
    const status: unknown = Array.isArray(statuses) ? statuses[0] : null;
    if (typeof status === "object" && status !== null) {
      if (Reflect.get(status, "err") !== null) throw new Error("The Vector transaction failed.");
      const confirmation: unknown = Reflect.get(status, "confirmationStatus");
      if (confirmation === "confirmed" || confirmation === "finalized") return signature;
    }

    await new Promise((resolve) => setTimeout(resolve, 400));
  }

  throw new Error("The RPC did not confirm the transaction.");
}
