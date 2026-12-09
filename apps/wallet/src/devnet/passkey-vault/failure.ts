/// Why a vault call did not finish. A caller shows one message for each kind.
export type VaultFailure =
  | { kind: "unsupported" }
  | { kind: "prf-unsupported" }
  | { kind: "cancelled" }
  | { kind: "authenticator-error"; name: string }
  | { kind: "wrong-passkey" }
  | { kind: "decryption-failed" }
  | { kind: "already-enrolled" }
  | { kind: "not-enrolled" }
  | { kind: "corrupt-record" }
  | { kind: "storage-unavailable" }
  | { kind: "empty-secret" };

/// Whether the provider of a passkey can copy it to other devices of the person.
/// `synced` means the authenticator marked the passkey as eligible for backup.
export type PasskeySync = "synced" | "device-bound" | "unknown";
