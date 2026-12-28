// @vitest-environment jsdom

import type { ChainedInput } from "@intents/client/service";
import type { IntentRequest } from "@intents/command/fill/prepare";
import { short } from "@intents/command/model/addresses";
import { IMPLEMENTATION_DOCUMENTS, OFFERED } from "@intents/command/test/definitions";
import { resetService, serviceState } from "@intents/command/test/service";
import { BOB, USDC_MINT } from "@intents/command/test/wallet";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { Planned } from "@/devnet/intent";
import { IntentPanel } from "@/Intent";
import { installDomStubs } from "@/test/dom";
import { testWallet } from "@/test/wallet";

const calls = vi.hoisted(() => ({ planIntents: vi.fn() }));

vi.mock("@/devnet/verifier", () => ({}));
vi.mock("@/devnet/command-service", async () => ({
  commandService: (await import("@intents/command/test/service")).testCommandService,
}));
vi.mock("@/devnet/session-context", () => ({
  useSession: () => ({
    owner: { address: "Owner" },
    wallet: { address: "Vector", vault: "Vault" },
  }),
}));
vi.mock("@/devnet/intent", () => ({
  planIntents: (...input: unknown[]) => calls.planIntents(...input),
  signPlanned: vi.fn(),
  run: vi.fn(),
}));
vi.mock("@/devnet/queries", () => ({
  useDebounced: <T,>(value: T) => value,
  useHistory: () => ({ data: undefined }),
  useRentExemption: () => ({ data: undefined }),
}));

const FROM_SWAP = { intent: 0, output: "received" };
const SWAP = "swap 1 sol for usdc min out 5";
const NO_OTHER = "No other token leaves the vault";

/// The answer of the service: each intent whose amount reads an earlier one reads the swap, at an
/// estimate of 19.97.
function plannedFor(intents: readonly IntentRequest[]): Planned {
  const display = intents.map((intent) => intent.interface);
  const chained = intents.map((intent) =>
    !JSON.stringify(intent.inputs.amount ?? null).includes('"from"')
      ? []
      : [
          {
            input: "amount",
            from: FROM_SWAP,
            measurement: "increase",
            spends: true,
            estimate: { amount: "19970000", mint: USDC_MINT },
          },
        ]
  );

  const guarantees = intents.map((intent) => [`Only ${intent.interface} runs`, NO_OTHER]);

  return {
    intents,
    preview: { chained, measuredMints: [], heldBack: [], implementations: [] },
    text: { text: display.join("\n"), display, guarantees, keptOutputs: [] },
    serviceChosen: { issuedAt: 0, expiresAt: Date.now() / 1000 + 300, relayLamports: null },
  } as unknown as Planned;
}

const box = () => screen.getByRole("combobox", { name: "Command" }) as HTMLTextAreaElement;
const type = (text: string) => fireEvent.change(box(), { target: { value: text } });
const plannedLast = (): readonly IntentRequest[] => calls.planIntents.mock.lastCall?.[0];

beforeEach(() => {
  installDomStubs();
  resetService([
    { id: "test.swap", version: "1.0.0", implements: "chewing.glass/token.swap@^2" },
    // The privacy ring also sends SOL. Without the System transfer, a send of SOL needs no `via`.
    ...IMPLEMENTATION_DOCUMENTS.filter(
      ({ id, implements: name }) => name.includes("token.transfer") && !id.includes("system.")
    ),
  ]);
  calls.planIntents.mockReset();
  calls.planIntents.mockImplementation(async (intents: IntentRequest[]) => plannedFor(intents));
  const [sol] = testWallet().holdings;
  const wallet = testWallet({ offered: OFFERED, holdings: sol === undefined ? [] : [sol] });

  render(
    <QueryClientProvider client={new QueryClient()}>
      <IntentPanel scope={{ kind: "wallet" }} wallet={wallet} onLanded={() => undefined} />
    </QueryClientProvider>
  );
});
afterEach(cleanup);

it("plans a send of what the swap adds in one text with the swap", async () => {
  type(SWAP);
  fireEvent.click(await screen.findByRole("button", { name: "Add a next step" }));

  expect(screen.getByRole("list", { name: "Earlier steps" }).textContent).toContain(SWAP);
  expect(box().value).toBe("");

  type("send received usdc to bob");
  const amounts = await screen.findByRole("list", { name: "Amounts from earlier steps" });

  expect(plannedLast()).toHaveLength(2);
  expect(plannedLast()[1]).toMatchObject({ inputs: { to: BOB, amount: { from: FROM_SWAP } } });
  expect(amounts.textContent).toContain("Step 2 · You spend");
  expect(amounts.textContent).toMatch(/All .* that step 1 adds/);
  expect(amounts.textContent).toMatch(/Estimate, not in the text that you sign: about 19.97/);
});

