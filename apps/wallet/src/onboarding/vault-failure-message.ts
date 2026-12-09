import type { VaultFailure } from "@/devnet/passkey-vault/failure";

function assertNever(value: never): never {
  throw new Error(`unhandled vault failure ${JSON.stringify(value)}`);
}

/// One message for each way that the passkey vault does not finish.
export function vaultFailureMessage(failure: VaultFailure): string {
  switch (failure.kind) {
    case "unsupported":
      return "This browser cannot create passkeys.";
    case "prf-unsupported":
      return "This passkey provider cannot protect a key, because it does not support the PRF extension. Use 1Password, a passkey on your phone, or a security key.";
    case "cancelled":
      return "The passkey prompt was cancelled. Nothing was saved.";
    case "authenticator-error":
      return `The authenticator refused the request (${failure.name}).`;
    case "wrong-passkey":
      return "The passkey that answered is not the passkey of this wallet.";
    case "decryption-failed":
      return "The passkey did not unlock the stored key.";
    case "already-enrolled":
      return "This browser already holds a key. Go back to the wallets and choose Post-quantum key under Connect wallet.";
    case "not-enrolled":
      return "This browser holds no key.";
    case "corrupt-record":
      return "The stored key is damaged.";
    case "storage-unavailable":
      return "This browser blocks the storage that the key needs.";
    case "empty-secret":
      return "The key is empty.";
    default:
      return assertNever(failure);
  }
}
