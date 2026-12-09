import { toBase64 } from "@sdp/intents-client/encoding";
import { ServiceError } from "@sdp/intents-client/service";
import { describe, expect, it } from "vitest";

import { CLUSTER, explorerInspector, explorerLinks, explorerTransaction } from "@/devnet/config";
import { DevnetError, fail, failedTransaction, sendingMessage } from "@/devnet/errors";
import { serviceCall } from "@/devnet/service-call";

/// A v1 transaction holds at most 4096 bytes, which is the largest message that the wallet sends.
const V1_LIMIT = 4096;
/// Vercel, which serves Explorer, refuses a URL longer than 14 KB.
const URL_LIMIT = 14 * 1024;
const SIGNATURE =
  // biome-ignore lint/security/noSecrets: a public devnet transaction signature.
  "5M1TjFwiGE3rrENoP6sY6s9vF58iRanuG4GYSicuA58QQBseLserZp1FxKtwj8c7keKC6MzS3guh4BgEqjh4baJ";

/// Bytes that look random, with a fixed seed, so a base64 `+` and `/` occur as in a real message.
function messageOf(length: number): Uint8Array {
  return Uint8Array.from({ length }, (_, at) => (at * 2654435761 + 97) % 251);
}

/// The message as Explorer's inspector reads it: `params.get`, then `decodeURIComponent`.
function inspectedMessage(href: string): string | null {
  const param = new URL(href).searchParams.get("message");
  return param === null ? null : decodeURIComponent(param);
}

describe("explorerInspector", () => {
  it("names the cluster and the message as Explorer's inspector reads them", () => {
    const message = toBase64(messageOf(300));
    const href = explorerInspector(message);
    const url = new URL(href);

    expect(url.origin + url.pathname).toBe("https://explorer.solana.com/tx/inspector");
    expect(url.searchParams.get("cluster")).toBe(CLUSTER);
    expect(inspectedMessage(href)).toBe(message);
  });

  it("keeps a base64 plus sign, which a query reads as a space when it is not encoded", () => {
    const message = "+/+/AQID";

    expect(inspectedMessage(explorerInspector(message))).toBe(message);
  });

  it("fits a 4 KB v1 message in one URL", () => {
    const message = toBase64(messageOf(V1_LIMIT));
    const href = explorerInspector(message);

    expect(inspectedMessage(href)).toBe(message);
    expect(href.length).toBeLessThan(URL_LIMIT);
  });
});

describe("explorerLinks", () => {
  it("links the inspector of the message and the landed transaction", () => {
    const links = explorerLinks({ message: "AQID", signature: SIGNATURE });

    expect(links.map((link) => link.href)).toEqual([
      explorerInspector("AQID"),
      explorerTransaction(SIGNATURE),
    ]);
  });

  it("links only what the failure names", () => {
    expect(explorerLinks({ message: "AQID", signature: null })).toHaveLength(1);
    expect(explorerLinks({ message: null, signature: SIGNATURE })).toEqual([
      { label: "Open the transaction in Explorer", href: explorerTransaction(SIGNATURE) },
    ]);
    expect(explorerLinks(null)).toEqual([]);
  });
});

describe("failedTransaction", () => {
  it("reads the message that the service simulated from its refusal", async () => {
    const refusal = new ServiceError(422, "plan", "the simulation failed", {
      logs: [],
      message: "AQID",
    });
    const failed = await serviceCall(() => Promise.reject(refusal)).catch((error) => error);

    expect(failedTransaction(failed)).toEqual({ message: "AQID", signature: null });
  });

  it("gives a sent transaction's failure the message that it sent", async () => {
    const landed = sendingMessage("AQID", () =>
      fail({ kind: "transaction", signature: SIGNATURE, reason: "Devnet rejected it." })
    );
    const failed = await landed.catch((error) => error);

    expect(failedTransaction(failed)).toEqual({ message: "AQID", signature: SIGNATURE });
  });

  it("keeps the message that a failure names already", async () => {
    const simulated = sendingMessage("BAUG", () =>
      fail(
        { kind: "service", code: "plan", message: "", findings: [], logs: [], refusal: null },
        "AQID"
      )
    );
    const failed = await simulated.catch((error) => error);

    expect(failedTransaction(failed)?.message).toBe("AQID");
  });

  it("names no transaction for a failure of the page", async () => {
    const refused = sendingMessage("AQID", () => fail({ kind: "wallet", reason: "no key" }));
    const failed = await refused.catch((error) => error);

    expect(failed).toBeInstanceOf(DevnetError);
    expect(failedTransaction(failed)).toBeNull();
    expect(failedTransaction(new Error("plain"))).toBeNull();
  });
});
