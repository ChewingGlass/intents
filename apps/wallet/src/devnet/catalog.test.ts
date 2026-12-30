import { describe, expect, it, vi } from "vitest";

import { readCatalog } from "./catalog";

vi.mock("@/devnet/config", () => ({ service: {} }));
vi.mock("@/devnet/service-call", () => ({
  serviceCall: async () => Promise.reject(new Error("No profile.")),
}));
vi.mock("@/devnet/documents", async () => {
  const { LISTING } = await import("@/test/catalog");

  return {
    registryListing: async () => LISTING,
    implementationDocument: async () => Promise.reject(new Error("Not read.")),
    interfaceDocuments: async () => Promise.reject(new Error("getMultipleAccounts failed: 429")),
  };
});

describe("the scope page's catalog", () => {
  it("fails when the interface documents do not load", async () => {
    await expect(readCatalog()).rejects.toThrow("getMultipleAccounts failed");
  });
});
