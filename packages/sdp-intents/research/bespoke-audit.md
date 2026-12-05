# Bespoke code audit (December 2026, at cbc53cc)

The allowed surface for a protocol is JSON under `intents/definitions/**` plus its own builder
program holding only its math. Anything else specific to a protocol, action, token, program or
input name is a finding. H: a new protocol cannot ship without code. M: duplication or a weaker
protocol. L: cosmetic.

## Summary

Generic already: the compiler, spec, planner, registry program, `deploy-surfnet.mjs`,
`devnet/definitions.mjs`, the service warm-up (it follows the programs that approved implementations
name), the wallet's command grammar, and the quote binding.

Bespoke code sits in five places: payer funder slots (the only table that forces a registry
upgrade), Squads across the engine, service, CLI and wallet, the wallet's positions, shared builder
code that lives in one builder, and copied constants (rent, curated mints and programs).

## Findings

| Id | Sev | What | Where | Generic replacement | Cost |
| :-- | :-- | :-- | :-- | :-- | :-- |
| F1 | H | Payer funder slots are a hard-coded program table, compiled into the registry | `engine/src/payers.rs:91-127` `PROGRAM_FUNDER_SLOTS`; `builder/src/payer.rs` (sealed trait) | Implementation field `funderSlots: [{ program, dataPrefix, account }]`, read by the registry and planner from the approved implementation | 2-3 d, one registry upgrade |
| F2 | H | Squads is in the service planning path | `service/src/services/proposals.rs:31` `SQUADS_VOTES`; `crates/squads/src/new_accounts.rs:15`; `planning/step.rs`; `/v1/multisigs/.../intent` | A witness input source (`from: {reads.stored.outputs.intent}`) and a derived `new` source (PDA seeds in the implementation) | 3-5 d |
| F3 | M | Squads message and stored check in the shared engine; Squads layout copied four times | `engine/src/squads_message.rs`, `squads_check.rs`; `crates/squads/src/stored.rs`; `squads-builder/src/message.rs`; wallet `squads-accounts.ts` | Move `ResolvedKeys` to `crates/message`; Squads code into a library that squads-builder owns | 1 d |
| F4 | M | Generic stated-intent scaffolding lives in squads-builder | `squads-builder/src/{stated_intent,flow,stated_build,view_chain}.rs` (~480 lines) | `sdp-intents-builder::stated` | 1 d |
| F5 | M | Token-2022 hook and extension support in one builder only | `token-2022-builder/src/{hook,extra_metas,token_data,preconditions}.rs` (~1,150 lines) | `sdp-intents-builder::token2022` | 1-2 d |
| F6 | M | Lighthouse guards authorities of native programs only | `lighthouse/src/controlled.rs:16-70` | Account-kind declarations (owner program, discriminator, authority ranges) in definitions | 2-3 d, same upgrade as F1 |
| F7 | M | Wallet positions hard-code Kamino Lend, Marinade, Jito and their offsets | `positions.ts:29,57`; `devnet/position-values.ts`; `devnet/vault.ts`; `Overview.tsx:108` | `vault.position` reads per lender, LST rate reads, share mint to vault through the label list | ~2 d plus reads |
| F8 | M | Wallet decodes Squads accounts itself | `devnet/squads*.ts`, `multisig-reading.ts`, `proposal-names.ts`, `MultisigJoin.tsx:103`, `model/live.ts:57,66` | `multisig.state` and `multisig.proposals` read interfaces | 2-3 d |
| F9 | M | Rent math copied, the planner's with a fixed rate | `planner/src/verify.rs:17-24` (6,960/byte), `projection.rs:18`, `simulation.rs:11`, wallet `session.ts:49` | One engine `rent_exempt_minimum(sysvar, len)`; the wallet's `rentExemption()` | <1 d |
| F10 | M | Curated mints, vaults and programs in the UIs and renderer | wallet `tokens.ts:35`; playground `known.ts`, `labels.ts:91`, `InputField.tsx:45`; render `guarantee.rs:21-33`; wallet `collectibles.ts:12`, `holdings.ts:103-175` | Organization label lists, a `programs` list, `labelKind` over input names, a metadata read | ~1 d |
| F11 | M | CLI publishes through raw Squads transactions with no stored check | `cli/src/main.rs:45`, `commands/registry.rs:115-141` | Plan `multisig.propose` with nested `registry.*` intents | 1-2 d |
| F12 | M | Wallet live sources, and a copy of the stake builder's seed count | `model/live.ts:35-71`; `devnet/stakes.ts:41` mirrors `SEED_ROUNDS` | List reads by label kind (`stake.list`, `multisig.list`) | ~2 d |
| F13 | M | Privacy Rings and private Earn spike code in shared crates and the service | `spec/.../shielded.rs:17`; `crates/private-earn-spike`; service `private_bunker/*` | Keep the protocol enum; move the spike behind a feature or its own binary | ~1 d |
| F14 | L | Kora gateway and client parse a bunker relay twice | `service/src/services/kora.rs:185-233`, `client/src/relay.rs:30-110` | One `BunkerCall::parse` in check-call | 0.5 d |
| F15 | L | Bunker `Relay:` line | `bunker-text/src/lib.rs:88-100` | Keep | — |
| F16 | L | FEATURED cards | `apps/wallet/src/Intent.tsx:75-91` | Keep (or a `featured` list) | — |
| F17 | L | Two refusal styles, common codes repeated | jupiter-lend and ore `refusals.rs` | `refusal::common` in the builder library | — |
| F18 | L | Builders hard-code protocol addresses | ore, jupiter-lend, orca, kamino builders | Allowed | — |
| F19 | L | Per-builder lists outside definitions | `programs/Cargo.toml:6-24`; `devnet/README.md` | `"*-builder"` glob | — |
| F20 | L | Remote adapters | `intents/adapters/*.mjs` | Local stand-ins, by design | — |
| F21 | L | Second display renderer in the playground | `playground/src/intent.ts:112-130` | Use the service's `display` | — |

