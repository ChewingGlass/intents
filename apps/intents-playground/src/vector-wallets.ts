import {
  type Connected,
  connect,
  signedTransaction,
  signMessage,
  signTransaction,
  watchWallets,
} from "@intents/client/browser-wallet";
import { fromBase64, isAddress, toBase64 } from "@intents/client/encoding";
import { vectorEnvelope } from "@intents/client/owner-signature";
import type { ReadAccount } from "@intents/client/page-account";
import { ServiceError } from "@intents/client/service";
import type { Created, Prepared, ScopeSetupMessages } from "@intents/client/service-types";
import {
  type ConfirmedWallet,
  discoverConfirmedWallets,
  MIGRATED_WALLET_WARNING,
  recordedWallets,
  recordWallet,
  startsAutomatically,
} from "@intents/client/vector-confirmed-wallet";
import {
  type ExpectedInstruction,
  type FollowedScope,
  reviewVectorCreate,
  scopeGuardsOf,
  vectorProgramsOf,
} from "@intents/client/vector-create-review";
import { followSetup } from "@intents/client/vector-follow-setup";
import {
  createVectorWallet,
  prepareVectorIntent,
  setupVectorWallet,
  submitVectorIntent,
} from "@intents/client/vector-routes";
import { guardCapOf, reviewScopeSetup } from "@intents/client/vector-setup-review";
import { reviewVectorSubmit } from "@intents/client/vector-submit-review";
import type { SigningRpc, Verifier } from "@intents/verifier";

/// The verifier and the signer's own RPC that review each text before the owner signs it.
export interface VectorTextReview {
  verifier: Verifier;
  rpc: SigningRpc;
}

export interface VectorPage {
  service: string;
  chain: string;
  /// A page without a review cannot confirm a wallet or sign a text.
  review?: VectorTextReview;
  /// The page confirms a wallet, and reads the guards of a followed scope, from these accounts.
  readAccount: ReadAccount;
  send(transaction: Uint8Array): Promise<string>;
}

/// A preview whose text the page reviewed, with the instructions that can run before its `Verify`.
type ReviewedPreview = Prepared & { setup: ExpectedInstruction[] };
type Opened = Created | ScopeSetupMessages;

const SOL = "11111111111111111111111111111111";

/// The texts that the page reviews. `follow` joins the shared scope that the scope field names.
type Action = "send" | "label" | "follow";

export function mountVectorWallets(root: HTMLElement, page: VectorPage): () => void {
  const panel = new VectorPageController(root, page);
  return panel.mount();
}

class VectorPageController {
  private connected: Connected | null = null;
  private wallets: ConfirmedWallet[] = [];
  private preview: ReviewedPreview | null = null;
  private readonly connectButtons = styled("div", "flex flex-wrap gap-xs");
  private readonly status = styled("p", "type-body-sm text-subtle wrap-anywhere");
  private readonly selected = styled("select", CONTROL);
  private readonly index = input("0");
  private readonly scope = input("");
  private readonly scopeIndex = input("0");
  private readonly rules = input("org:chewing.glass");
  private readonly limit = input("");
  private readonly recipient = input("");
  private readonly amount = input("0.001");
  private readonly label = input("");
  private readonly text = styled(
    "pre",
    "min-w-0 rounded-item bg-sunken p-sm type-mono-xs whitespace-pre-wrap text-strong wrap-anywhere empty:hidden"
  );
  private readonly actions = styled("div", "flex min-w-0 flex-col gap-md");
  private readonly sign = button("Sign and send");

  constructor(
    private readonly root: HTMLElement,
    private readonly page: VectorPage
  ) {}

