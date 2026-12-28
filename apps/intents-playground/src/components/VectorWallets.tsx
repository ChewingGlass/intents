import { DEVNET_CHAIN } from "@intents/client/browser-wallet";
import { RiArrowLeftLine } from "@remixicon/react";
import { Link } from "@solana/ui/link";
import { useEffect, useRef } from "react";
import { readAccount, SIGNING_RPC } from "@/rpc";
import { sendAndConfirm } from "@/vector-send";
import { mountVectorWallets } from "@/vector-wallets";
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
    <main className="mx-auto flex min-h-dvh w-full max-w-(--container-prose) flex-col gap-xl py-(--layout-app-section-y) ps-[max(var(--layout-margin),env(safe-area-inset-left,0px))] pe-[max(var(--layout-margin),env(safe-area-inset-right,0px))] max-md:ps-[max(16px,env(safe-area-inset-left,0px))] max-md:pe-[max(16px,env(safe-area-inset-right,0px))]">
      <Link
        href="#registry"
        variant="standalone"
        className="inline-flex w-fit items-center gap-2xs"
      >
        <RiArrowLeftLine aria-hidden className="size-icon-sm" />
        Back to registry
      </Link>
      <div ref={panel} className="flex min-w-0 flex-col gap-lg" />
    </main>
  );
}