/// A field without an amount display shows its reference and the raw integer of its estimate.
it("shows a field that a step uses by its reference", async () => {
  calls.planIntents.mockImplementation(async (intents: IntentRequest[]) => {
    const planned = plannedFor(intents);
    const asField = (input: ChainedInput): ChainedInput => ({
      ...input,
      measurement: "field",
      spends: false,
      estimate: { amount: "1234", mint: null },
    });
    const chained = planned.preview.chained.map((inputs) => inputs.map(asField));

    return { ...planned, preview: { ...planned.preview, chained } };
  });
  type(SWAP);
  fireEvent.click(await screen.findByRole("button", { name: "Add a next step" }));
  type("send received usdc to bob");
  const amounts = await screen.findByRole("list", { name: "Amounts from earlier steps" });

  expect(amounts.textContent).toContain("Step 2 · Uses");
  expect(amounts.textContent).toContain("{step 1 received}");
  expect(amounts.textContent).toContain("Estimate, not in the text that you sign: about 1234");
});

it("takes the last step back into the box", async () => {
  type(SWAP);
  fireEvent.click(await screen.findByRole("button", { name: "Add a next step" }));
  fireEvent.click(screen.getByRole("button", { name: "Edit step 1" }));

  expect(box().value).toBe(SWAP);
  expect(screen.queryByRole("list", { name: "Earlier steps" })).toBeNull();
});

const stepItems = () => [
  ...(screen.queryByRole("list", { name: "Earlier steps" })?.querySelectorAll("li") ?? []),
];

/// The words of each step, without the problems that a failed step shows.
const steps = () =>
  stepItems().map((item) =>
    [...item.childNodes]
      .filter((node) => node.nodeName !== "P")
      .map((node) => node.textContent)
      .join("")
  );

const stepProblems = () =>
  stepItems().flatMap((item) => [...item.querySelectorAll("p")].map((line) => line.textContent));

it("offers a next step after a command whose outputs no later step reads", async () => {
  type("send 0.1 sol to bob");

  expect(await screen.findByRole("button", { name: "Add a next step" })).toBeTruthy();
});

it("plans two sends typed with then in one text, as the button does", async () => {
  type("send 0.1 sol to bob then send 0.2 sol to bob");

  await waitFor(() => expect(steps()).toEqual(["Step 1 send 0.1 sol to bob"]));
  expect(box().value).toBe("send 0.2 sol to bob");
  await waitFor(() => expect(plannedLast()).toHaveLength(2));
  expect(plannedLast().map((intent) => intent.inputs.amount)).toEqual([
    { decimal: "0.1" },
    { decimal: "0.2" },
  ]);
  expect(await screen.findByRole("button", { name: "Add a next step" })).toBeTruthy();
});

it("plans three steps typed with then", async () => {
  type("send 0.1 sol to bob then send 0.2 sol to bob then send 0.3 sol to bob");

  await waitFor(() => expect(steps()).toHaveLength(2));
  expect(steps()).toEqual(["Step 1 send 0.1 sol to bob", "Step 2 send 0.2 sol to bob"]);
  expect(box().value).toBe("send 0.3 sol to bob");
  await waitFor(() => expect(plannedLast()).toHaveLength(3));
});

it("lets a typed later step read what an earlier step adds", async () => {
  type(`${SWAP} then send received usdc to bob`);
  const amounts = await screen.findByRole("list", { name: "Amounts from earlier steps" });

  expect(steps()).toEqual([`Step 1 ${SWAP}`]);
  expect(plannedLast()[1]).toMatchObject({ inputs: { to: BOB, amount: { from: FROM_SWAP } } });
  expect(amounts.textContent).toMatch(/All .* that step 1 adds/);
});

it("starts an empty next step after a trailing then", async () => {
  type("send 0.1 sol to bob then");

  await waitFor(() => expect(steps()).toEqual(["Step 1 send 0.1 sol to bob"]));
  expect(box().value).toBe("");
  expect(box().placeholder).toBe("Then what?");
});

