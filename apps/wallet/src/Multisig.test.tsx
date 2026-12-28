import { NO_LOOKUPS } from "@intents/command/lookups";
import { short } from "@intents/command/model/addresses";
import { NO_PROBES } from "@intents/command/probes";
import { NO_QUOTES } from "@intents/command/quotes";
import { OFFERED } from "@intents/command/test/definitions";
import { BOB, VAULT } from "@intents/command/test/wallet";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";

import { historyKey } from "@/devnet/queries";
import { MultisigPage } from "@/Multisig";
import { GUARD_ACCOUNT_MIN_BYTES } from "@/model/vault-funding";
import { batchMultisig, batchProposal } from "@/test/batch";
import { testWallet } from "@/test/wallet";
import { SOL } from "@/tokens";

vi.mock("@/devnet/scope", () => ({ SCOPE_MODE_LABEL: {} }));
vi.mock("@/devnet/session-context", () => ({
  useSession: () => ({ owner: { address: VAULT } }),
}));

// biome-ignore lint/security/noSecrets: a public devnet address.
const OPS = "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU";
const SQUADS_SIGNATURE =
  "46VH2fZkJcxaSquadsVaultExecuteSignatureXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX";
const VECTOR_SIGNATURE =
  "4V2TTZ5rEtzuVectorVaultSendSignatureYYYYYYYYYYYYYYYYYYYYYYYYYYYYYYYYYYYYYYYYYY";

