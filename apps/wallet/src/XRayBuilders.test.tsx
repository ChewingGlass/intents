// @vitest-environment jsdom

import { SOURCE_VERIFIED_TEXT } from "@intents/client/builder-program";
import type { StepBuilder, VerifiedBuild } from "@intents/client/service-types";
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { XRayBuilders } from "@/XRayBuilders";

const stepBuilder = (verifiedBuild: VerifiedBuild): StepBuilder => ({
  implementation: "chewing.glass/orca.whirlpools.swap@2.2.0",
  builder: {
    program: "Builder",
    deployment: null,
    verifiedBuild,
  },
});

afterEach(cleanup);

describe("the builders of the X-ray", () => {
  it("link a verified build's repository and commit", () => {
    render(
      <XRayBuilders
        builders={[
          stepBuilder({
            status: "verified",
            repository: "https://github.com/acme/builder",
            commit: "8527ca1b",
            verifiedHash: "ab".repeat(32),
          }),
        ]}
      />
    );

    const badge = screen.getByRole("link", { name: "Source verified" });

    expect(badge.getAttribute("href")).toBe("https://github.com/acme/builder/tree/8527ca1b");
    expect(badge.getAttribute("rel")).toBe("noopener noreferrer");
    expect(badge.getAttribute("target")).toBe("_blank");
    expect(badge.getAttribute("title")).toBe(SOURCE_VERIFIED_TEXT);
    expect(screen.getByText("https://github.com/acme/builder at 8527ca1b")).toBeTruthy();
  });

  it("show a repository that is not https as text", () => {
    render(
      <XRayBuilders
        builders={[
          stepBuilder({
            status: "verified",
            repository: "http://example.com/builder",
            commit: null,
            verifiedHash: "ab".repeat(32),
          }),
        ]}
      />
    );

    expect(screen.getByText("Source verified")).toBeTruthy();
    expect(screen.getByText("http://example.com/builder")).toBeTruthy();
    expect(screen.queryByRole("link")).toBeNull();
  });

  it("show no badge for a build that is not verified", () => {
    render(<XRayBuilders builders={[stepBuilder({ status: "unverified" })]} />);

    expect(screen.queryByText("Source verified")).toBeNull();
    expect(screen.getByText("No verified build")).toBeTruthy();
  });
});
