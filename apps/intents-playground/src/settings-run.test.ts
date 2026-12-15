import { describe, expect, it } from "vitest";
import { lifetimeProblem, PLAYGROUND_SCOPE_ENTRY, settingsRequest } from "@/settings-run";

const bunker = { systemWallet: "system", scope: "scope" };

describe("settings", () => {
  it("accepts a lifetime from 1 to the u32 maximum", () => {
    expect(lifetimeProblem(1)).toBeNull();
    expect(lifetimeProblem(4_294_967_295)).toBeNull();
    expect(lifetimeProblem(0)).not.toBeNull();
    expect(lifetimeProblem(1.5)).not.toBeNull();
    expect(lifetimeProblem(4_294_967_296)).not.toBeNull();
  });

  it("sets the lifetime through the scope of the wallet", () => {
    const request = settingsRequest(bunker, "owner", { kind: "lifetime", seconds: 300 });

    expect(request.payers).toEqual({ fee: "owner" });
    expect(request.intents[0]).toMatchObject({
      interface: "chewing.glass/scope.setMaxMessageAge@^1",
      inputs: { scope: "scope", authority: "system", seconds: "300" },
    });
  });

  it("widens the scope to chewing.glass", () => {
    const request = settingsRequest(bunker, "owner", { kind: "allowPlayground" });

    expect(request.intents[0]).toMatchObject({
      interface: "chewing.glass/scope.widen@^1",
      inputs: { entries: [PLAYGROUND_SCOPE_ENTRY] },
    });
  });
});