## New protocol test

**Lending (deposit, withdraw, quote).** Beyond JSON and the builder, today it needs the
`programs/Cargo.toml` member line, then the funder-slot table plus a registry redeploy when a deposit
opens a user account (F1), a copy of the Token-2022 hook code for Token-2022 assets (F5), and wallet
position code (F7). No change in the service, planner, compiler, spec, CLI, verifier, client or
command grammar.

**DEX (swap, quote).** JSON, a builder and one Cargo line, unless the swap opens an account with the
payer (F1) or takes Token-2022 assets (F5). The wallet needs nothing.

## Size

About 6,200 bespoke lines outside the Privacy Rings spike (about 2,100 in shared Rust), plus about
9,000 lines of Privacy Rings and private Earn spike code.

## Plan

1. One registry upgrade: F1 then F6 (`funderSlots` and authority account kinds in the implementation;
   move the four current entries to JSON; delete `PROGRAM_FUNDER_SLOTS` and the sealed trait).
2. Builder library: F4, F5, F17.
3. Read interfaces: `squads.v4.storedIntent`, `multisig.state`, `multisig.proposals`,
   `vault.position` for each lender, an LST rate read, `stake.list`.
4. Service: F2, then F3 and F11.
5. Wallet and playground: F7, F8, F12, F10.
6. Cleanups: F9, F14, F19, F13.

After steps 1-4 a new lender needs no code outside its JSON and builder. After step 5 the wallet
shows its deposits as positions.

## Status

Steps 1 to 4 are done. Step 4 removed Squads from the service, the planner, and the engine:

- F2: spec 1.10 adds witness sources, a read's `intent` output, and stated signers. The service fills
  a vote's witness from `multisig.storedIntent` (`squads.v4.storedIntent`, a program read of
  `squads-builder`), and a client fills a proposal's new accounts from `squads.v4.propose`'s stated
  signers. `proposals.rs`, `new_accounts.rs`, and `/v1/multisigs/.../intent` are gone.
