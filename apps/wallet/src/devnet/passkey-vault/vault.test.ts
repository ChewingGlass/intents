import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { forgetValue, keepValue } from "@/devnet/kept-keys";
import { RECORD_VERSION } from "@/devnet/passkey-vault/record";
import { enroll, erase, forgetVault, unlock, vaultState } from "@/devnet/passkey-vault/vault";
import { open, seal } from "@/devnet/passkey-vault/wrap";
import { type FakeIndexedDb, installFakeIndexedDb } from "@/test/indexed-db";
import { type AuthenticatorOptions, installFakeAuthenticator } from "@/test/passkey";

const NAME = "owner-seed";
const RECORD_NAME = `passkey-vault:${NAME}`;
const SEED = Uint8Array.from({ length: 32 }, (_, index) => index + 1);
const PLATFORM: AuthenticatorOptions = { prf: "at-create", backupEligible: true };

let storage: FakeIndexedDb;

beforeEach(() => {
  storage = installFakeIndexedDb();
});

afterEach(() => {
  vi.unstubAllGlobals();
});

function storedRecord(): Record<string, Uint8Array> {
  const record = storage.records.get(RECORD_NAME);
  if (typeof record !== "object" || record === null) throw new Error("No record is stored.");

  return Object.fromEntries(Object.entries(record));
}

function bytesOf(record: Record<string, Uint8Array>, name: string): Uint8Array {
  const value = record[name];
  if (value === undefined) throw new Error(`The record has no ${name}.`);

  return value;
}

describe("enroll and unlock", () => {
  it("returns the secret that it wrapped", async () => {
    const authenticator = installFakeAuthenticator(PLATFORM);

    const enrolled = await enroll(NAME, SEED);
    expect(enrolled).toMatchObject({ kind: "enrolled", sync: "synced" });

    const unlocked = await unlock(NAME);
    expect(unlocked.kind).toBe("unlocked");
    if (unlocked.kind === "unlocked") expect(Array.from(unlocked.secret)).toEqual(Array.from(SEED));

    expect(authenticator.create).toHaveBeenCalledTimes(1);
    expect(authenticator.get).toHaveBeenCalledTimes(1);
  });

  it("asks for a resident key and user verification under the page's id", async () => {
    const authenticator = installFakeAuthenticator(PLATFORM);
    await enroll(NAME, SEED);
    await unlock(NAME);

    const created = authenticator.create.mock.calls[0]?.[0]?.publicKey;
    expect(created?.rp.id).toBe("wallet.test");
    expect(created?.authenticatorSelection).toMatchObject({
      residentKey: "required",
      userVerification: "required",
    });

    const requested = authenticator.get.mock.calls[0]?.[0]?.publicKey;
    expect(requested?.rpId).toBe("wallet.test");
    expect(requested?.userVerification).toBe("required");
    expect(requested?.allowCredentials).toHaveLength(1);
  });

  it("evaluates the PRF with the stored salt on create and on unlock", async () => {
    const authenticator = installFakeAuthenticator(PLATFORM);
    await enroll(NAME, SEED);
    await unlock(NAME);

    const created =
      authenticator.create.mock.calls[0]?.[0]?.publicKey?.extensions?.prf?.eval?.first;
    const requested = authenticator.get.mock.calls[0]?.[0]?.publicKey?.extensions?.prf?.eval?.first;
    expect(created).toEqual(bytesOf(storedRecord(), "salt"));
    expect(requested).toEqual(created);
  });

  it("stores only the credential id, the salt, the IV and the ciphertext", async () => {
    installFakeAuthenticator(PLATFORM);
    await enroll(NAME, SEED);

    const record = storedRecord();
    expect(Object.keys(record).sort()).toEqual([
      "ciphertext",
      "credentialId",
      "iv",
      "salt",
      "version",
    ]);
    expect(bytesOf(record, "salt")).toHaveLength(32);
    expect(bytesOf(record, "iv")).toHaveLength(12);
    expect(bytesOf(record, "ciphertext")).toHaveLength(SEED.length + 16);
    expect(Array.from(bytesOf(record, "ciphertext"))).not.toEqual(
      expect.arrayContaining(Array.from(SEED))
    );
  });

  it("evaluates the PRF with a second prompt when the authenticator waits for a get", async () => {
    const authenticator = installFakeAuthenticator({ ...PLATFORM, prf: "on-get" });

    expect((await enroll(NAME, SEED)).kind).toBe("enrolled");
    expect(authenticator.get).toHaveBeenCalledTimes(1);
    expect((await unlock(NAME)).kind).toBe("unlocked");
  });

  it("makes a new IV and a new salt for each enrollment", async () => {
    installFakeAuthenticator(PLATFORM);
    await enroll("first", SEED);
    await enroll("second", SEED);

    const first = storage.records.get("passkey-vault:first");
    const second = storage.records.get("passkey-vault:second");
    expect(first).not.toEqual(second);
  });

  it("does not replace an enrolled vault", async () => {
    const authenticator = installFakeAuthenticator(PLATFORM);
    await enroll(NAME, SEED);
    const before = storedRecord();

    expect(await enroll(NAME, new Uint8Array(32).fill(9))).toEqual({ kind: "already-enrolled" });
    expect(authenticator.create).toHaveBeenCalledTimes(1);
    expect(storedRecord()).toEqual(before);
  });

  it("refuses an empty secret", async () => {
    installFakeAuthenticator(PLATFORM);
    expect(await enroll(NAME, new Uint8Array(0))).toEqual({ kind: "empty-secret" });
  });
});

