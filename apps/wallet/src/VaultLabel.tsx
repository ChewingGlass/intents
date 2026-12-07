// The vault's label in the owner's own book. Setup labels a vault that it opens, and the page
// header offers the label for a vault that the book does not name.

import type { CommandContext } from "@sdp/intents-command/context";
import { useMutation } from "@tanstack/react-query";
import { useEffect, useState } from "react";

import type { Landed, WalletState } from "@/data";
import { describeUnknown } from "@/devnet/errors";
import { useLane } from "@/devnet/lanes";
import type { Session } from "@/devnet/session";
import { useSession } from "@/devnet/session-context";
import { labelVault, VAULT_LABEL } from "@/devnet/vault-label";

type Naming = { kind: "waiting" } | { kind: "settled" } | { kind: "failed"; failure: string };

/// Whether setup still labels the vault that it opened, and why the label failed.
export function useVaultNaming(session: Session) {
  const [naming, setNaming] = useState<Naming>({ kind: session.opened ? "waiting" : "settled" });
  const settle = (failure: string | null) =>
    setNaming(failure === null ? { kind: "settled" } : { kind: "failed", failure });

  return { naming, settle };
}

/// Signs the label once it mounts, on a lane that it holds until the label lands or fails.
export function VaultNaming(props: {
  context: CommandContext<WalletState>;
  onLanded: (landed: Landed) => void;
  onSettled: (failure: string | null) => void;
}) {
  const session = useSession();
  const lane = useLane();
  const naming = useMutation({
    mutationFn: (taken: number) => labelVault(session, props.context, taken),
    onSuccess: (landed) => {
      props.onLanded(landed);
      props.onSettled(null);
    },
    onError: (error) => props.onSettled(describeUnknown(error)),
  });

  useEffect(() => {
    if (lane !== null && naming.isIdle) naming.mutate(lane);
  }, [lane, naming.isIdle, naming.mutate]);

  return (
    <p className="type-body-xs text-subtle">
      Labeling your vault "{VAULT_LABEL}" in your book. Your wallet asks you to sign the text.
    </p>
  );
}
