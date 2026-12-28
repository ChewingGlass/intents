import type { IntentRequest } from "@intents/command/fill/prepare";
import { OFFERED } from "@intents/command/test/definitions";
import { BOB, USDC_MINT, VAULT } from "@intents/command/test/wallet";
import { describe, expect, it } from "vitest";

import { testWallet } from "@/test/wallet";
import { landedUnnamed, roleText, type UnnamedContext, unnamedOf } from "./unnamed";

// biome-ignore lint/security/noSecrets: a public address.
const STRANGER = "9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM";
// biome-ignore lint/security/noSecrets: a public address of the devnet assets list.
const MSOL = "mSoLzYCxHdYgdzU16g5QSh3i5K3z3KZK7ytfqcJm7So";
// biome-ignore lint/security/noSecrets: a public address of the devnet assets list.
const KAMINO_USDC = "HRwMj8uuoGVWCanKzKvpTWN5ZvXjtjKGxcFbn2qTPKMW";
// biome-ignore lint/security/noSecrets: a public address of the devnet assets list.
const KAMINO_SHARES = "6FY2rwh5wWrtSveAG9t9ANc2YsrChNasVSEpMQubJcXd";
// biome-ignore lint/security/noSecrets: a public address that no list names.
const NEW_MINT = "Gx8nQ4bU2eTj4ZsLnTGLcZ5kAhKLpxv6Ufy6HS4ZQpJq";
const SOL_MINT = "11111111111111111111111111111111";

const context: UnnamedContext = {
  wallet: testWallet({ offered: OFFERED }),
  offered: OFFERED,
  holdings: [],
  naming: "chewing.glass/labels.add",
};

function preview(
  intents: IntentRequest[],
  text: string,
  measuredMints: { output: string; mint: string }[][] = [],
  created: string[] = []
) {
  return {
    planned: {
      intents,
      text: { text, display: [], guarantees: [], keptOutputs: [] },
      preview: { measuredMints },
    },
    newKeys: created.map((address) => ({ address })),
  } as unknown as Parameters<typeof unnamedOf>[0];
}

const send = (to: string) =>
  preview(
    [
      {
        interface: "chewing.glass/token.transfer@^1",
        implementation: "chewing.glass/splToken.transfer@1.0.5",
        inputs: { from: VAULT, to, mint: USDC_MINT, amount: { decimal: "1" } },
      },
    ],
    `transfer 1 ${USDC_MINT} from "my vault" to ${to}`
  );

const rows = (found: ReturnType<typeof unnamedOf>) =>
  found.map((row) => ({
    address: row.address,
    role: roleText(row.role),
    suggestion: row.suggestion,
    bookKind: row.bookKind,
  }));

describe("unnamedOf", () => {
  it("offers a send's unnamed recipient and its token, whose symbol only suggests a name", () => {
    expect(rows(unnamedOf(send(STRANGER), context))).toEqual([
      { address: STRANGER, role: "To", suggestion: "", bookKind: "wallet" },
      { address: USDC_MINT, role: "Token", suggestion: "USDC", bookKind: "mint" },
    ]);
  });

  it("leaves out an address that the book names", () => {
    expect(rows(unnamedOf(send(BOB), context)).map((row) => row.address)).toEqual([USDC_MINT]);
  });

  it("offers a swap's output mint, which only a list names, and never native SOL", () => {
    const swap = preview(
      [
        {
          interface: "chewing.glass/token.swap@^2",
          implementation: "test.swap@1.0.0",
          inputs: { owner: VAULT, sell: SOL_MINT, buy: MSOL, amount: { decimal: "1" } },
        },
      ],
      `swap 1 SOL for ${MSOL}`,
      [[{ output: "received", mint: MSOL }]]
    );

    expect(rows(unnamedOf(swap, context))).toEqual([
      { address: MSOL, role: "Buy token", suggestion: "mSOL", bookKind: "mint" },
    ]);
  });

  it("offers a deposit's vault and the share token that it mints", () => {
    const deposit = (shares: string) =>
      preview(
        [
          {
            interface: "chewing.glass/vault.deposit@^1",
            implementation: "chewing.glass/kamino.lend.vault.deposit@1.3.3",
            inputs: { owner: VAULT, vault: KAMINO_USDC, asset: SOL_MINT, amount: { decimal: "1" } },
          },
        ],
        `deposit 1 SOL into ${KAMINO_USDC} for at least 1 ${shares} ("Kamino Lend shares")`,
        [[{ output: "sharesMinted", mint: shares }]]
      );

    expect(rows(unnamedOf(deposit(KAMINO_SHARES), context))).toEqual([
      { address: KAMINO_USDC, role: "Vault", suggestion: "Kamino Lend USDC", bookKind: "vault" },
      {
        address: KAMINO_SHARES,
        role: "Share token",
        suggestion: "Kamino USDC shares",
        bookKind: "mint",
      },
    ]);
    expect(rows(unnamedOf(deposit(NEW_MINT), context))[1]).toEqual({
      address: NEW_MINT,
      role: "Share token",
      suggestion: "Kamino Lend shares",
      bookKind: "mint",
    });
  });

  it("never offers an account that the text creates", () => {
    const create = preview(
      [
        {
          interface: "chewing.glass/token.create@^1",
          implementation: "chewing.glass/splToken.create@1.0.0",
          inputs: { creator: VAULT, mint: NEW_MINT, name: "Glass", symbol: "GLS" },
        },
      ],
      `create token ${NEW_MINT} named Glass`,
      [],
      [NEW_MINT]
    );

    expect(unnamedOf(create, context)).toEqual([]);
  });

  it("offers nothing on a page that cannot sign a label, or for a plan that names addresses", () => {
    const label = preview(
      [
        {
          interface: "chewing.glass/labels.add@^1",
          implementation: "chewing.glass/intents.labels.add@1.1.5",
          inputs: { owner: VAULT, addresses: [STRANGER], labels: ["Eve"], kinds: ["wallet"] },
        },
      ],
      `label ${STRANGER} as Eve`
    );

    expect(unnamedOf(send(STRANGER), { ...context, naming: null })).toEqual([]);
    expect(unnamedOf(label, context)).toEqual([]);
  });
});

describe("landedUnnamed", () => {
  it("adds a token that the landing added and that has no name", () => {
    const added = { mint: NEW_MINT, symbol: NEW_MINT, name: NEW_MINT, decimals: 6 };
    const found = landedUnnamed(send(BOB), [{ ...added, amount: 1, units: "1000000" }], context);

    expect(rows(found)).toEqual([
      { address: USDC_MINT, role: "Token", suggestion: "USDC", bookKind: "mint" },
      { address: NEW_MINT, role: "New token", suggestion: "", bookKind: "mint" },
    ]);
  });
});
