import { OFFERED } from "@sdp/intents-command/test/definitions";
import { BOB, VAULT } from "@sdp/intents-command/test/wallet";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";

import { MultisigPage } from "@/Multisig";
import { testWallet } from "@/test/wallet";

vi.mock("@/Intent", () => ({ IntentPanel: () => null }));
vi.mock("@/devnet/scope", () => ({ SCOPE_MODE_LABEL: {} }));

// biome-ignore lint/security/noSecrets: a public devnet address.
const OPS = "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU";

describe("the multisig page", () => {
  it("titles the multisig by its book label and names its vault by the book", () => {
    const ops = {
      name: "Ops",
      address: OPS,
      vault: BOB,
      members: [VAULT],
      threshold: 1,
      holdings: [],
      proposals: [],
    };
    const wallet = testWallet({
      offered: OFFERED,
      book: [
        { name: "Ops", address: OPS, kind: "multisig" },
        { name: "ops vault", address: BOB, kind: "wallet" },
      ],
      multisigs: [ops],
    });
    const context = {
      wallet,
      offered: OFFERED,
      scope: { kind: "wallet" as const },
      matches: new Map(),
      fits: new Map(),
      recent: [],
    };
    const markup = renderToStaticMarkup(
      <MultisigPage
        developer={false}
        wallet={wallet}
        onLanded={() => undefined}
        multisig={ops}
        commands={{ context, onStart: () => undefined }}
      />
    );

    expect(markup).toMatch(/<h1[^>]*>Ops<\/h1>/);
    expect(markup).toContain("ops vault");
  });
});