it("keeps the earlier steps and names the step that has a problem", async () => {
  type("send 0.1 sol to bob then send 0.2 sol to nobody then send 0.3 sol to bob");

  await waitFor(() =>
    expect(steps()).toEqual(["Step 1 send 0.1 sol to bob", "Step 2 send 0.2 sol to nobody"])
  );
  expect(box().value).toBe("send 0.3 sol to bob");
  await waitFor(() =>
    expect(stepProblems()).toEqual(["Step 2 · to: nobody is not a contact or an address"])
  );
  expect(screen.getByRole("button", { name: "Edit step 2" })).toBeTruthy();
});

it("names the step that makes the plan too large for one text", async () => {
  const refused =
    "the text is 1100 bytes, and the registry returns at most 1024. Plan fewer intents.";
  calls.planIntents.mockImplementation(async (intents: IntentRequest[]) => {
    if (intents.length > 1) throw new Error(refused);

    return plannedFor(intents);
  });
  type("send 0.1 sol to bob then send 0.2 sol to bob");

  const refusal = await screen.findByText(/Plan fewer intents/);
  expect(steps()).toEqual(["Step 1 send 0.1 sol to bob"]);
  expect(refusal.textContent).toMatch(/^Step 2 · the text is 1100 bytes/);
  expect(refusal.textContent).toContain("Step 2 makes this too large to sign at once.");
});

const enforced = (name: string) =>
  [...screen.getByRole("region", { name }).querySelectorAll("li")].map((item) => item.textContent);

const showGuarantees = () => fireEvent.click(screen.getByRole("button", { name: "Show" }));

it("folds the guarantees of a two step plan and counts them", async () => {
  type(`${SWAP} then send received usdc to bob`);
  await screen.findByRole("list", { name: "Amounts from earlier steps" });

  expect(screen.getByText("4 guarantees enforced onchain")).toBeTruthy();
  expect(screen.queryByText(NO_OTHER)).toBeNull();
  expect(screen.queryByRole("region", { name: /^Step 1/ })).toBeNull();
});

it("shows the guarantees of each step under its step", async () => {
  type(`${SWAP} then send received usdc to bob`);
  await screen.findByRole("list", { name: "Amounts from earlier steps" });
  showGuarantees();

  const [swap, send] = plannedLast().map((intent) => intent.interface);
  expect(enforced(`Step 1 · ${SWAP}`)).toEqual([`Only ${swap} runs`, NO_OTHER]);
  expect(enforced("Step 2 · send received usdc to bob")).toEqual([`Only ${send} runs`, NO_OTHER]);
});

/// The label and the bound of each row, without the token's mark.
const giveGet = () =>
  [...screen.getByRole("list", { name: "What the vault gives and gets" }).children].map(
    (row) => /(Step \d · )?You .*/.exec(row.textContent ?? "")?.[0]
  );

it("shows what the plan gives and gets, without what a later step spends whole", async () => {
  type(`${SWAP} then send received usdc to bob`);
  await screen.findByRole("list", { name: "Amounts from earlier steps" });

  expect(giveGet()).toEqual(["Step 1 · You give at most1 SOL"]);
});

it("shows what one step gives and gets without a step", async () => {
  type(SWAP);
  await screen.findByRole("button", { name: "Add a next step" });

  expect(giveGet()).toEqual([
    "You give at most1 SOL",
    `You get at least5 USDC (${short(USDC_MINT)})`,
  ]);
});

it("shows the guarantees of one step without a step", async () => {
  type("send 0.1 sol to bob");
  await screen.findByRole("button", { name: "Add a next step" });

  expect(screen.getByText("2 guarantees enforced onchain")).toBeTruthy();
  expect(screen.queryByText(NO_OTHER)).toBeNull();

  showGuarantees();

  expect(screen.queryByRole("region", { name: /^Step 1/ })).toBeNull();
  expect(screen.getAllByText(NO_OTHER)).toHaveLength(1);

  fireEvent.click(screen.getByRole("button", { name: "Hide" }));

  expect(screen.queryByText(NO_OTHER)).toBeNull();
});

it("shows a mark only for a token that has an image", async () => {
  type(SWAP);
  await screen.findByRole("button", { name: "Add a next step" });

  const [gives, gets] = [
    ...screen.getByRole("list", { name: "What the vault gives and gets" }).children,
  ];
  expect(gives?.querySelectorAll("[aria-hidden]")).toHaveLength(1);
  expect(gets?.querySelectorAll("[aria-hidden]")).toHaveLength(0);
});