describe("the multisig page", () => {
  it("titles the multisig by its book label and names its vault by the book", () => {
    const ops = {
      name: "Ops",
      address: OPS,
      vault: BOB,
      members: [VAULT],
      voters: [VAULT],
      executors: [VAULT],
      threshold: 1,
      timeLockSeconds: 0,
      holdings: [],
      proposals: [],
      firstListedIndex: "1",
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
      quotes: NO_QUOTES,
      lookups: NO_LOOKUPS,
      probes: NO_PROBES,
      recent: [],
    };
    const markup = renderToStaticMarkup(
      <QueryClientProvider client={new QueryClient()}>
        <MultisigPage
          wallet={wallet}
          onLanded={() => undefined}
          onStart={() => undefined}
          multisig={ops}
          commands={{ context, onStart: () => undefined }}
        />
      </QueryClientProvider>
    );

    expect(markup).toMatch(/<h1[^>]*>Ops<\/h1>/);
    expect(markup).toContain("ops vault");
  });

  it("names the vault among the members by its book label, as it names any member", () => {
    const ops = {
      name: "Ops",
      address: OPS,
      vault: OPS,
      members: [VAULT, BOB],
      voters: [VAULT, BOB],
      executors: [VAULT, BOB],
      threshold: 1,
      timeLockSeconds: 0,
      holdings: [],
      proposals: [],
      firstListedIndex: "1",
    };
    const page = (book: { name: string; address: string; kind: string }[]) => {
      const wallet = testWallet({ offered: OFFERED, book, multisigs: [ops] });
      const context = {
        wallet,
        offered: OFFERED,
        scope: { kind: "wallet" as const },
        matches: new Map(),
        fits: new Map(),
        recent: [],
        quotes: NO_QUOTES,
        lookups: NO_LOOKUPS,
        probes: NO_PROBES,
      };

      return renderToStaticMarkup(
        <QueryClientProvider client={new QueryClient()}>
          <MultisigPage
            wallet={wallet}
            onLanded={() => undefined}
            onStart={() => undefined}
            multisig={ops}
            commands={{ context, onStart: () => undefined }}
          />
        </QueryClientProvider>
      );
    };

    const labeled = page([{ name: "my vault", address: VAULT, kind: "wallet" }]);
    expect(labeled).toContain("my vault");
    expect(labeled).not.toMatch(/>You</);

    const unlabeled = page([]);
    expect(unlabeled).not.toMatch(/>You</);
    expect(unlabeled.match(/Not in your contacts/g)).toHaveLength(2);
  });

  it("lists a batch with its progress and a link to its page, and without vote buttons", () => {
    const ops = batchMultisig([batchProposal({}, { reviewed: 3 })]);
    const wallet = testWallet({ offered: OFFERED, multisigs: [ops] });
    const context = {
      wallet,
      offered: OFFERED,
      scope: { kind: "wallet" as const },
      matches: new Map(),
      fits: new Map(),
      quotes: NO_QUOTES,
      lookups: NO_LOOKUPS,
      probes: NO_PROBES,
      recent: [],
    };
    const markup = renderToStaticMarkup(
      <QueryClientProvider client={new QueryClient()}>
        <MultisigPage
          wallet={wallet}
          onLanded={() => undefined}
          onStart={() => undefined}
          multisig={ops}
          commands={{ context, onStart: () => undefined }}
        />
      </QueryClientProvider>
    );

    expect(markup).toContain("A batch of 8 transactions");
    expect(markup).toContain("0 of 1 approvals");
    expect(markup).toContain("Your recorded review covers 3 of 8.");
    expect(markup).toContain(`href="#ms-${ops.address}/batch/7"`);
    expect(markup).not.toContain(">Approve<");
  });

  it("offers a draft's next steps to its creator only, and says who voted", () => {
    const page = (creator: string, size = 2) => {
      const proposal = batchProposal(
        {
          status: "draft",
          approvals: [BOB],
          voting: { kind: "known", rejected: [], cancelled: [], executable: false },
        },
        { creator, size }
      );
      const ops = { ...batchMultisig([proposal]), members: [VAULT, BOB], voters: [BOB] };
      const wallet = testWallet({
        offered: OFFERED,
        multisigs: [ops],
        book: [{ name: "bob", address: BOB, kind: "wallet" }],
      });
      const context = {
        wallet,
        offered: OFFERED,
        scope: { kind: "wallet" as const },
        matches: new Map(),
        fits: new Map(),
        quotes: NO_QUOTES,
        lookups: NO_LOOKUPS,
        probes: NO_PROBES,
        recent: [],
      };

      return renderToStaticMarkup(
        <QueryClientProvider client={new QueryClient()}>
          <MultisigPage
            wallet={wallet}
            onLanded={() => undefined}
            onStart={() => undefined}
            multisig={ops}
            commands={{ context, onStart: () => undefined }}
          />
        </QueryClientProvider>
      );
    };

    const own = page(VAULT);
    expect(own).toContain(">Draft<");
    expect(own).toContain("Add a transaction");
    expect(own).toContain("Open for votes");
    expect(own).toContain("Approved by bob.");
    expect(own).toContain("1 of 1 voting members");
    expect(own).toContain("Cannot vote");
    expect(page(VAULT, 0)).not.toContain("Open for votes");
    expect(page(BOB)).not.toContain("Add a transaction");
  });

  it("says which proposals it does not list, and marks a status that it cannot read", () => {
    const page = (firstListedIndex: string) => {
      const [unread] = batchMultisig([batchProposal({ status: "unknown" })]).proposals;
      if (unread === undefined) throw new Error("the multisig has no proposal");
      const ops = {
        ...batchMultisig([]),
        proposals: [{ ...unread, batch: null }],
        firstListedIndex,
      };
      const wallet = testWallet({ offered: OFFERED, multisigs: [ops] });
      const context = {
        wallet,
        offered: OFFERED,
        scope: { kind: "wallet" as const },
        matches: new Map(),
        fits: new Map(),
        quotes: NO_QUOTES,
        lookups: NO_LOOKUPS,
        probes: NO_PROBES,
        recent: [],
      };

      return renderToStaticMarkup(
        <QueryClientProvider client={new QueryClient()}>
          <MultisigPage
            wallet={wallet}
            onLanded={() => undefined}
            onStart={() => undefined}
            multisig={ops}
            commands={{ context, onStart: () => undefined }}
          />
        </QueryClientProvider>
      );
    };

    expect(page("5")).toMatch(/Proposals before #(<!-- -->)?5(<!-- -->)? are not listed/);
    expect(page("5")).toContain("Unknown status");
    expect(page("5")).not.toContain("of 1 approvals");
    expect(page("1")).not.toContain("are not listed");
  });

  it("names each address of a proposal by the book, in full, with a copy button", () => {
    const proposal = {
      index: "3",
      transaction: VAULT,
      status: "active",
      description: `send 0.001 SOL to ${short(BOB)}`,
      reading: { kind: "described" as const, addresses: [VAULT, BOB] },
      approvals: [],
      voting: { kind: "known" as const, rejected: [], cancelled: [], executable: false },
      batch: null,
    };
    const ops = {
      name: "Ops",
      address: OPS,
      vault: VAULT,
      members: [VAULT],
      voters: [VAULT],
      executors: [VAULT],
      threshold: 1,
      timeLockSeconds: 0,
      holdings: [],
      proposals: [proposal],
      firstListedIndex: "1",
    };
    const wallet = testWallet({
      offered: OFFERED,
      book: [
        { name: "Ops", address: OPS, kind: "multisig" },
        { name: "solflare-main", address: BOB, kind: "wallet" },
      ],
      multisigs: [ops],
    });
    const context = {
      wallet,
      offered: OFFERED,
      scope: { kind: "wallet" as const },
      matches: new Map(),
      fits: new Map(),
      quotes: NO_QUOTES,
      lookups: NO_LOOKUPS,
      probes: NO_PROBES,
      recent: [],
    };
    const markup = renderToStaticMarkup(
      <QueryClientProvider client={new QueryClient()}>
        <MultisigPage
          wallet={wallet}
          onLanded={() => undefined}
          onStart={() => undefined}
          multisig={ops}
          commands={{ context, onStart: () => undefined }}
        />
      </QueryClientProvider>
    );

    expect(markup).toContain("#3 <span>Send 0.001 SOL to </span><span>solflare-main</span>");
    expect(markup).not.toContain(short(BOB));
  });

  it("shows a stale proposal with the builder's reason, and offers no execution of it", () => {
    const proposal = {
      index: "3",
      transaction: VAULT,
      status: "approved",
      description: "a stored transaction that the wallet cannot read",
      reading: {
        kind: "stale" as const,
        reason: "a Squads account has data that the builder cannot read",
      },
      approvals: [VAULT],
      voting: { kind: "known" as const, rejected: [], cancelled: [], executable: true },
      batch: null,
    };
    const ops = {
      name: "Ops",
      address: OPS,
      vault: BOB,
      members: [VAULT],
      voters: [VAULT],
      executors: [VAULT],
      threshold: 1,
      timeLockSeconds: 0,
      holdings: [],
      proposals: [proposal],
      firstListedIndex: "1",
    };
    const wallet = testWallet({ offered: OFFERED, book: [], multisigs: [ops] });
    const context = {
      wallet,
      offered: OFFERED,
      scope: { kind: "wallet" as const },
      matches: new Map(),
      fits: new Map(),
      quotes: NO_QUOTES,
      lookups: NO_LOOKUPS,
      probes: NO_PROBES,
      recent: [],
    };
    const markup = renderToStaticMarkup(
      <QueryClientProvider client={new QueryClient()}>
        <MultisigPage
          wallet={wallet}
          onLanded={() => undefined}
          onStart={() => undefined}
          multisig={ops}
          commands={{ context, onStart: () => undefined }}
        />
      </QueryClientProvider>
    );

    expect(markup).toContain("#3 <span>A stored transaction that the wallet cannot read</span>");
    expect(markup).toContain(
      "It cannot execute, because the wallet cannot read its transaction: a Squads account has data that the builder cannot read."
    );
    expect(markup).toContain("Cannot execute");
    expect(markup).not.toContain("Ready to execute");
  });

  it("shows the activity of the Squads vault, not of the wallet's vault", () => {
    const ops = {
      name: "Ops",
      address: OPS,
      vault: BOB,
      members: [VAULT],
      voters: [VAULT],
      executors: [VAULT],
      threshold: 1,
      timeLockSeconds: 0,
      holdings: [],
      proposals: [],
      firstListedIndex: "1",
    };
    const wallet = testWallet({ offered: OFFERED, book: [], multisigs: [ops] });
    const context = {
      wallet,
      offered: OFFERED,
      scope: { kind: "wallet" as const },
      matches: new Map(),
      fits: new Map(),
      quotes: NO_QUOTES,
      lookups: NO_LOOKUPS,
      probes: NO_PROBES,
      recent: [],
    };
    const page = (history: Record<string, string>) => {
      const client = new QueryClient();
      Object.entries(history).forEach(([address, signature]) => {
        const entry = {
          kind: "other" as const,
          signature,
          slot: "1",
          blockTime: null,
          status: "succeeded" as const,
          lamportsChange: address === BOB ? "10000000" : "-5000",
        };
        client.setQueryData(historyKey(address), {
          pages: [{ transactions: [entry], next: null }],
          pageParams: [null],
        });
      });

      return renderToStaticMarkup(
        <QueryClientProvider client={client}>
          <MultisigPage
            wallet={wallet}
            onLanded={() => undefined}
            onStart={() => undefined}
            multisig={ops}
            commands={{ context, onStart: () => undefined }}
          />
        </QueryClientProvider>
      );
    };

    const listed = page({ [BOB]: SQUADS_SIGNATURE, [VAULT]: VECTOR_SIGNATURE });
    expect(listed).toMatch(/<h2[^>]*>Activity<\/h2>/);
    expect(listed).toContain("Received 0.01 SOL");
    expect(listed).toContain(short(SQUADS_SIGNATURE));
    expect(listed).not.toContain(short(VECTOR_SIGNATURE));

    expect(page({})).toContain("Loading activity");
  });

  it("refuses to execute while the Squads vault holds too little SOL for the check's rent", () => {
    const proposal = {
      index: "2",
      transaction: VAULT,
      status: "approved",
      description: "send 1 BNKR to solflare-main",
      reading: { kind: "described" as const, addresses: [] },
      approvals: [VAULT],
      voting: { kind: "known" as const, rejected: [], cancelled: [], executable: true },
      batch: null,
    };
    const page = (vaultUnits: string) => {
      const ops = {
        name: "Ops",
        address: OPS,
        vault: BOB,
        members: [VAULT],
        voters: [VAULT],
        executors: [VAULT],
        threshold: 1,
        timeLockSeconds: 0,
        holdings: [{ ...SOL, amount: Number(vaultUnits) / 1e9, units: vaultUnits }],
        proposals: [proposal],
        firstListedIndex: "1",
      };
      const wallet = testWallet({ offered: OFFERED, book: [], multisigs: [ops] });
      const context = {
        wallet,
        offered: OFFERED,
        scope: { kind: "wallet" as const },
        matches: new Map(),
        fits: new Map(),
        quotes: NO_QUOTES,
        lookups: NO_LOOKUPS,
        probes: NO_PROBES,
        recent: [],
      };
      const client = new QueryClient();
      client.setQueryData(["rent", GUARD_ACCOUNT_MIN_BYTES], 442_900n);

      return renderToStaticMarkup(
        <QueryClientProvider client={client}>
          <MultisigPage
            wallet={wallet}
            onLanded={() => undefined}
            onStart={() => undefined}
            multisig={ops}
            commands={{ context, onStart: () => undefined }}
          />
        </QueryClientProvider>
      );
    };

    expect(page("0")).toContain(
      "The multisig vault holds 0 SOL. The execution needs at least 0.0004429 SOL"
    );
    expect(page("10000000")).not.toContain("The multisig vault holds");
  });
});
