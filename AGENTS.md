# Agent notes

## Which checks to run

- `node scripts/ship.mjs --only check` runs every routine check. It takes about 40 seconds
  with warm target dirs.
- `cargo kani -p registry -Z stubbing` takes several minutes. CI runs every Kani harness (the `kani`
  job), and ship does not. Run Kani locally only when a change touches the code that a harness
  verifies: the registry's verify code, the renderer, the base58 encoder
  (`cargo kani -p intents-base58` from the repository root), the Vector passthrough
  (`cargo kani -p intents-vector-text` from the repository root) or the Ed25519 owner signature
  check (`cargo kani -p text-ed25519 -Z stubbing` from `programs`). Run it once, on the final
  commit of the change.
- A commit that only removes code needs only the checks of the code it touches.
- Run `pnpm install --frozen-lockfile` in a new worktree, and in the main checkout after a change
  adds a package. Ship's check fails with `tsc: not found` without it.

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
  Do not add a `clippy.toml` to a program crate, because it turns the bans off there. A real exception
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

## Deploys

- The registry deploy of the current spec version needs fresh registry state, such as a devnet
  wipe. Earlier builds stored documents with another layout under the same version byte.
- `the_document_layouts_are_pinned_with_the_spec_version` fails on a document layout change. Bump
  `SPEC_VERSION` or plan another wipe, then update the pin.
