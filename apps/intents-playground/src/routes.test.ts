import { describe, expect, it } from "vitest";
import { interfaceHash, interfaceOfHash } from "@/routes";

describe("interface routes", () => {
  it("round-trips an interface id through the hash", () => {
    const hash = interfaceHash("chewing.glass/token.transfer");

    expect(hash).toBe("#interface=chewing.glass%2Ftoken.transfer");
    expect(interfaceOfHash(hash)).toBe("chewing.glass/token.transfer");
  });

  it("names no interface for another hash", () => {
    expect(interfaceOfHash("#vectors")).toBeNull();
    expect(interfaceOfHash("#interface=")).toBeNull();
    expect(interfaceOfHash("")).toBeNull();
  });
});
