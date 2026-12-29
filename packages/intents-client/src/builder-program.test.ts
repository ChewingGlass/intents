import { describe, expect, it } from "vitest";

import { BuilderProgramSchema, commitLink, repositoryLink } from "#/builder-program";

describe("the facts of a builder program", () => {
  it("parse each verified-build status, and refuse a status in between", () => {
    const facts = (verifiedBuild: unknown) =>
      BuilderProgramSchema.safeParse({ program: "P", deployment: null, verifiedBuild }).success;

    expect(facts({ status: "unverified" })).toBe(true);
    expect(facts({ status: "notChecked", reason: "the verification service did not answer" })).toBe(
      true
    );
    expect(
      facts({
        status: "verified",
        repository: "https://github.com/a/b",
        commit: null,
        verifiedHash: "h",
      })
    ).toBe(true);
    expect(facts({ status: "verified", repository: "https://github.com/a/b" })).toBe(false);
    expect(facts({ status: "pending" })).toBe(false);
  });

  it("link only an https repository", () => {
    expect(repositoryLink("https://github.com/Ellipsis-Labs/phoenix-v1")).toBe(
      "https://github.com/Ellipsis-Labs/phoenix-v1"
    );
    expect(repositoryLink("http://github.com/a/b")).toBeNull();
    expect(repositoryLink("javascript:alert(1)")).toBeNull();
    expect(repositoryLink("git@github.com:a/b.git")).toBeNull();
    expect(repositoryLink("https://")).toBeNull();
  });

  it("link a commit of a GitHub repository only", () => {
    expect(commitLink("https://github.com/acme/builder.git", "8527ca1b")).toBe(
      "https://github.com/acme/builder/commit/8527ca1b"
    );
    expect(commitLink("https://github.com/acme/builder", "None")).toBeNull();
    expect(commitLink("https://gitlab.com/acme/builder", "8527ca1b")).toBeNull();
    expect(commitLink("http://github.com/acme/builder", "8527ca1b")).toBeNull();
  });
});
