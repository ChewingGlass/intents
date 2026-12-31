# Agent notes

## Design rules

Settle these questions before you write onchain code: what the owner signs, where the state lives,
what bounds it, and who pays. A change to the authorization code of the registry or the scope guard
gets an independent security review before it merges.

- Everything that a bunker does is a published intent. The wallet composes nothing: it has no
  local actions and adds no hidden steps. The Scope page uses the same command bar and preview as
  every other page.
- Each action is one step that is complete alone. It creates what it needs when that is missing. A
  guard rule action creates the guard's config and counter and attaches the guard in one step.
- When an action refers to another action, it nests that action's intent. The registry renders the
  nested action's own text, and the owner signs that text. The program compares the stored intent
  bytes. The Squads proposal is the model: `programs/builders/squads-builder/src/new_message.rs`
  stores the `execute`, and `programs/core/registry/src/verify/nested.rs` checks it.
- A digest of an action is never an input, an output, a stored field that a client reads, or a text
  that a person signs. The scope guard's `schedule` and `cancel` and the vote outputs that
  `verify/nested.rs` matches still use hashes. Do not copy them.
- A signed text does not print a public key where a label exists. A new account that a bunker owns
  gets a default label, such as `Bunker <index>` for a new bunker.
- A text states one bound for each cost, and that bound is the one that the program enforces, such
  as the `Rent:` line. Do not print a second number for the same cost.
- The service never pays for an action of a person or for upkeep, because a service key that pays
  can be drained. When an action needs another permissionless action first, that action is its own
  published intent. The builder refuses with `refuse_running_first`
  (`crates/core/builder/src/build.rs`), the planner returns `PlanError::RunFirst`, the service
  answers the error code `runFirst`, and the wallet offers the action
  (`apps/wallet/src/RunFirstPrompt.tsx`).
- `intents-spec`, `intents-engine` and `intents-owner-schemes` have no `alloc` in a program build, so an
  allocation in their onchain code fails the SBF build. Return an array or write into the caller's buffer.

### Lockouts

- A scope or guard change that cannot be undone needs the one-way confirmation
  (`apps/wallet/src/devnet/one-way-confirmation.ts`).
- A change after which the funds cannot move is refused by the wallet
  (`apps/wallet/src/devnet/scope-lockout.ts`) and by the service
  (`tooling/service/src/services/vectors/stranding/`).
- An action that only cancels or tightens is never delayed. The registry applies a tightening at
  once (`programs/core/registry/src/instructions/update_scope.rs`).

## Words and UI text

- Use these words: "label" for an entry of the address book, never "contact". "Scope" for the
  rules of a bunker, never "list". "Bunker" for the account. "Sign" for what the owner does.
- Write durations in human units, such as "5 minutes", not in seconds or slots.
- Do not write a description that repeats a title or explains the obvious. Put one short sentence on
  screen only when the person needs it to decide. Put background behind an info icon.
- A warning about a change that cannot be undone, or that affects funds, stays on screen.
- A sentence holds no raw id, program address or action template. Use titles and counts, and show
  the details in a disclosure.
- Show a visual change as screenshots at desktop width and at 390 px before it is released.
  `scripts/wallet-spec.mjs` takes them (see "Browser checks and screenshots").
- Never turn an error into an empty result. A read that fails shows a plain sentence. An empty
  catalog after a failed read makes the page say false things.
- A test uses the values that the command bar produces. An amount is `{ decimal: "0.5" }`, not a
  string of base units.

## Which checks to run

- Run the fast checks of the code that you changed first: `cargo fmt --all -- --check` at the
  repository root and in `programs`, `pnpm -C <package> lint` (Biome), and
  `cargo clippy --all-targets -p <crate> -- -D warnings`. Then run the full check once.
- `node scripts/ship.mjs --only check` runs every routine check. It takes about 40 seconds
  with warm target dirs. `--changed` runs only what the diff against `origin/main` touches.
  When the `programs fixtures` task fails, run `node programs/tools/fetch-programs.mjs`.
- Batch the test runs. Do not run the full check after each small edit.
- `cargo kani -p registry -Z stubbing` takes several minutes. CI runs every Kani harness (the `kani`
  job), and ship does not. Run Kani locally only when a change touches the code that a harness
  verifies: the registry's verify code, the renderer, the base58 encoder
  (`cargo kani -p intents-base58` from the repository root), the Vector passthrough
  (`cargo kani -p intents-vector-text` from the repository root) or the Ed25519 owner signature
  check (`cargo kani -p text-ed25519 -Z stubbing` from `programs`). Run it once, on the final
  commit of the change.
- A commit that only removes code needs only the checks of the code it touches.
- `programs/core/registry/tests/registry/cost_pins.rs` pins the peak heap and the compute units of the main
  flows, one line each at the top of the file. A change that raises a pin says why in its commit. A change
  that improves a flow lowers the pin. Every pinned flow must request no heap frame and land in the
  32 KiB default frame. The planner requests a larger frame only when a simulation runs out of heap
  (`crates/sdk/planner/src/heap.rs`). The test runs in `programs test`.

## Account checks

A reader must be able to audit an instruction from its `#[derive(Accounts)]` struct alone. The type and
the constraints of each field say what the program proves about that account.

