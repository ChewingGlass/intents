// A software authenticator behind `navigator.credentials`. Its PRF output is an HMAC of the salt
// under a per-credential secret, as an authenticator computes it.

import { vi } from "vitest";

import { utf8 } from "@/devnet/bytes";

export type PrfSupport = "at-create" | "on-get" | "none";

export type AuthenticatorOptions = {
  prf: PrfSupport;
  backupEligible: boolean;
  /// Leaves out `getAuthenticatorData`, as an older browser does.
  withoutAuthenticatorData?: boolean;
  attachment?: "platform" | "cross-platform";
  /// Gives the PRF output as an array of numbers, as the 1Password extension does.
  prfAsNumbers?: boolean;
};

type Passkey = { id: Uint8Array<ArrayBuffer>; secret: Uint8Array<ArrayBuffer> };

function toBuffer(bytes: Uint8Array): ArrayBuffer {
  return Uint8Array.from(bytes).buffer;
}

function viewOf(source: BufferSource): Uint8Array {
  return ArrayBuffer.isView(source)
    ? new Uint8Array(source.buffer, source.byteOffset, source.byteLength)
    : new Uint8Array(source);
}

async function prfOutput(
  secret: Uint8Array<ArrayBuffer>,
  salt: BufferSource
): Promise<ArrayBuffer> {
  const key = await crypto.subtle.importKey(
    "raw",
    secret,
    { name: "HMAC", hash: "SHA-256" },
    false,
    ["sign"]
  );
  const input = Uint8Array.from([...utf8("WebAuthn PRF\0"), ...viewOf(salt)]);

  return crypto.subtle.sign("HMAC", key, input);
}

function sameId(left: Uint8Array, right: BufferSource): boolean {
  const other = viewOf(right);
  return left.length === other.length && left.every((byte, index) => byte === other[index]);
}

export function installFakeAuthenticator(options: AuthenticatorOptions) {
  const passkeys: Passkey[] = [];
  let refusePrfOnGet = false;
  let answerWithOtherId = false;

  const shaped = (output: ArrayBuffer) =>
    options.prfAsNumbers ? [...new Uint8Array(output)] : output;

  const credential = (passkey: Passkey, extensions: object, created: boolean) => ({
    type: "public-key",
    id: "ignored",
    rawId: toBuffer(answerWithOtherId ? crypto.getRandomValues(new Uint8Array(32)) : passkey.id),
    authenticatorAttachment: options.attachment ?? "platform",
    getClientExtensionResults: () => extensions,
    response: options.withoutAuthenticatorData
      ? {}
      : {
          getAuthenticatorData: () => {
            const data = new Uint8Array(37);
            data[32] = created ? (options.backupEligible ? 0x08 | 0x41 : 0x41) : 0x05;
            return data.buffer;
          },
        },
  });

  const create = vi.fn(async (request: CredentialCreationOptions) => {
    const extensions = request.publicKey?.extensions;
    const passkey: Passkey = {
      id: crypto.getRandomValues(new Uint8Array(32)),
      secret: crypto.getRandomValues(new Uint8Array(32)),
    };
    passkeys.push(passkey);

    const salt = extensions?.prf?.eval?.first;
    if (options.prf === "none" || salt === undefined) {
      return credential(passkey, { prf: { enabled: false } }, true);
    }

    const prf =
      options.prf === "at-create"
        ? { enabled: true, results: { first: shaped(await prfOutput(passkey.secret, salt)) } }
        : { enabled: true };
    return credential(passkey, { prf }, true);
  });

  const get = vi.fn(async (request: CredentialRequestOptions) => {
    const wanted = request.publicKey?.allowCredentials?.[0];
    const passkey = passkeys.find((candidate) => wanted && sameId(candidate.id, wanted.id));
    if (passkey === undefined) throw new DOMException("No such passkey.", "NotAllowedError");

    const salt = request.publicKey?.extensions?.prf?.eval?.first;
    if (options.prf === "none" || refusePrfOnGet || salt === undefined) {
      return credential(passkey, {}, false);
    }

    return credential(
      passkey,
      { prf: { results: { first: shaped(await prfOutput(passkey.secret, salt)) } } },
      false
    );
  });

  vi.stubGlobal("navigator", { credentials: { create, get } });
  vi.stubGlobal("location", { hostname: "wallet.test" });

  return {
    create,
    get,
    passkeys,
    /// Gives every passkey a new PRF secret, so the PRF output of a stored salt changes.
    replaceSecrets: () => {
      for (const passkey of passkeys) passkey.secret = crypto.getRandomValues(new Uint8Array(32));
    },
    /// Makes `get` return a credential with no PRF results.
    refusePrfOnGet: () => {
      refusePrfOnGet = true;
    },
    /// Makes `get` answer with a credential id that the vault did not ask for.
    answerWithOtherCredential: () => {
      answerWithOtherId = true;
    },
  };
}
