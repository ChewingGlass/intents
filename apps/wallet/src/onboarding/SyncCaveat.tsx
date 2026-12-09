import { RiAlertFill, RiInformationFill } from "@remixicon/react";
import { Alert } from "@solana/ui/alert";

import type { PasskeySync } from "@/devnet/passkey-vault/failure";

const CAVEAT = {
  synced: {
    tone: "warning",
    title: "Your passkey syncs to other devices",
    body: "Your passkey provider copies the passkey secret to its cloud. Elliptic curve cryptography protects that copy, and a quantum computer can break it. A passkey on a hardware security key does not sync. Your 24 words stay the only backup that no provider holds.",
  },
  "device-bound": {
    tone: "info",
    title: "Your passkey stays on this device",
    body: "No provider holds a copy of the passkey. If you lose the device, restore the wallet from your 24 words.",
  },
  unknown: {
    tone: "warning",
    title: "This browser did not say whether your passkey syncs",
    body: "Treat it as synced: a passkey provider may hold a copy, protected by elliptic curve cryptography that a quantum computer can break. A passkey on a hardware security key does not sync.",
  },
} as const satisfies Record<PasskeySync, { tone: "info" | "warning"; title: string; body: string }>;

/// What the passkey protects, and what it does not, by where the authenticator keeps it.
export function SyncCaveat({ sync }: { sync: PasskeySync }) {
  const caveat = CAVEAT[sync];

  return (
    <Alert.Root tone={caveat.tone}>
      {caveat.tone === "warning" ? <RiAlertFill aria-hidden /> : <RiInformationFill aria-hidden />}
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <Alert.Title>{caveat.title}</Alert.Title>
        <Alert.Description>{caveat.body}</Alert.Description>
      </div>
    </Alert.Root>
  );
}