- Use `Signer`, `Account<T>`, `Slab<H, T>`, `Program<T>`, `Sysvar<T>`, and the constraints `address`,
  `owner`, `seeds`, `has_one` and `constraint`. Read them in the source of the pinned Anchor version,
  because Anchor v1 documentation differs.
- Do not use `UncheckedAccount`. `crates/core/accounts` has the types for the other cases: `Loaded<T>`
  for an account of another program, `AddressOnly` for an account that the program reads only as an
  address, and `SolPayer` for an account that pays SOL. The registry's `MaybeCreated<A>` is an `A`, or
  an address where no program created an account yet. When none fits, implement `AccountKind`.
- Do not call `is_signer`, `is_writable`, `owner`, `owned_by`, `executable` or `try_borrow` in a handler.
  Use the type or the constraint that makes the same check.
- An account that the program finds in the remaining accounts goes through one typed loader. The loader
  is the only way to its bytes, and it checks the owner and the discriminator first.
- `programs/clippy.toml` and `crates/testing/program-testing/tests/account_checks.rs` enforce these rules.
  Do not add a `clippy.toml` to a program crate, because it turns the bans off there. Each crate
  outside `programs` that a program builds has a `clippy.toml` link to `programs/clippy.toml`, because
  the root workspace lints it. `account_checks.rs` fails when one has none. A real exception
  carries `#[allow(clippy::…, reason = "…")]`, or an `// allow-account-check: <reason>` comment for
  a call that only the test bans. The derive copies the type of a field, so an `#[allow]` on the field
  has no effect. Put it on a type alias that says what the account is.
- The registry and the planner call a builder with readonly, unsigned accounts. A builder cannot use
  `Signer`. The registry checks the signatures.

## Definitions

- A person edits `<organization>/programs/<program>/program.json` and
  `<organization>/interfaces/<theme>.json`. Edit a source, then run
  `cargo run -q -p intents-cli -- compile`, which writes `compiled/` and `versions.lock.json`.
  Lint fails on a snapshot that is not current.
- Tools write `compiled/`, `idls/fetched/` and `idls/built/`. Never edit them by hand.
  `node scripts/refresh-idls.mjs --check` fails on a vendored IDL that does not have the SHA-256 of
  its `source.json`. The README of each organization folder names the command for each folder.
- A program file has only `idls`, and every reference names its IDL: `"instruction": "<idl>.<name>"`,
  `"builder": "<idl>.<name>"`, `"accountType": "<idl>.<Account>"`. Give a program the same IDL name
  in every file, and name its folder of `idls/` the same way.
- A new protocol starts with `intents init <idl> --program programs/<program>/program.json`, which
  writes a short entry for each instruction. There is no tool that moves an explicit recipe to the
  short form.
- `scripts/refresh-idls.mjs` refetches the vendored IDLs. The daily `definitions-refresh` workflow
  runs it.
- The registry refuses a minor version that removes, moves or changes an input, or that adds a
  required input. `intents lint` applies the same rule against `versions.lock.json`.
- Run a publish plan before you say that a release is ready: `node scripts/ship.mjs --only plan`.
  It stops on a publish that the registry refuses.

## Deploys

- The registry deploy of the current spec version needs fresh registry state, such as a devnet
  wipe. Earlier builds stored documents with another layout under the same version byte.
- `the_document_layouts_are_pinned_with_the_spec_version` fails on a document layout change. Bump
  `SPEC_VERSION` or plan another wipe, then update the pin.
- Devnet is not mainnet. The fixture programs that `programs/tools/fixture-programs.json` pins are
  mainnet builds, and several devnet programs differ. Before a builder change deploys, run the
  devnet cases of its protocol in `apps/wallet/e2e/smoke.e2e.ts`.

## Working in a worktree

- Run `pnpm install --frozen-lockfile` in a new worktree, and in the main checkout after a change
  adds a package. Ship's check fails with `tsc: not found` without it.
- The wallet's tests need the verifier module. Run `node packages/intents-verifier/build-wasm.mjs`
  once in a new worktree. Ship's check builds it.
- Build Rust with `RUSTC_WRAPPER=sccache` and `CARGO_INCREMENTAL=0`. Each worktree keeps its own
  `target/`. A built worktree takes about 30 GB, so remove a worktree as soon as its branch merges.
  If sccache fails after a removal, run `sccache --stop-server`.
- Run every command that writes a commit with `SSH_AUTH_SOCK=`, including `git rebase` and
  `git commit --amend`, because signing through the agent can hang. Never use `git stash`.
- Create a branch or a worktree from a remote ref with `--no-track`, so it does not push to `main`.
- A commit names no AI tool as an author or a helper.
- Stop a server by its process id or its port. `pkill -f <pattern>` can match the shell that
  runs it.

### Browser checks and screenshots

`scripts/wallet-spec.mjs` runs one Playwright spec against the wallet with the smoke suite's
environment. A new worktree has no `devnet/.env.local`, so `--config-from` names a checkout that has
one. The page's devnet RPC goes through the RPC door of `scripts/ship.mjs`. `--public` uses public
devnet, which rate-limits. The spec imports `test` from `apps/wallet/e2e/wallet.ts`.

    node scripts/wallet-spec.mjs /tmp/shots.e2e.ts --config-from ../ship -- --grep scope