describe("PRF support", () => {
  it("refuses an authenticator that does not support the PRF", async () => {
    installFakeAuthenticator({ ...PLATFORM, prf: "none" });

    expect(await enroll(NAME, SEED)).toEqual({ kind: "prf-unsupported" });
    expect(await vaultState(NAME)).toEqual({ kind: "empty" });
  });

  it("refuses an authenticator that enables the PRF but returns no result", async () => {
    const authenticator = installFakeAuthenticator({ ...PLATFORM, prf: "on-get" });
    authenticator.refusePrfOnGet();

    expect(await enroll(NAME, SEED)).toEqual({ kind: "prf-unsupported" });
    expect(await vaultState(NAME)).toEqual({ kind: "empty" });
  });

  it("reads a PRF output that arrives as an array of numbers", async () => {
    installFakeAuthenticator({ ...PLATFORM, prfAsNumbers: true });

    expect(await enroll(NAME, SEED)).toMatchObject({ kind: "enrolled" });

    const unlocked = await unlock(NAME);
    expect(unlocked.kind).toBe("unlocked");
    if (unlocked.kind === "unlocked") expect(Array.from(unlocked.secret)).toEqual(Array.from(SEED));
  });

  it("reports a missing WebAuthn API", async () => {
    vi.stubGlobal("navigator", {});

    expect(await enroll(NAME, SEED)).toEqual({ kind: "unsupported" });
  });
});

describe("passkey sync", () => {
  it.each([
    ["a passkey that can be backed up", { ...PLATFORM, backupEligible: true }, "synced"],
    ["a passkey that cannot be backed up", { ...PLATFORM, backupEligible: false }, "device-bound"],
    [
      "a security key without authenticator data",
      { ...PLATFORM, withoutAuthenticatorData: true, attachment: "cross-platform" as const },
      "device-bound",
    ],
    [
      "a platform passkey without authenticator data",
      { ...PLATFORM, withoutAuthenticatorData: true },
      "unknown",
    ],
  ])("reports %s", async (_label, options, sync) => {
    installFakeAuthenticator(options);

    expect(await enroll(NAME, SEED)).toMatchObject({ kind: "enrolled", sync });
  });
});

