import { describe, expect, it } from "vitest";

import { diffHash, diffOfHash } from "#/registry-links";

describe("the diff route", () => {
  it("round-trips a document and two versions through the hash", () => {
    const route = {
      kind: "implementation" as const,
      id: "solana.org/intents.scope.widen",
      versions: { from: "1.3.0", to: "1.4.0" },
    };
    const hash = diffHash(route);

    expect(hash).toBe("#diff=implementation/solana.org%2Fintents.scope.widen/1.3.0...1.4.0");
    expect(diffOfHash(hash)).toEqual(route);
  });

  it("names no versions when the hash leaves them out", () => {
    expect(diffOfHash("#diff=interface/solana.org%2Fscope.widen")).toEqual({
      kind: "interface",
      id: "solana.org/scope.widen",
      versions: null,
    });
  });

  it("names no diff for another hash or a broken one", () => {
    expect(diffOfHash("#interface=solana.org%2Ftoken.transfer")).toBeNull();
    expect(diffOfHash("#diff=circuit/a%2Fb")).toBeNull();
    expect(diffOfHash("#diff=implementation/")).toBeNull();
    expect(diffOfHash("#diff=implementation/a%2Fb/1.0.0")).toBeNull();
    expect(diffOfHash("#diff=implementation/a%2Fb/1.0.0...x")).toBeNull();
    expect(diffOfHash("#diff=implementation/%E0%A4%A/1.0.0...1.1.0")).toBeNull();
  });
});