  mount(): () => void {
    const title = styled("h1", "type-heading-xl text-strong");
    title.textContent = "Vector wallets";
    this.status.setAttribute("role", "status");
    this.actions.hidden = true;
    this.sign.disabled = true;
    const discover = button("Refresh wallets", () => this.run(() => this.discover()));
    const create = button("Create wallet", () => this.run(() => this.create(false)));
    const scoped = button("Create scope and wallet", () => this.run(() => this.create(true)));
    const send = button("Review SOL transfer", () => this.run(() => this.prepare("send")));
    const name = button("Review wallet label", () => this.run(() => this.prepare("label")));
    const follow = button("Review joining the scope", () => this.run(() => this.prepare("follow")));
    this.sign.onclick = () => this.run(() => this.submit());
    this.selected.onchange = () => this.select();

    this.actions.append(
      field("Wallet", this.selected),
      discover,
      field("Wallet index", this.index),
      field("Existing scope address", this.scope),
      create,
      follow,
      field("New scope index", this.scopeIndex),
      field("Scope rules", this.rules),
      field("Guard cap in lamports", this.limit),
      scoped,
      field("Recipient", this.recipient),
      field("Amount in SOL", this.amount),
      send,
      field("Wallet label", this.label),
      name,
      this.text,
      this.sign
    );

    this.root.replaceChildren(title, this.connectButtons, this.actions, this.status);
    const stop = watchWallets((wallets) => {
      if (this.connected === null)
        this.status.textContent =
          wallets.length === 0 ? "This browser has no Solana wallet that signs messages." : "";
      this.connectButtons.replaceChildren(
        ...wallets.map((wallet) =>
          button(`Connect ${wallet.name}`, () =>
            this.run(async () => {
              this.connected = await connect(wallet);
              this.actions.hidden = false;
              await this.discover();
            })
          )
        )
      );
    });

    return () => {
      stop();
      this.root.replaceChildren();
    };
  }

  private run(action: () => Promise<void>): void {
    this.actions.inert = true;
    void action()
      .catch((cause: unknown) => {
        const message = cause instanceof Error ? cause.message : String(cause);
        this.status.textContent =
          cause instanceof ServiceError ? `The service refused this request: ${message}` : message;
      })
      .finally(() => {
        this.actions.inert = false;
      });
  }

  private owner(): Connected {
    if (this.connected === null) throw new Error("Connect an Ed25519 wallet.");
    return this.connected;
  }

  private clearPreview(): void {
    this.preview = null;
    this.text.textContent = "";
    this.sign.disabled = true;
  }

  private select(): void {
    this.clearPreview();
    const recorded = recordedWallets(this.owner().account.address);
    const wallet = this.wallets.find((entry) => entry.address === this.selected.value);
    this.status.textContent =
      wallet === undefined || startsAutomatically(wallet, recorded) ? "" : MIGRATED_WALLET_WARNING;
  }

  private async discover(): Promise<void> {
    this.clearPreview();
    const owner = this.owner().account.address;
    const recorded = recordedWallets(owner);
    const review = this.page.review;
    if (review === undefined) throw new Error("This page cannot confirm the wallets of a key.");

    this.wallets = await discoverConfirmedWallets(
      this.page.service,
      {
        verifier: review.verifier,
        readAccount: this.page.readAccount,
        cluster: this.page.chain.replace(/^solana:/, ""),
      },
      owner,
      recorded
    );
    this.selected.replaceChildren(
      new Option("Select a wallet", ""),
      ...this.wallets.map((wallet) => {
        const known = window.localStorage.getItem(`intents:vector-label:${wallet.address}`);
        return new Option(
          known ?? `Wallet ${wallet.index} · ${wallet.systemWallet}`,
          wallet.address
        );
      })
    );
    this.selected.value =
      this.wallets.find((wallet) => startsAutomatically(wallet, recorded))?.address ?? "";

    this.status.textContent = this.wallets.length === 0 ? "No Vector wallets found." : "";
  }

  private async create(scoped: boolean): Promise<void> {
    const owner = this.owner().account.address;
    const walletIndex = index(this.index.value);
    const setup: ScopeSetupChoice = {
      scopeIndex: index(this.scopeIndex.value),
      rules: this.rules.value
        .split(",")
        .map((rule) => rule.trim())
        .filter(Boolean),
      guardLamports: this.limit.value || null,
    };
    const opened: Opened = scoped
      ? await setupVectorWallet(this.page.service, { owner, walletIndex, ...setup })
      : await createVectorWallet(this.page.service, {
          owner,
          payer: owner,
          index: walletIndex,
          follows:
            this.scope.value === ""
              ? null
              : requiredAddress(this.scope.value, "existing scope address"),
        });
    const { messages } = opened;
    if (scoped) await this.reviewSetup(owner, walletIndex, setup, opened, messages);
    else await this.reviewCreate(owner, walletIndex, opened, messages);

    for (const message of messages) {
      await this.send(message);
    }

    if (scoped) this.scope.value = opened.scope;
    recordWallet(owner, opened.wallet);
    await this.discover();
    this.selected.value = opened.wallet;
    this.status.textContent =
      this.scope.value === ""
        ? `Wallet created. Fund ${opened.systemWallet} to send SOL.`
        : "Wallet created. Review joining the scope, then sign it.";
  }