- F3: `ResolvedKeys` is in `sdp-intents-message`. The compact message and the stored check are in
  `squads-builder-layout`, which `squads-builder` owns. The engine allocates nothing.
- F11: `apply --multisig` proposes each change as a registry intent nested in `multisig.propose`, and
  `multisig-create` creates a multisig through `multisig.create`. The CLI sends no raw Squads
  instruction. Every registry authority action has an interface: the config, an organization's
  creation, its labels lists, and each authority move. So a multisig can hold any registry authority.

Spec 1.11 lets a read state what its `intent` output builds. `POST /v1/read` builds the stated intent
and answers `matches`, so a proposal list names a stored transaction by its intent only when the
intent builds it.

Step 5 is done. The wallet and the playground take each protocol, mint, vault and program from the
definitions, the lists and the reads, except the cases under "Left":

- F10: the `chewing.glass/assets` list holds the vaults, the mints, and entries of the kind `program`.
  The playground names inputs, message addresses, programs and amounts from the lists, and picks a
  choice by `labelKind`, never by an input's name. The wallet takes a token's symbol from a list and
  its name, symbol, metadata URI and collectible flag from the `token.metadata` read
  (`token2022.metadata` in token-2022-builder, `metaplex.tokenMetadata.metadata` in the new
  metaplex-builder). `collectible.metadata` (`metaplex.core.metadata`) names Core assets. The
  wallet keeps each answer for a day, or ten minutes for an asset. `tokens.ts` names only native SOL.
  The renderer's `invokesOnly` names stay: they are the spec's names of the runtime's own programs,
  and every renderer, the registry included, prints them. Any other program prints as its address,
  or as the label of the signer's own book, so no list reaches the signed text.
- F7: `vault.position` 1.2 and `stake.liquid.value` 1.1 give the held token's output the label kind
  `position`. The wallet finds every position read, its value and its asset from the definitions.
  It keeps one table by the label kind of the place: a `stake.pool` token is spendable and counts as
  staked, and any other place earns.
- F8: the multisig page says "Vault" and shows each proposal's account. A proposal whose `changes`
  entry is empty stores a transaction, as `multisig.proposals` states.
- F12: `stake.list` 1.1 and `multisig.proposals` 1.1 give their rows a label kind, and the wallet picks
  the list read by that kind. `validator` stays the cluster's vote accounts, which no account read
  lists, and `multisig` stays the person's own saved list.
- F21: the playground shows the interface's templates as written, and the service's display and
  guarantee sentences once it plans the request.
- F16: the FEATURED cards stay. They name generic interfaces and icons, and no protocol. A `featured`
  list needs a new document field, which no client but the wallet reads.

Left: the wallet's 200-character bound on a `metadata` input is Metaplex's limit. The wallet names
the two token programs for `getTokenAccountsByOwner`. The playground explains the custom errors of
the registry, the bunker and Lighthouse by address, and names the Jupiter wrapper of F20. A cold
page load reads each token's metadata and each created account through the service, two calls each,
until it keeps the answers.

Step 6 is done:

- F9: `sdp_intents_engine::rent_exempt_minimum(sysvar, len)` reads the cluster's Rent sysvar. The
  planner reads the sysvar in the call that reads the clock, and its payer rules and the shielded
  projection use it. A builder simulation funds its scratch account at `Rent::HIGHEST`, because it
  reads no sysvar. The wallet's `session.ts` keeps its own copy, which the wallet work owns.
- F14: `RelayedCall::parse` in `sdp-intents-check-call` reads a relayed bunker transaction for both
  the Kora gateway and a relayer's wallet.
- F19: `programs/Cargo.toml` takes every `*-builder` folder as a member.
- F13: the private Earn spike builds only with the `private-earn` feature of its crate and the
  `private-bunker` feature of the service. The shielded protocol enum stays in spec.

`sdp-intents lint` refuses a tree that does not deploy to an empty registry: the lower bound of each
`implements` range and read binding is the version that the tree holds.

Left: the tests of the planner and the compiler use the Squads definitions as fixtures.