describe("failed unlock", () => {
  let authenticator: ReturnType<typeof installFakeAuthenticator>;

  beforeEach(async () => {
    authenticator = installFakeAuthenticator(PLATFORM);
    await enroll(NAME, SEED);
  });

  it("fails to decrypt with another PRF output", async () => {
    authenticator.replaceSecrets();

    expect(await unlock(NAME)).toEqual({ kind: "decryption-failed" });
  });

  it.each(["ciphertext", "iv", "salt"])(
    "fails to decrypt after a change of the %s",
    async (name) => {
      const record = storedRecord();
      const changed = Uint8Array.from(bytesOf(record, name));
      changed[0] = (changed[0] ?? 0) ^ 1;
      storage.records.set(RECORD_NAME, { ...record, [name]: changed });

      expect(await unlock(NAME)).toEqual({ kind: "decryption-failed" });
    }
  );

  it("fails to decrypt when the associated data names another credential", async () => {
    const prfOutput = new Uint8Array(32).fill(7);
    const sealed = await seal(prfOutput, Uint8Array.of(1, 2, 3), SEED);

    expect(await open(prfOutput, Uint8Array.of(1, 2, 3), sealed)).not.toBeNull();
    expect(await open(prfOutput, Uint8Array.of(1, 2, 4), sealed)).toBeNull();
  });

  it("refuses a credential id other than the stored one", async () => {
    authenticator.answerWithOtherCredential();

    expect(await unlock(NAME)).toEqual({ kind: "wrong-passkey" });
  });

  it("reports a cancelled prompt", async () => {
    authenticator.get.mockRejectedValueOnce(new DOMException("Dismissed.", "NotAllowedError"));

    expect(await unlock(NAME)).toEqual({ kind: "cancelled" });
  });

  it("names any other authenticator error", async () => {
    authenticator.get.mockRejectedValueOnce(new DOMException("Wrong id.", "SecurityError"));

    expect(await unlock(NAME)).toEqual({ kind: "authenticator-error", name: "SecurityError" });
  });
});

describe("stored state", () => {
  it("reports an empty vault", async () => {
    installFakeAuthenticator(PLATFORM);

    expect(await vaultState(NAME)).toEqual({ kind: "empty" });
    expect(await unlock(NAME)).toEqual({ kind: "not-enrolled" });
  });

  it.each([
    ["a string", "text"],
    ["a record of an unknown version", { version: RECORD_VERSION + 1 }],
    [
      "a record with a short IV",
      {
        version: RECORD_VERSION,
        credentialId: new Uint8Array(32),
        salt: new Uint8Array(32),
        iv: new Uint8Array(8),
        ciphertext: new Uint8Array(48),
      },
    ],
  ])("reports %s as corrupt, and forgetVault removes it", async (_label, value) => {
    const authenticator = installFakeAuthenticator(PLATFORM);
    expect(await keepValue(RECORD_NAME, value)).toBe("kept");

    expect(await vaultState(NAME)).toEqual({ kind: "corrupt" });
    expect(await unlock(NAME)).toEqual({ kind: "corrupt-record" });
    expect(await enroll(NAME, SEED)).toEqual({ kind: "corrupt-record" });
    expect(authenticator.create).not.toHaveBeenCalled();

    expect(await forgetVault(NAME)).toBe(true);
    expect(await vaultState(NAME)).toEqual({ kind: "empty" });
  });

  it("reports unavailable storage", async () => {
    installFakeAuthenticator(PLATFORM);
    storage.failOpening = true;

    expect(await vaultState(NAME)).toEqual({ kind: "unavailable" });
    expect(await enroll(NAME, SEED)).toEqual({ kind: "storage-unavailable" });
    expect(await unlock(NAME)).toEqual({ kind: "storage-unavailable" });
  });

  it("keeps a value only once", async () => {
    expect(await keepValue("once", 1)).toBe("kept");
    expect(await keepValue("once", 2)).toBe("exists");
    expect(storage.records.get("once")).toBe(1);

    expect(await forgetValue("once")).toBe(true);
    expect(storage.records.has("once")).toBe(false);
  });
});

describe("erase", () => {
  it("zeroes the bytes", () => {
    const secret = Uint8Array.of(1, 2, 3);
    erase(secret);

    expect(Array.from(secret)).toEqual([0, 0, 0]);
  });
});