  /// Refuses the service's create messages unless they are the ones that the page builds itself. A
  /// followed scope is the address that the page sent.
  private async reviewCreate(
    owner: string,
    walletIndex: number,
    opened: Opened,
    messages: readonly string[]
  ): Promise<void> {
    const review = this.page.review;
    const programs = vectorProgramsOf(this.page.chain);
    if (review === undefined || programs === null) {
      throw new Error("This page cannot review a create transaction, so it cannot sign.");
    }

    const reviewed = await reviewVectorCreate(review.verifier, {
      programs,
      owner: { scheme: "ed25519", key: owner },
      follows: await this.followedScope(programs.registry),
      index: walletIndex,
      payer: owner,
      fundLamports: null,
      messages,
    });
    if (
      reviewed.wallet !== opened.wallet ||
      reviewed.systemWallet !== opened.systemWallet ||
      reviewed.scope !== opened.scope
    ) {
      throw new Error("The service named another wallet than the key derives.");
    }
  }

  /// Refuses the service's setup messages unless they are the ones that the page builds from its own
  /// request.
  private async reviewSetup(
    owner: string,
    walletIndex: number,
    setup: ScopeSetupChoice,
    opened: Opened,
    messages: readonly string[]
  ): Promise<void> {
    const review = this.page.review;
    const programs = vectorProgramsOf(this.page.chain);
    if (review === undefined || programs === null) {
      throw new Error("This page cannot review a setup transaction, so it cannot sign.");
    }

    const reviewed = await reviewScopeSetup(review.verifier, {
      programs,
      owner,
      scopeIndex: setup.scopeIndex,
      walletIndex,
      rules: setup.rules,
      guardLamports: setup.guardLamports === null ? null : guardCapOf(setup.guardLamports),
      messages,
    });
    if (
      reviewed.wallet !== opened.wallet ||
      reviewed.systemWallet !== opened.systemWallet ||
      reviewed.scope !== opened.scope
    ) {
      throw new Error("The service named another wallet than the key derives.");
    }
  }

  private async followedScope(registry: string): Promise<FollowedScope | null> {
    const address = this.scope.value;
    if (address === "") return null;

    const account = await this.page.readAccount(address);
    if (account === null)
      throw new Error("The page cannot read the scope account to review the create.");

    return { address, guards: scopeGuardsOf(account, registry) };
  }

  private async prepare(action: Action): Promise<void> {
    this.clearPreview();
    const wallet = this.wallets.find((entry) => entry.address === this.selected.value);
    if (wallet === undefined) throw new Error("Select a Vector wallet.");
    const payer = this.owner().account.address;
    const intent = this.intentOf(action, wallet);
    const review = this.page.review;
    const programs = vectorProgramsOf(this.page.chain);
    if (review === undefined || programs === null)
      throw new Error("This page has no text review, so it cannot sign.");

    const plan = { spec: "intents@1", kind: "plan", payers: { fee: payer }, intents: [intent] };
    const preview = await prepareVectorIntent(this.page.service, { wallet: wallet.address, plan });
    if (
      preview.wallet !== wallet.address ||
      preview.systemWallet !== wallet.systemWallet ||
      preview.signer !== payer
    ) {
      throw new Error("The returned text names a different wallet.");
    }

    const reviewed = await review.verifier.reviewVectorText(
      {
        cluster: this.page.chain.replace(/^solana:/, ""),
        wallet: wallet.address,
        signer: payer,
        plan,
        relay: false,
        text: preview.text,
        message: preview.message,
      },
      review.rpc
    );
    if (reviewed.systemWallet !== wallet.systemWallet) {
      throw new Error("The reviewed text names a different wallet.");
    }

    const setup = await followSetup(review.verifier, this.page.readAccount, {
      registry: programs.registry,
      plan,
      payer,
      systemWallet: wallet.systemWallet,
    });

    this.preview = { ...preview, text: reviewed.text, setup };
    this.text.textContent = reviewed.text;
    this.sign.disabled = false;
  }

  private intentOf(action: Action, wallet: ConfirmedWallet) {
    switch (action) {
      case "send":
        return {
          interface: "chewing.glass/token.transfer@^1",
          implementation: "chewing.glass/system.token.transfer@^1",
          inputs: {
            from: wallet.systemWallet,
            to: requiredAddress(this.recipient.value, "recipient"),
            mint: SOL,
            amount: lamports(this.amount.value),
          },
        };
      case "label":
        return {
          interface: "chewing.glass/labels.add@^1",
          implementation: "chewing.glass/intents.labels.add@^1",
          inputs: {
            owner: wallet.systemWallet,
            addresses: [wallet.systemWallet],
            labels: [requiredText(this.label.value, "a wallet label")],
            kinds: ["wallet"],
          },
        };
      case "follow":
        return {
          interface: "chewing.glass/scope.follow@^1",
          implementation: "chewing.glass/intents.scope.follow@^1",
          inputs: {
            authority: wallet.systemWallet,
            scope: wallet.scope,
            follows: requiredAddress(this.scope.value, "existing scope address"),
          },
        };
      default:
        return action satisfies never;
    }
  }

