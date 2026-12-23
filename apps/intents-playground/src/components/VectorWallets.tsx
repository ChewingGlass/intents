import { DEVNET_CHAIN } from "@intents/client/browser-wallet";
import { mountVectorWallets } from "@intents/client/vector-wallets";
import { useEffect, useRef } from "react";
import { readAccount, SIGNING_RPC } from "@/rpc";
import { sendAndConfirm } from "@/vector-send";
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
      <a className="page-link" href="#registry">
        Back to registry
      </a>
      <div ref={panel} />
    </main>
  );
}