it("states the relay fee once and no validity window", async () => {
  calls.planIntents.mockImplementation(async (intents: IntentRequest[]) => {
    const planned = plannedFor(intents);
    const text = `send 0.1 sol to bob\nRelay: 0.000005 SOL to Relayer\nValid: until 07:41:37 UTC`;

    return { ...planned, text: { ...planned.text, text } };
  });
  type("send 0.1 sol to bob");
  await screen.findByRole("button", { name: "Add a next step" });

  const preview = screen.getByRole("region", { name: "Preview" });
  expect(preview.textContent?.match(/Relay fee/g)).toHaveLength(1);
  expect(preview.textContent).not.toMatch(/Valid from|valid until/);
});

/// The test swap reads its quote.
const quoteRead = () => {
  serviceState.implementations = serviceState.implementations.map((implementation) =>
    implementation.id === "test.swap"
      ? { ...implementation, reads: { quote: "test.swap.quote@^1" } }
      : implementation
  );
};

it("plans a first step typed with then once its read answers the minimum", async () => {
  quoteRead();
  serviceState.answers = () => true;
  serviceState.minOut = () => "5000000";
  type("swap 1 sol for usdc then send received usdc to bob");

  await waitFor(() => expect(steps()).toEqual(["Step 1 swap 1 sol for usdc min out 5"]));
  expect(box().value).toBe("send received usdc to bob");
  await waitFor(() => expect(plannedLast()).toHaveLength(2));
});

it("names the first step typed with then whose read fails", async () => {
  quoteRead();
  type("swap 1 sol for usdc then send received usdc to bob");

  expect(await screen.findByText(/^Step 1 · .*read does not answer/)).toBeTruthy();
  expect(steps()).toEqual(["Step 1 swap 1 sol for usdc"]);
  expect(box().value).toBe("send received usdc to bob");
});

describe("a typed then", () => {
  const planning = () => stepItems().map((item) => item.getAttribute("aria-busy"));

  /// A plan that stays pending until the test settles it.
  function held() {
    let resolve = () => {};
    const answered = new Promise<void>((done) => {
      resolve = done;
    });
    calls.planIntents.mockImplementation(async (intents: IntentRequest[]) => {
      await answered;
      return plannedFor(intents);
    });

    return { resolve };
  }

  it("keeps the first command as a step in the same tick, before its plan is back", async () => {
    const plan = held();
    type("send 0.1 sol to bob then ");

    expect(steps()).toEqual(["Step 1 send 0.1 sol to bob"]);
    expect(planning()).toEqual(["true"]);
    expect(box().value).toBe("");

    plan.resolve();

    await waitFor(() => expect(planning()).toEqual(["false"]));
    expect(steps()).toEqual(["Step 1 send 0.1 sol to bob"]);
  });

  it("leaves the text after the keyword in the box", () => {
    held();
    type("send 0.1 sol to bob then send 0.2 sol");

    expect(steps()).toEqual(["Step 1 send 0.1 sol to bob"]);
    expect(box().value).toBe("send 0.2 sol");
  });

  it("offers what a planning step adds, as one that is still planning", async () => {
    held();
    type(`${SWAP} then send r`);

    expect(steps()).toEqual([`Step 1 ${SWAP}`]);
    expect(await screen.findByText("step 1 is still being prepared")).toBeTruthy();
  });

  it("shows the problem of a plan that fails, with its step", async () => {
    calls.planIntents.mockRejectedValue(new Error("the relay is down"));
    type("send 0.1 sol to bob then ");

    await waitFor(() => expect(stepProblems()).toEqual(["Step 1 · the relay is down"]));
    expect(steps()).toEqual(["Step 1 send 0.1 sol to bob"]);
    expect(screen.getByRole("button", { name: "Edit step 1" })).toBeTruthy();
  });

  it("shows the value that a read fills once the read answers", async () => {
    quoteRead();
    serviceState.answers = () => true;
    serviceState.minOut = () => "5000000";
    type("swap 1 sol for usdc then ");

    expect(steps()).toEqual(["Step 1 swap 1 sol for usdc"]);
    await waitFor(() => expect(steps()).toEqual(["Step 1 swap 1 sol for usdc min out 5"]));
    await waitFor(() => expect(planning()).toEqual(["false"]));
  });
});