  private async submit(): Promise<void> {
    const preview = this.preview;
    const review = this.page.review;
    if (preview === null || review === undefined) return;
    const owner = this.owner();
    const signature = await signMessage(owner, new TextEncoder().encode(preview.text));
    const envelope = vectorEnvelope(
      review.verifier,
      owner.account.address,
      preview.text,
      signature
    );

    const result = await submitVectorIntent(this.page.service, {
      preview: preview.preview,
      signature: toBase64(signature.signature),
      ...(envelope === undefined ? {} : { envelope }),
    });
    if (result.kind !== "sign")
      throw new Error("The page sends only a text with its signature inline.");

    reviewVectorSubmit({
      prepared: preview.message,
      submitted: result.messageBytes,
      signature: signature.signature,
      envelope: envelope === undefined ? new Uint8Array() : fromBase64(envelope),
      signatureBuffer: null,
      setups: [preview.setup],
    });

    this.status.textContent = `Confirmed ${await this.send(result.messageBytes)}`;
    recordWallet(owner.account.address, preview.wallet);
    const saved = this.label.value.trim();
    if (saved !== "" && preview.text.startsWith("chewing.glass/intents.labels.add")) {
      window.localStorage.setItem(`intents:vector-label:${preview.wallet}`, saved);
      const option = this.selected.selectedOptions.item(0);
      if (option !== null) option.textContent = saved;
    }

    this.clearPreview();
  }

  private async send(bytes: string): Promise<string> {
    const wallet = this.owner();
    const message = fromBase64(bytes);
    const signature = await signTransaction(wallet, message, [], this.page.chain);
    const transaction = signedTransaction(message, [
      { address: wallet.account.address, signature },
    ]);
    if (transaction === null) throw new Error("The transaction needs another signer.");
    return this.page.send(transaction);
  }
}

interface ScopeSetupChoice {
  scopeIndex: number;
  rules: string[];
  guardLamports: string | null;
}

/// The page builds its own elements, so they take the design system's tokens as classes: a
/// secondary button and a filled field, as `@solana/ui` draws them.
const BUTTON =
  "inline-flex h-control-md w-fit items-center justify-center rounded-control bg-secondary px-control-md type-control-md-strong text-strong hover:bg-secondary-hover disabled:bg-secondary-disabled disabled:text-disabled";
const CONTROL =
  "h-control-md w-full min-w-0 rounded-field bg-field px-control-md type-control-md text-strong hover:bg-field-hover";

function styled<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  className: string
): HTMLElementTagNameMap[K] {
  const element = document.createElement(tag);
  element.className = className;
  return element;
}

function button(text: string, click?: () => void): HTMLButtonElement {
  const element = styled("button", BUTTON);
  element.type = "button";
  element.textContent = text;
  if (click !== undefined) element.onclick = click;
  return element;
}

function input(value: string): HTMLInputElement {
  const element = styled("input", CONTROL);
  element.value = value;
  return element;
}

function field(name: string, control: HTMLElement): HTMLElement {
  const element = styled("label", "flex flex-col gap-xs type-label-md text-strong");
  element.append(name, control);
  return element;
}

/// The value of a field that the page sends as an address. The page says what to type in place of
/// sending a malformed value.
function requiredAddress(value: string, name: string): string {
  const trimmed = value.trim();
  if (!isAddress(trimmed)) throw new Error(`Type the ${name} as a base58 address.`);

  return trimmed;
}

function requiredText(value: string, name: string): string {
  const trimmed = value.trim();
  if (trimmed === "") throw new Error(`Type ${name}.`);

  return trimmed;
}

function lamports(sol: string): string {
  const match = /^(\d+)(?:\.(\d{1,9}))?$/.exec(sol);
  if (match === null) throw new Error("Use an amount in SOL with up to nine decimals.");

  return (
    BigInt(match[1] ?? "0") * 1_000_000_000n +
    BigInt((match[2] ?? "").padEnd(9, "0"))
  ).toString();
}

function index(value: string): number {
  const number = Number(value);
  if (!/^\d+$/.test(value) || !Number.isInteger(number) || number < 0 || number > 65_535) {
    throw new Error("Use an index between 0 and 65,535.");
  }
  return number;
}
