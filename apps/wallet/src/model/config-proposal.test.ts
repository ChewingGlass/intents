import { BOB } from "@intents/command/test/wallet";
import { describe, expect, it } from "vitest";

import { configProposalWarning } from "@/model/config-proposal";
import { batchMultisig, batchProposal, MEMBER, OPS } from "@/test/batch";

const pair = {
  ...batchMultisig([]),
  members: [MEMBER, BOB, OPS],
  voters: [MEMBER, BOB],
  executors: [MEMBER],
  threshold: 2,
};
const warning = (action: string, inputs: Record<string, unknown>, multisig = pair) =>
  configProposalWarning(`chewing.glass/multisig.${action}`, inputs, multisig);

describe("configProposalWarning", () => {
  it("counts the voters against a new threshold, not the members", () => {
    expect(warning("proposeThreshold", { threshold: "3" })).toContain("only 2 of the members");
    expect(warning("proposeThreshold", { threshold: "0" })).toContain("at least 1 approval");
    expect(warning("proposeThreshold", { threshold: "2" })).toBeNull();
  });

  it("refuses a member twice and permissions that Squads does not know", () => {
    const added = (newMember: string, permissions: string) =>
      warning("proposeAddMember", { newMember, permissions }, { ...pair, members: [MEMBER] });

    expect(added(MEMBER, "7")).toContain("already a member");
    expect(added(BOB, "8")).toContain("go up to 7");
    expect(added(BOB, "0")).toContain("no permission");
    expect(added(BOB, "7")).toBeNull();
    expect(added(BOB, "2")).toBe("The new member can only vote.");
    expect(added(BOB, "5")).toBe("The new member can only propose and execute.");
  });

  it("refuses a removal that leaves too few voters or no executor", () => {
    const removed = (oldMember: string, multisig = pair) =>
      warning("proposeRemoveMember", { oldMember }, multisig);

    expect(removed(BOB)).toContain("leaves 1 of the members");
    expect(removed(MEMBER, { ...pair, threshold: 1 })).toContain("no member that can execute");
    expect(removed(BOB, { ...pair, threshold: 1 })).toBeNull();
    expect(removed(BOB, { ...pair, members: [MEMBER] })).toContain("not a member");
  });

  it("names the open proposals that an executed change closes", () => {
    const open = batchMultisig([
      batchProposal({ index: "4", status: "approved" }),
      batchProposal({ index: "5", status: "approved" }),
      batchProposal({ index: "6", status: "draft" }),
      batchProposal({ index: "7", status: "active" }),
    ]);

    expect(warning("executeConfig", { transactionIndex: "4" }, open)).toContain("yet: #6, #7.");
    expect(warning("executeConfig", { transactionIndex: "4" })).toBeNull();
  });

  it("says nothing about another action", () => {
    expect(warning("approve", { threshold: "9" })).toBeNull();
  });
});
