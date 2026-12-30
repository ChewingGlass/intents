// The offsets that the page reads from account bytes, pinned to bytes that a program wrote. The scope
// comes from the Rust test of `intents-spec`, the label book from a registry run of the service
// tests, and the Clock from a mainnet dump. A layout that moves fails here, not in front of a person.

import { readFileSync } from "node:fs";
import { base58, fromBase64 } from "@intents/client/encoding";
import { SCOPE_GUARD_PROGRAM } from "@intents/client/vector-create-review";
import { describe, expect, it } from "vitest";

import { unixTimestampOf } from "@/devnet/chain-clock";
import { parseGuardCounter } from "@/devnet/guard-schedule";
import { parseLabels } from "@/devnet/registry-labels";
import { parseScope } from "@/devnet/scope";
import { parseGuardConfig } from "@/devnet/scope-guard";

const root = (path: string) => new URL(`../../../../${path}`, import.meta.url);
const recorded = (path: string): unknown => JSON.parse(readFileSync(root(path), "utf8"));

// biome-ignore lint/security/noSecrets: a public program address.
const REGISTRY = "RegiWVaiNg2hMJQ6HLysgBx8BkYoxJ27apKVw2Kujky";
const address = (byte: number) => base58(new Uint8Array(32).fill(byte));

const bytesOfHex = (path: string): Uint8Array =>
  Uint8Array.from(
    readFileSync(root(path), "utf8")
      .trim()
      .match(/../g)
      ?.map((pair) => Number.parseInt(pair, 16)) ?? []
  );

describe("the registry scope account", () => {
  const bytes = bytesOfHex("fixtures/accounts/registry-scope.hex");

  it("reads the fields that the Rust test wrote", () => {
    const scope = parseScope("scope", { owner: REGISTRY, data: bytes });

    expect(scope).toMatchObject({
      lock: "narrowOnly",
      authority: address(2),
      maximumAge: 300,
      loosenDelayHours: 24,
      follows: address(7),
      guards: [
        { program: address(3), config: address(4) },
        { program: address(5), config: address(6) },
      ],
      minimumVersionAgeSeconds: 86_400n,
      minimumBuilderAgeSlots: 216_000n,
    });
    expect(scope.rules.map(({ rule }) => rule)).toEqual([
      "org:solana.org",
      "interface:chewing.glass/token.transfer@^1",
    ]);
    expect(scope.rules[0]?.limits).toEqual([]);
    expect(scope.rules[1]?.limits).toEqual([
      {
        input: new Uint8Array(32).fill(8),
        value: new Uint8Array(32).fill(9),
        op: 2,
        baseType: 4,
        array: false,
      },
    ]);
    expect(scope.restrictions.map(({ rule }) => rule)).toEqual([
      "interface:chewing.glass/token.transfer@^1",
    ]);
    expect(scope.restrictions[0]?.limits).toEqual(scope.rules[1]?.limits);
  });

  it("refuses an entry of an unknown effect", () => {
    const next = Uint8Array.from(bytes);
    next[536 + 400] = 2;

    expect(() => parseScope("scope", { owner: REGISTRY, data: next })).toThrow(/scope account/);
  });

  it("refuses a layout of another version", () => {
    const next = Uint8Array.from(bytes);
    next[8] = 7;

    expect(() => parseScope("scope", { owner: REGISTRY, data: next })).toThrow(/scope account/);
  });
});

describe("the config account of the scope guard", () => {
  it("reads the caps and the timing count that the Rust test wrote", () => {
    const data = bytesOfHex("fixtures/accounts/scope-guard-config.hex");

    expect(parseGuardConfig({ owner: SCOPE_GUARD_PROGRAM, data })).toEqual({
      unlisted: "refuse",
      timingCount: 1,
      caps: [
        { mint: address(0), windowSeconds: 60, mode: "amount", limit: 5_000_000_000n },
        { mint: address(2), windowSeconds: 3600, mode: "amount", limit: 1_500_000_000n },
        { mint: address(3), windowSeconds: 86_400, mode: "percent", limit: 2500n },
      ],
      timings: [{ interfaceKey: address(4), delaySeconds: 60, cooldownSeconds: 30 }],
    });
  });
});

describe("the counter account of the scope guard", () => {
  it("reads the schedules and the cooldowns that the Rust test wrote", () => {
    const data = bytesOfHex("fixtures/accounts/scope-guard-counter.hex");

    expect(parseGuardCounter({ owner: SCOPE_GUARD_PROGRAM, data })).toEqual({
      capacity: 16,
      slots: [
        { digest: address(5), at: 1000, expiresAt: 2_593_000 },
        { digest: address(6), at: 2000, expiresAt: 2060 },
      ],
      cooldowns: [{ interfaceKey: address(4), at: 1500 }],
    });
  });

  it("refuses a counter of another version", () => {
    const data = bytesOfHex("fixtures/accounts/scope-guard-counter.hex");
    data[28] = 9;

    expect(() => parseGuardCounter({ owner: SCOPE_GUARD_PROGRAM, data })).toThrow(/counter/);
  });
});

describe("a label book of the registry", () => {
  const accounts = recorded(
    "tooling/service/src/services/history/fixtures/vector-squads-execute-accounts.json"
  ) as Record<string, { data: string }>;
  // biome-ignore lint/security/noSecrets: a public account address.
  const bookAddress = "8qo1GAk13rkcAXixC123NwtSAojrqKdwJtYxmnzpvK74";
  const book = fromBase64(accounts[bookAddress]?.data ?? "");

  it("reads the entries that the registry stored", () => {
    const owner = base58(book.subarray(8, 40));
    const labels = parseLabels(book, owner, book.subarray(72, 104));

    expect(labels.map(({ label, kind }) => [label, kind])).toEqual([
      ["Ops multisig", "wallet"],
      ["my vault", "wallet"],
      ["treasury", "wallet"],
      ["Bob", "wallet"],
    ]);
    expect(labels.every(({ address: entry }) => entry.length >= 32)).toBe(true);
  });
});

describe("the Clock sysvar", () => {
  it("reads the unix timestamp of a mainnet dump", () => {
    const dump = recorded("programs/builders/kamino-builder/fixtures/accounts.json") as {
      pubkey: string;
      account: { data: [string, string] };
    }[];
    const clock = fromBase64(
      dump.find(({ pubkey }) => pubkey === "SysvarC1ock11111111111111111111111111111111")?.account
        .data[0] ?? ""
    );

    expect(clock.length).toBe(40);
    expect(unixTimestampOf(clock)).toBe(1_796_699_481);
  });
});
