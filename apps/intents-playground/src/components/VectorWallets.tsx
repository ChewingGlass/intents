import { DEVNET_CHAIN } from "@intents/client/browser-wallet";
import { fromBase64 } from "@intents/client/encoding";
import { mountVectorWallets } from "@intents/client/vector-wallets";
import { useEffect, useRef } from "react";
import { pageRpc, SIGNING_RPC } from "@/rpc";
import { sendAndConfirm } from "@/vector-send";
import { verifier } from "@/verifier";

/// The account bytes from the page's own RPC, or `null` when the account does not exist.
async function readAccount(address: string): Promise<Uint8Array | null> {
  const answer = await pageRpc("getAccountInfo", [
    address,
    { encoding: "base64", commitment: "confirmed" },
  ]);
  const value = nested(answer, "result", "value");
  if (value === null) return null;

  const data = nested(value, "data");
  const encoded = Array.isArray(data) ? data[0] : undefined;
  if (typeof encoded !== "string") throw new Error("The RPC answered an account without data.");

  return fromBase64(encoded);
}

/// The property at `path` of a JSON answer, or `null` when a step is missing or null.
function nested(value: unknown, ...path: string[]): unknown {
  return path.reduce<unknown>(
    (step, key) =>
      typeof step === "object" && step !== null ? (Reflect.get(step, key) ?? null) : null,
    value
  );
}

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
          readAccount,
          send: sendAndConfirm,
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
