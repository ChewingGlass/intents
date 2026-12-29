// @vitest-environment jsdom

import type { StepBuilder, VerifiedBuild } from "@intents/client/service-types";
import { beforeEach, describe, expect, it } from "vitest";

import { rememberSigned, versionNotices } from "@/model/version-notices";

const SWAP = "chewing.glass/orca.whirlpools.swap";

function builder(deploySlot: number, verifiedBuild: VerifiedBuild): StepBuilder {
  return {
    implementation: `${SWAP}@2.2.0`,
    builder: {
      program: "Builder",
      deployment: {
        programData: "ProgramData",
        deploySlot,
        upgrade: { kind: "upgradeable", authority: "Authority" },
        executableHash: "ab".repeat(32),
      },
      verifiedBuild,
    },
  };
}

const NOT_CHECKED: VerifiedBuild = { status: "notChecked", reason: "the service did not answer" };

const notices = (implementations: string[], builders: StepBuilder[]) =>
  versionNotices({ heldBack: [], implementations, builders });

beforeEach(() => localStorage.clear());

describe("the version notices", () => {
  it("link a changed version to the registry's diff of the two versions", () => {
    rememberSigned({ implementations: [`${SWAP}@2.1.0`], builders: [] });

    expect(notices([`${SWAP}@2.2.0`], [])).toEqual([
      {
        text: `${SWAP} changed from 2.1.0 to 2.2.0 since you last signed it.`,
        link: {
          href: `http://localhost:5181/#diff=implementation/chewing.glass%2Forca.whirlpools.swap/2.1.0...2.2.0`,
          label: "View changes",
        },
      },
    ]);
  });

  it("name a redeployed builder, and say nothing of the first use", () => {
    expect(notices([], [builder(100, NOT_CHECKED)])).toEqual([]);

    rememberSigned({ implementations: [], builders: [builder(100, NOT_CHECKED)] });
    expect(notices([], [builder(100, NOT_CHECKED)])).toEqual([]);
    expect(notices([], [builder(200, NOT_CHECKED)])).toEqual([
      {
        text: `The builder program of ${SWAP} was redeployed since you last signed it.`,
        link: null,
      },
    ]);
  });

  it("say nothing of a builder's verified-build status", () => {
    expect(notices([], [builder(1, { status: "unverified" })])).toEqual([]);
    expect(notices([], [builder(1, NOT_CHECKED)])).toEqual([]);
  });
});
