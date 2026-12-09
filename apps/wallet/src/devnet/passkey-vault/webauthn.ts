// The two WebAuthn calls of the vault. Each result is parsed here, so the rest of the vault sees
// typed values and never the browser's credential object.

import type { Bytes } from "@/devnet/bytes";
import type { PasskeySync, VaultFailure } from "@/devnet/passkey-vault/failure";
import { relyingParty } from "@/devnet/passkey-vault/relying-party";
import { field } from "@/devnet/passkey-vault/untrusted";
import { PRF_OUTPUT_LENGTH } from "@/devnet/passkey-vault/wrap";

const ES256 = -7;
const RS256 = -257;
const AUTHENTICATOR_DATA_FLAGS_INDEX = 32;
const AUTHENTICATOR_DATA_MIN_LENGTH = 37;
const BACKUP_ELIGIBLE = 0x08;

export type PrfOutput = Bytes;

export type CreatedPasskey = {
  kind: "created";
  credentialId: Bytes;
  sync: PasskeySync;
  prfEnabled: boolean;
  /// Present only when the authenticator evaluates the PRF while it creates the passkey.
  prfOutput: PrfOutput | null;
};

export type EvaluatedPasskey = {
  kind: "evaluated";
  credentialId: Bytes;
  prfOutput: PrfOutput;
};

function randomBytes(length: number): Bytes {
  return crypto.getRandomValues(new Uint8Array(length));
}

function credentialsContainer(): CredentialsContainer | null {
  const container: CredentialsContainer | undefined =
    typeof navigator === "undefined" ? undefined : navigator.credentials;

  return container !== undefined && typeof crypto.subtle?.deriveKey === "function"
    ? container
    : null;
}

function failureOf(error: unknown): VaultFailure {
  const name = error instanceof Error ? error.name : "UnknownError";
  return name === "NotAllowedError" || name === "AbortError"
    ? { kind: "cancelled" }
    : { kind: "authenticator-error", name };
}

function buffer(value: unknown): Bytes | null {
  return value instanceof ArrayBuffer ? new Uint8Array(value) : null;
}

const isByte = (value: unknown): value is number =>
  typeof value === "number" && Number.isInteger(value) && value >= 0 && value <= 255;

/// The spec gives the PRF output as an ArrayBuffer. The 1Password extension gives an array of numbers.
function prfBytes(value: unknown): Bytes | null {
  if (Array.isArray(value)) return value.every(isByte) ? Uint8Array.from(value) : null;
  if (ArrayBuffer.isView(value))
    return new Uint8Array(value.buffer, value.byteOffset, value.byteLength).slice();

  return buffer(value);
}

function credentialId(credential: unknown): Bytes | null {
  const id = buffer(field(credential, "rawId"));
  return field(credential, "type") === "public-key" && id !== null && id.length > 0
    ? new Uint8Array(id)
    : null;
}

function clientExtensionResults(credential: unknown): unknown {
  const read = field(credential, "getClientExtensionResults");
  return typeof read === "function" ? Reflect.apply(read, credential, []) : undefined;
}

function prfOutput(credential: unknown): PrfOutput | null {
  const first = prfBytes(
    field(field(field(clientExtensionResults(credential), "prf"), "results"), "first")
  );
  return first !== null && first.length === PRF_OUTPUT_LENGTH ? first : null;
}

function syncOf(credential: unknown): PasskeySync {
  const read = field(field(credential, "response"), "getAuthenticatorData");
  const data =
    typeof read === "function"
      ? buffer(Reflect.apply(read, field(credential, "response"), []))
      : null;

  if (data !== null && data.length >= AUTHENTICATOR_DATA_MIN_LENGTH) {
    const flags = data[AUTHENTICATOR_DATA_FLAGS_INDEX] ?? 0;
    return (flags & BACKUP_ELIGIBLE) === 0 ? "device-bound" : "synced";
  }

  return field(credential, "authenticatorAttachment") === "cross-platform"
    ? "device-bound"
    : "unknown";
}

/// Creates a resident passkey that asks for user verification and evaluates the PRF with `salt`.
export async function createPasskey(
  salt: Bytes,
  label: string
): Promise<CreatedPasskey | VaultFailure> {
  const container = credentialsContainer();
  if (container === null) return { kind: "unsupported" };

  try {
    const credential: unknown = await container.create({
      publicKey: {
        rp: relyingParty(),
        user: { id: randomBytes(16), name: label, displayName: label },
        challenge: randomBytes(32),
        pubKeyCredParams: [
          { type: "public-key", alg: ES256 },
          { type: "public-key", alg: RS256 },
        ],
        authenticatorSelection: { residentKey: "required", userVerification: "required" },
        extensions: { prf: { eval: { first: salt } } },
      },
    });

    const id = credentialId(credential);
    if (id === null) return { kind: "cancelled" };

    const output = prfOutput(credential);
    const enabled = field(field(clientExtensionResults(credential), "prf"), "enabled") === true;
    return {
      kind: "created",
      credentialId: id,
      sync: syncOf(credential),
      prfEnabled: enabled || output !== null,
      prfOutput: output,
    };
  } catch (error) {
    return failureOf(error);
  }
}

/// Asks the passkey `credentialId` for the PRF output of `salt`. One call is one prompt.
export async function evaluatePrf(
  credentialIdBytes: Uint8Array,
  salt: Bytes
): Promise<EvaluatedPasskey | VaultFailure> {
  const container = credentialsContainer();
  if (container === null) return { kind: "unsupported" };

  try {
    const credential: unknown = await container.get({
      publicKey: {
        rpId: relyingParty().id,
        challenge: randomBytes(32),
        allowCredentials: [{ type: "public-key", id: Uint8Array.from(credentialIdBytes) }],
        userVerification: "required",
        extensions: { prf: { eval: { first: salt } } },
      },
    });

    const id = credentialId(credential);
    if (id === null) return { kind: "cancelled" };

    const output = prfOutput(credential);
    return output === null
      ? { kind: "prf-unsupported" }
      : { kind: "evaluated", credentialId: id, prfOutput: output };
  } catch (error) {
    return failureOf(error);
  }
}
