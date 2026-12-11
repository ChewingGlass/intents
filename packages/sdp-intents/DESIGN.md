# Intents

Status: draft, working prototype. Owner: Noah Prince. Approvers: to be named.

Template: Foundation "Design Document Template", with SDLC §2, §3.1, §11, §13, and §15. Section 9
lists the gates for production.

## 1. Summary

Intents fix a set of security and convenience problems, in SDP and across Solana.

1. **A transaction proves its message.** A signer reads one message for each transaction, such as
   `transfer 100 <mint> from A to B`. `begin_intent` and `end_intent` in the same
   transaction prove it (4.6).
2. **A protocol ABI change does not break SDP.** The instruction logic is in a builder onchain,
   ideally in the target program (4.2).
3. **Interfaces cover many protocols.** An interface such as `vault.deposit` names inputs, outputs,
   and postconditions. Each protocol ships its own implementation (4.1).
4. **SDP is not a kingmaker.** Anyone can publish an implementation. Each interface's approve
   authority keeps the vetted list that UIs show (4.10).
5. **No SDK for each protocol.** One planner builds every implementation from registry data,
   which AI agents can search with no `getProgramAccounts` (4.4, 4.10).
6. **A compromised SDP cannot return a malicious transaction.** By default, the chain rebuilds the
   instructions and asserts each postcondition (4.6).
7. **One request for any operation.** The caller sends an intent, keeps one `progress` value, and
   follows `next`, for one transaction, several, or a privacy ring (4.19).

**How it works.** An interface declares an operation. An implementation says how one protocol does
it, with one recipe. An intent names both, with inputs. `prepare` returns a flow of steps, each one
transaction whose message the signer verifies from the transaction and the registry.

## 2. Problem

1. Each SDP module builds transactions its own way. Each Earn provider repeats the checks
   `assertPlanTargetsCluster`, `sponsoredPrograms`, and `requireAcceptedPlan`.
2. An approver sees bytes or a simulation. No checked statement says what the transaction does.
3. Real operations need logic: Token-2022 extensions, reserve walks, and withdrawal legs. A
   template language for them becomes a programming language, so the static language stays small,
   and builders do the rest.

## 3. Requirements

| ID | Requirement | Section |
| :-- | :-- | :-- |
| R1 | An interface declares inputs, outputs, a display, and postconditions, and no program or account. | 4.1 |
| R2 | An implementation has `applies` checks, a message template, postconditions, a cluster, and one recipe. | 4.1, 4.2 |
| R3 | An intent names an interface, an implementation, inputs, and options. A plan request names the payers, the fee, and the cluster. | 4.1 |
| R4 | A static recipe has no conditions or loops. | 4.2 |
| R5 | A builder returns instructions and outputs, or a refusal, and only a hash onchain. Its accounts are readonly. | 4.2 |
| R6 | A remote endpoint returns instructions, or a transaction that the provider signed. | 4.16 |
| R7 | Every plan meets the postconditions and payer rules, which the chain asserts. | 4.5 |
| R8 | A plan reads every value-bearing account live, with the fewest RPC calls. | 4.4 |
| R9 | A wallet program can run static and program recipes, and static flows. | 4.7 |
| R10 | Each document has one canonical zero-copy binary form, within fixed limits. | 4.9 |
| R11 | The spec has one version, and a reader refuses any other. A later version adds a gate only when a deployed reader must read the new document. Published documents and messages stay valid within the version. | 4.8 |
| R12 | A registry program holds the documents, their versions, and approvals. | 4.10 |
| R13 | By default, each transaction proves onchain what the implementation builds. | 4.6 |
| R14 | `prepare` returns `{ progress, next }`, with a v1 transaction or the instructions alone. | 4.1, 4.19 |
| R15 | The definitions live in this repository as JSON. A CLI lints and applies them. | 4.13 |
| R16 | A playground explores the registry and plans intents. | 4.14 |
| R17 | The owner can find and recover each stopping point of a flow. The last `progress` continues it. | 4.19 |

## 4. Design

### 4.1 Model

The examples are one chain for a PYUSD transfer. "…" shortens addresses and bytes.

**Intent.**

```json
{
  "spec": "sdp-intents@2",
  "kind": "intent",
  "interface": "chewing.glass/token.transfer@^1",
  "implementation": "chewing.glass/token2022.transfer@^1",
  "inputs": { "from": "7xKX…", "to": "9aBc…", "mint": "2b1kV6…", "amount": "100000000", "memo": null }
}
```

An intent states the operation only. It always pins its implementation, because a public transfer
can promise the recipient's balance and a private one cannot. `options` can turn off either onchain
check, `assertions` or `verifyIntent`, which are on by default. No option waives approval (4.10):
the service writes the intent, so a waiver in it would let the service choose to skip the check.

**Plan request.**

```json
{
  "spec": "sdp-intents@2",
  "kind": "plan",
  "payers": { "fee": "KoRa…" },
  "cluster": "mainnet",
  "options": { "priorityFeeLamports": "5000", "output": "transaction", "landing": "auto", "tipLamports": "10000" },
  "intents": [{ "interface": "…", "implementation": "…", "inputs": { … } }]
}
```

1. `payers.rent` defaults to `fee`.
2. `cluster` is `mainnet`, `devnet`, `testnet`, or a genesis hash. Each implementation must be for it.
3. `output` is `transaction`, the default, or `instructions`. With `instructions`, `prepare` reads
   no blockhash. The caller compiles a legacy, v0, or v1 transaction, keeps each segment whole and
   in order, keeps the payers, and sets the compute budget. `prepare` refuses `instructions` for a
   provider's signed transaction (4.16).
4. `landing` (`auto`, `bundle`, or `inOrder`) says how steps signed together reach the chain
   (4.19). `tipLamports` caps a Jito bundle's tip. Without it, `prepare` never bundles.

**Interface.**

```json
{
  "spec": "sdp-intents@2",
  "kind": "interface",
  "id": "chewing.glass/token.transfer",
  "version": "1.0.0",
  "inputs": [
    { "name": "from", "type": "address", "signer": true },
    { "name": "to", "type": "address" },
    { "name": "mint", "type": "mint" },
    { "name": "amount", "type": "u64", "display": { "amount": { "mint": "{inputs.mint}" } } },
    { "name": "memo", "type": "string", "optional": true }
  ],
  "outputs": [],
  "display": "Send {inputs.amount} {inputs.mint} to {inputs.to}",
  "keywords": ["pay", "transfer"],
  "postConditions": [
    { "outflow": { "from": "{inputs.from}", "mint": "{inputs.mint}", "max": "{inputs.amount}" } },
    { "noOtherOutflows": { "from": "{inputs.from}" } }
  ]
}
```

Interface postconditions bound every implementation. Inputs have value types and no encoding. An
output can state `"optional": true`: a number, a bool or a string that can be absent,
which only an optional segment of a message prints. No postcondition or display takes its value. A
postcondition on an output, such as a vault's share mint, trusts the recipe (4.3).

An `amount` display places the decimal point with the decimals of the mint that it names. A mint
that the intent creates has no decimals onchain yet, so the display can name a `u8` input that
holds them: `{ "amount": { "decimals": "{inputs.decimals}" } }` (`chewing.glass/token.create`). A
landed output's display names a mint.

An interface's `display` reads as an active command: a verb, then its inputs, joined by short
words. An example is `Deposit {inputs.amount} {inputs.asset} into {inputs.vault}`. A wallet builds
its typed command line from the display. The leading words are the verb, and the words between
inputs are fillers that the wallet inserts. An input that the wallet fills itself, such as the
signer or a computed bound, leaves the command with the words that introduce it. A display that
does not read this way still signs correctly, but a wallet cannot offer it as a typed command.

**Guarantees.** The spec words each postcondition from its kind and its arguments, so a document
cannot state more than its check covers. A postcondition holds no message of its own. One renderer in
`sdp-intents-render` writes each sentence for the planner, the service, the CLI, the bunker, and the
WebAssembly verifier. A sentence states only what the registry's guards check (`end_intent`):

| Check | Sentence |
| :-- | :-- |
| `outflow` | `At most {max} {mint} leaves {from}`, then `, plus account rent` for SOL of the rent payer. A `max` of `"0"` reads `No {mint} leaves {from}`, then `, except account rent` |
| `inflow` | `At least {min} {mint} arrives in {to}`, then `, less account rent` for SOL of the rent payer |
| `noOtherOutflows` | `No other SOL or token leaves {from}, nor SOL from an account that it can withdraw or close`. `other` shows when an `outflow` above zero or a `closes` names `from`. Then `, except account rent` for the rent payer, and for a signer input `, and its token accounts keep their owner and close authority without granting any new or larger delegation` by rule 3 (4.5) |
| `invokesOnly` | `The intent's top-level instructions call only {programs}`. A known program reads as its name, such as `the System program` |
| `delegates` | `{to} may take at most {max} {mint} from each {from} account that this intent writes` |
| `noDelegate` | `No delegate may take {mint} from {from} accounts that this intent writes` |
| `closes` | `{from} accounts of {mint} that this intent writes close, and their rent returns to {from}` |

A bound can be a decimal literal, such as `"max": "0"`, which states that none of the mint leaves.
A mint can be an address, such as SOL's `11111111111111111111111111111111`. A sentence drops the
delegation clause when a `delegates` or `noDelegate` names the owner. An amount takes its mint's
decimals, and states base units without them. Native SOL, the
System program as a mint, renders as `SOL` in every text. `invokesOnly` names System, SPL Token,
Token-2022, ATA, Memo, Stake, Compute Budget, Address Lookup Table, the upgradeable loader, and the
SDP registry by name, and any other program by its label or its address.

The guards of a remote recipe, of instructions or of a transaction, do not check an account of an
unknown kind (4.16). So its `noOtherOutflows` reads `an account of a known kind that it can withdraw
or close`. Its list ends with `A remote service built this transaction, and nothing checks the
accounts of kinds that the registry does not know`.

`keywords` lists at most 8 words that find the interface besides its verb, such as `earn` for
`vault.deposit`. Each is 1 to 24 lowercase letters or spaces, listed once, and not the verb. Nobody
signs them. A client's command line offers the interface for a keyword, after the verbs that match.

Displays and implementation messages are stored onchain, and messages are
part of each signed text. Write them without articles or filler words: `Create token {inputs.name}`,
not `Create the token {inputs.name}`. Keep every fact that the signer needs: each amount, address,
authority and bound. Each verb is unique in its organization, and no verb is the first words of
another, so `Issue {inputs.amount} {inputs.mint}` and `Mint collectible {inputs.name}` do not clash.

The compiler and the CLI's lint enforce four rules on the signed text. Lint fails on any of them.

1. **Display coverage.** Each input is in the display, has a source that the client fills (4.21),
   is a signer, or is optional. A client then has a place for every value. `publish` enforces it
   too, so the registry refuses such an interface. It tests only that a source entry exists.
2. **Message coverage.** Each implementation's message prints each input that can change what the
   transaction does. A fully checked text states no guarantees, so a postcondition that names an
   input does not show it. A signer, an input that `applies` pins or requires absent, and an input
   that states `"affects": false` are exempt. The key that signs is the signer input, or the outer
   program fixes it, such as a bunker's vault or a multisig's vault 0. A flow's steps each sign their own message, and a read signs
   nothing, so neither needs it. `"affects": false` marks an input that changes no value, such as
   `multisig.propose`'s `lookupTables`. It is input flag `4`, and a minor version can add it. The
   compiler checks this rule (`sdp_intents_spec::message_coverage`). `publish` checks it again
   against the interface version that the implementation's range starts at, so an approval policy
   never approves a version that breaks it.
3. **Unambiguous message** (`ambiguousTemplate`). Each value ends where a reader can see it end
   (`sdp_intents_spec::unambiguous`). The text after a value starts with a space or punctuation,
   never with a letter, a digit, `.`, `_`, `/`, `@` or `-`. No value follows another, except a
   nested block. A comma never follows a list, and ` (` never follows an address. Each `[...]`
   segment starts with words that the text after it does not start with. An optional list needs
   its own segment. A nested intent ends the template, outside any optional segment.
   The compiler checks these boundaries for each implementation, and `publish` checks them again.
4. **Round trip** (`notInjective`). The CLI's lint renders 48 sample intents of each
   implementation and reads each value back from the text (`sdp_intents_render::parse`). The
   samples hold book labels and strings with separators, quotes and template words, empty values,
   and the bounds of each integer type. Kani proves that an amount of up to 3 digits with up to 4
   decimals, and a string of up to 4 bytes, read back from their printed forms
   (`crates/render/src/proofs.rs`).

**Implementation, builder.**

```json
{
  "spec": "sdp-intents@2",
  "kind": "implementation",
  "id": "chewing.glass/token2022.transfer",
  "version": "1.0.0",
  "cluster": "mainnet",
  "implements": "chewing.glass/token.transfer@^1",
  "applies": [{ "account": "{inputs.mint}", "owner": "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb",
                "withoutExtension": "transferFeeConfig" }],
  "message": "transfer {inputs.amount} {inputs.mint} from {inputs.from} to {inputs.to}[; memo {inputs.memo}]",
  "recipe": {
    "kind": "program",
    "program": "Tk22pBzCsdH4AcUTTfqRgUAfNufH5frak16PuJUZxHp",
    "accounts": [
      { "name": "mint", "address": "{inputs.mint}" },
      { "name": "from", "address": "{inputs.from}" },
      { "name": "to", "address": "{inputs.to}" },
      { "name": "source", "address": { "ata": { "owner": "{inputs.from}", "mint": "{inputs.mint}", "tokenProgram": "TokenzQd…" } } },
      { "name": "destination", "address": { "ata": { "owner": "{inputs.to}", "mint": "{inputs.mint}", "tokenProgram": "TokenzQd…" } } }
    ],
    "data": [
      { "value": "bd1c9adb8ca2623c", "encoding": "hex" },
      { "value": "{inputs.amount}", "encoding": "u64le" },
      { "value": "{inputs.memo}", "encoding": "borsh" },
      { "value": "{builder.bumps}", "encoding": "borsh" }
    ]
  },
  "postConditions": [
    { "invokesOnly": ["TokenzQd…", "ATokenGP…", "MemoSq4g…"] }
  ]
}
```

1. `message` is the template that the signer reads. A builder returns no message.
2. The implementation derives the ATAs, so the builder gets every account in its first round.
3. An implementation adds postconditions to the interface's, and cannot remove one.
4. An implementation id names the operation, not the recipe. One builder program can serve several.
5. `"outputs": { "shareMint": "shareMint" }` binds an output that the builder returns to an account,
   as a static or remote recipe does. The service then knows the output before the build.

**Landed outputs.** An interface can declare `landedOutputs`: values that an intent reports after
its transaction lands, such as the shares that a deposit minted. The implementation states each
event's borsh layout in `events`, and binds each landed output in `landed`.

```json
"events": {
  "WithdrawResultEvent": {
    "program": "KvauGMspG5k6rtzrqqn7WNn3oZdyKqLKwK2XWQ8FLjd",
    "fields": [["sharesToBurn", "u64"], ["availableToSendToUser", "u64"],
               ["investedToDisinvestCtokens", "u64"], ["investedLiquidityToSendToUser", "u64"]]
  }
},
"landed": {
  "sharesBurned": { "event": "WithdrawResultEvent", "field": "sharesToBurn" },
  "assetsPaid": { "event": "WithdrawResultEvent", "field": ["availableToSendToUser", "investedLiquidityToSendToUser"] }
}
```

| Binding | Value |
| :-- | :-- |
| `{ "event", "field" }` | The sum of the field over every matching event, such as one `withdraw` for each reserve. A list of fields adds up. |
| `{ "delta": { "owner", "mint", "direction"? } }` | How much the owner's balance of the mint grew, or shrank, from the transaction's token balances. For a program that emits nothing. |

1. A field type is an integer, `bool`, `address`, `string`, or `bytes`. A binding names a field
   by its name, and each field that it names is an unsigned integer. The discriminator is Anchor's,
   `sha256("event:<Name>")[..8]`.
2. An event counts only when its layout's program emitted it: a `Program data:` log line while the
   invocation stack shows that program, or an `emit_cpi` inner instruction from the program to
   itself whose first account is its event authority. RPC truncates logs at 10 KB, and never inner
   instructions. A body that does not fit its layout whole fails.
3. Events count by the intent's span of instructions, so each intent of a packed transaction reads
   its own. A balance change reads the whole transaction, so it is absent when the transaction
   holds other intents.
4. A landed output is an accounting value that nothing onchain checks. Lint refuses it in a
   postcondition, an `applies` hint, or a plan's message. A missing event leaves it absent with a
   reason (`unbound`, `noEvent`, `truncated`, `noBalance`, `opposite`, `shared`), never zero.
   Under truncated logs, a log-line event, or no event, leaves every event binding `truncated`,
   because a second event can be missing.

`POST /v1/landed` takes `{ signature, plan }` and returns each intent's outputs and absences, or
`notFoundYet` while the RPC does not hold the transaction. `continue` reads each step's transaction
once when it lands, keeps the result in `progress`, and returns it as `landed`.

**Implementation, static.** An SPL Token transfer needs no builder:

```json
"recipe": {
  "kind": "static",
  "accounts": [
    { "name": "rentPayer", "address": "{payers.rent}", "writable": true, "signer": true },
    { "name": "from", "address": "{inputs.from}", "signer": true },
    { "name": "to", "address": "{inputs.to}" },
    { "name": "mint", "address": "{inputs.mint}" },
    { "name": "systemProgram", "address": "11111111111111111111111111111111" },
    { "name": "tokenProgram", "address": "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA" },
    { "name": "source", "writable": true, "address": { "ata": { "owner": "{inputs.from}", "mint": "{inputs.mint}", "tokenProgram": "{accounts.tokenProgram}" } } },
    { "name": "destination", "writable": true, "address": { "ata": { "owner": "{inputs.to}", "mint": "{inputs.mint}", "tokenProgram": "{accounts.tokenProgram}" } } }
  ],
  "instructions": [
    { "program": "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL",
      "accounts": ["rentPayer", "destination", "to", "mint", "systemProgram", "tokenProgram"],
      "data": [{ "value": "01", "encoding": "hex" }] },
    { "program": "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
      "accounts": ["source", "mint", "destination", "from"],
      "data": [
        { "value": "0c", "encoding": "hex" },
        { "value": "{inputs.amount}", "encoding": "u64le" },
        { "read": { "account": "{accounts.mint}", "owner": "Tokenkeg…", "offset": "44", "length": "1" } }
      ] }
  ]
}
```

**Response.** Every call to `POST /v1/intents` and `continue` returns the same shape (4.19):

```json
{ "progress": { "…": "a JSON object that the caller stores and sends back" },
  "steps": [{ "name": "1", "state": "current" }],
  "next": { "kind": "sign", "land": "inOrder", "then": "done", "steps": [{ "signs": "transaction", "message": "…", "transaction": { "…": "…" } }] },
  "rpcCalls": { "getMultipleAccounts": 1, "simulateTransaction": 0, "getLatestBlockhash": 1 } }
```

`steps` gives each step's state: `done`, `current`, `pending`, or `stopped`. A `sign` whose `then`
is `done` ends the request once its transactions land. `rpcCalls` counts the RPC requests of this
call.

**The loop.** `continue` is `POST /v1/intents/continue`.

| `next.kind` | The caller | Then calls |
| :-- | :-- | :-- |
| `build` | Builds `spend`, a shielded statement, with its own wallet or custody (4.17) | `continue` with `{ progress, built }` |
| `sign` | For each step: renders `message` from the transaction with its own verifier (4.6), shows it, signs what `signs` names, and sends as `land` says | Nothing when `then` is `done`. Otherwise `continue` with `{ progress, signatures: [<one entry for each step, in order>] }` |
| `send` | Sends `transactions` as `land` says. Not built: only the digest and message rails use it. | `continue` with `{ progress }` |
| `wait` | Shows `message`, and waits until `until` holds or until `checkAfter` | `continue` with `{ progress }` |
| `done` | Shows `message`, and drops `progress` | Nothing |

```ts
let answer = await post("/v1/intents", request);

while (answer.next.kind !== "done") {
  await store.save(answer.progress);             // before the caller acts on next
  const { progress, next } = answer;

  if (next.kind === "build") {
    const built = await wallet.build(next.spend);                 // the caller's own wallet or custody
    answer = await post("/v1/intents/continue", { progress, built });
  } else if (next.kind === "sign") {
    for (const step of next.steps) await verifier.check(step);   // over the signer's own RPC
    const signed = await wallet.signAll(next.steps);              // one approval for all steps
    await land(signed.transactions, next.land);                   // the caller's RPC, or a Jito bundle
    if (next.then === "done") break;
    answer = await post("/v1/intents/continue", { progress, signatures: signed.signatures });
  } else if (next.kind === "send") {
    await land(next.transactions, next.land);
    answer = await post("/v1/intents/continue", { progress });
  } else {
    await sleepUntil(next.checkAfter);
    answer = await post("/v1/intents/continue", { progress });
  }
}
```

| A step's `signs` | The signer signs | Its entry in `signatures` |
| :-- | :-- | :-- |
| `transaction` | `transaction` | Optional. It lets the service find the transaction sooner. |
| `digest` | A ring spend's 32-byte digest, on the anonymous rail (4.17). Not built. | The signature, which the proof needs. The next answer is a `send` of the proved spend. |
| `message` | The message itself, for a wallet of 4.7. Not built. | The signature. The next answer is a `send` of the wallet's approval, then a `wait` for its threshold. |

The service holds no key, sends nothing, and calls no wallet. The caller sends through its wallet,
its own RPC, Jito, or a fee payer service such as Kora. A call that fails changes nothing, and the
caller sends the same `progress` again.

**Sign.** A `sign` holds every step that the caller can sign now. This document calls a step's
content a plan.

```json
{
  "kind": "sign",
  "land": "inOrder",
  "steps": [{
    "signs": "transaction",
    "message": "chewing.glass/token2022.transfer@1.0.0\n\ntransfer 100 2b1kV6… from 7xKX… to 9aBc…\n\nRent: up to 0.00203928 SOL from KoRa…\n\nFee: 0.000015 SOL from KoRa…\nNetwork: Mainnet",
    "intents": [{ "display": "Send 100 PYUSD to 9aBc…", "digests": { "…": "…" }, "builder": { "program": "2gMF…" }, "verify": 0, "span": { "start": 2, "end": 4 } }],
    "signers": [{ "address": "KoRa…", "role": "payer:fee" }, { "address": "7xKX…", "role": "input:from" }],
    "priorityFeeLamports": "5000",
    "instructions": [{ "programAddress": "…", "accounts": [{ "address": "…", "role": 1 }], "data": "…" }],
    "computeBudget": { "unitLimit": "61000", "loadedAccountsDataSizeLimit": "131072", "heapSize": "32768" },
    "transaction": { "version": 1, "messageBytes": "gQIA…", "lastValidBlockHeight": "289104452", "presigned": [] },
    "simulation": { "unitsConsumed": "62646", "unitsByInstruction": ["28851", "…"] }
  }]
}
```

1. `message` is what the signer reads and the transaction proves. Blank lines separate sections.
   The first line names the implementation and exact version, without a field prefix.
   Each implementation belongs to one interface, so the text omits the interface.
   `begin_intent` takes only the interface version that the implementation's range resolves to
   under the head, so the implementation line also fixes the interface version.
   The organization name comes from its registry account. The outcome follows the implementation line.
   Each intent retains its own implementation line when a transaction contains several intents.
   `Checked:` lists guarantees before instructions. An external builder permits program checks instead of instruction reconstruction.
   `Builder:` names an external builder. `Rent:` states a nonzero rent cap.
   `Fee:` states the total transaction fee, including the signature fees and priority fee.
   Each names its payer after `from`, unless the payer is the intent's one signer input.
   `Network:` names the network, such as `Mainnet`, or its genesis hash when unknown.
   Relay approvals use `Relay: <amount> to <recipient>` for the exact reimbursement.
   A Bunker authorization adds its nonce and validity window after the network.

   A nested intent, such as a multisig's stored transaction, is a block under the outer outcome,
   two spaces in. It holds its own implementation line, outcome, and `Checked:` line, with no blank
   line, and no field of the transaction that the signer sends. A nested flow holds each step's
   block under its own. Two implementations can render one outcome, so the id line tells them apart.

   A flow adds its `Step:`, `Steps:`, or `Recovery after step:` position after the intent blocks.
   The `Flow:` field names its implementation. The outcome, approval count, and recovery instructions follow on separate lines.
   Template text and input values cannot contain line breaks. Only the canonical renderer adds them.
2. Each `begin_intent` still enforces its transaction expiry.
   The planner reads Clock and adds `validForSeconds`, which defaults to 60.
   Ordinary transaction messages omit a separate text authorization window.
   Bunker messages name their window, `Valid: <date> <from> to <to> UTC`, because the owner signs
   reusable text.
   A fully checked intent states no `Checked:` line. A weaker check, such as guarantees only or a
   remote builder, states one. A nested intent always states one, because its instructions run in a
   later transaction, and only a stored check runs its checks there. A nested flow states its line
   once, and a step states its own only when its checks differ. `Checked: none` says that nothing
   checks them. The signer is an address like any other: the text prints its
   address, or the label of its own book when the book has one.
3. An id, `organization/name@version`, names one document (4.10, rule 6), so the message holds no
   digest and no guarantees.
4. A Ledger signs an offchain message of at most 1,212 bytes, and a wallet of 4.7 signs the
   message, so `prepare` refuses a longer one. Multiple long intents can exceed the limit.
   Long implementation IDs and outcome text share the same message limit.
5. `instructions` is the `EarnVaultInstruction` shape: base58 addresses, numeric `AccountRole`
   values, and base64 data. `transaction.messageBytes` is Solana's wire form.
6. `verify` is the position of the intent's `begin_intent`, and `span` the positions of its built
   instructions (4.6).
7. `prepare` compiles a v1 transaction (SIMD-0385), with the compute unit limit and the loaded data
   size from the simulation. A provider's transaction keeps its own version.
8. A `digest` step holds `digest` in place of `transaction`, and a `message` step holds neither.
   `land` is `inOrder`, or `bundle` with `tipLamports`.

### 4.2 Recipes and the builder ABI

| Kind | Form | Use |
| :-- | :-- | :-- |
| `program` | A builder instruction, simulated | The preferred kind |
| `static` | Accounts and instructions as data | A program with no builder, for an operation unlikely to change |
| `remote` | An HTTP endpoint (4.16) | Offchain search, such as a swap route, or a provider that must sign |
| `shielded` | The statement of a spend in a named privacy protocol (4.17) | A private transfer |
| `flow` | Steps, each an intent of another interface (4.19) | An operation of more than one transaction |
| `read` | Each output computed from the bytes of accounts (4.20) | A point read, such as a token balance |

SDP builders and static implementations stand in until a protocol ships its own builder, and SDP
then deprecates them (4.10).

**Selection.** A UI picks the implementation for an intent with `applies`: at most 4 hints, which
all must hold. An owner hint names an input or an account of the recipe, such as
`{accounts.positionAccount}`, a PDA of the input. `prepare` and `begin_intent` enforce each hint.

| Hint | Form |
| :-- | :-- |
| Owner | `{ "account": "{inputs.mint}", "owner": "…" }` |
| Owner and discriminator | The owner, and data that starts with `"discriminator"`, at most 8 bytes |
| Token-2022 extension | The owner, and `"extension": "transferFeeConfig"` or `"withoutExtension": "transferFeeConfig"`: the account holds, or does not hold, that extension |
| Input present | `{ "value": "{inputs.memo}", "present": false }` |
| Input equals | `{ "value": "{inputs.mint}", "equals": "11111111111111111111111111111111" }` |
| Input not equals | `{ "value": "{inputs.sell}", "notEquals": "11111111111111111111111111111111" }` |
| Input bound | `{ "value": "{inputs.amount}", "atLeast": "1000000000" }`, in base units |

A hint can state a `message`, which a client shows on the input that the hint reads
when the hint fails, such as `the stake program delegates at least 1 SOL`. Nobody signs it.

`implementationsFor` returns each approved implementation with a status: `applies`,
`doesNotApply` (a hint fails), `invalidInputs`, or `unknown`. A `doesNotApply` names the failed
hint's input and message in `failed`. An implementation refuses an optional
input that it does not read.

**Values.** A string that is exactly one reference names a value: `"{inputs.memo}"`,
`"{outputs.shareMint}"`, `"{payers.rent}"`, `"{accounts.vault}"`, or `"{builder.bumps}"`. Any other
string is a literal, and `{{` and `}}` are literal braces.

**Optional segments.** In a template, `[` and `]` enclose a segment that prints only when a value
that it names is present, such as `[; memo {inputs.memo}]`. A segment holds at least one reference
and no other segment, and `[[` and `]]` are literal brackets. Put a value in a segment only when its
absence adds nothing to what runs, such as a memo. An absent value outside a segment prints `none`.

| Address source | Form |
| :-- | :-- |
| Value | `"{inputs.to}"`, `"{payers.rent}"` |
| Static | A base58 literal |
| PDA | `{ "pda": { "program": "…", "seeds": [ segments ] } }` |
| ATA | `{ "ata": { "owner": "…", "mint": "…", "tokenProgram": "…" } }` |
| Account bytes | `{ "read": { "account": "{accounts.vault}", "owner": "…", "offset": "8" } }`: the 32 bytes at `offset` of an earlier account that `owner` owns |

| Segment | Form |
| :-- | :-- |
| Literal | `{ "value": "02000000", "encoding": "hex" }` |
| Reference | `{ "value": "{inputs.amount}", "encoding": "u64le" }` |
| Account bytes | `{ "read": { "account": "…", "owner": "…", "offset": "44", "length": "1" } }`, at most 32 bytes |

Encodings are `u8` to `u128le`, `i8` to `i128le`, `bool`, `address`, `utf8`, `borsh`, and `hex`.
`utf8` writes no length. `borsh` takes every type, and is the only encoding for an optional value
that can be absent. An implementation with an `applies` hint that an optional input is present can
read that input in any encoding, because the engine refuses the intent when the input is absent.
`hex` is for literals only. A discriminator is a literal. The compiler rejects an encoding too small
for the type.

**Limit of the static language.** It has no conditions, loops, variable-length lists, or extension
checks. A reused discriminator with a new meaning passes the simulation, within the postconditions.

**Builder instruction.** The ABI is the `no_std` crate `sdp-intents-spec`. `sdp-intents-builder`,
over pinocchio, writes the results. SDP builders use Anchor v2, which reads arguments as borsh.

1. Accounts: the implementation's accounts, then those of earlier `MoreAccounts` rounds.
   `MoreAccounts` is only for data that the static language cannot read, such as a TLV extension.
2. Every account is readonly, and none is a payer. A built instruction names the rent payer with
   `PAYER_RENT_PLACEHOLDER`, only in a funder slot. No instruction names the fee payer. In hashed
   mode the rent payer follows as the last account, and the library writes its address in place of
   the placeholder.
3. Data: the implementation's segments. `{builder.bumps}` passes the builder's bumps as a borsh `Vec<u8>`.

| Mode | When | Result |
| :-- | :-- | :-- |
| Staged | Stack height 1: only a simulation sends it | The full result in a scratch account, with a `ResultPointerV1` in return data |
| Hashed | Under CPI from `begin_intent` or a wallet | A `HashedReadyV1` in return data: the SHA-256 of the instruction section with the rent payer's address, then the outputs |

The simulation first creates the scratch account, 10,240 bytes that the builder owns, with no key
and no rent.

**Builder library.** One handler serves both modes:

```rust
pub fn build_transfer_v1(ctx: &mut Context<BuildTransferV1>, amount: u64, memo: Option<String>, bumps: &[u8]) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut build = Build::new(ctx.program_id, <BuildTransferV1 as TryAccounts>::HEADER_SIZE, &remaining, bumps)?;
    let Some(hook_accounts) = build.require_accounts(&hook_addresses)? else {
        return Ok(build.finish()?);
    };
    let destination = build.create_associated_token_account_idempotent(to, mint, &TOKEN_2022)?;
    build.transfer_checked(&TransferChecked { destination: &destination, /* … */ })?;
    Ok(build.finish()?)
}
```

1. `require_accounts` returns `None` when the caller did not pass the accounts, and `finish` then
   writes `MoreAccounts`. In hashed mode a missing account is an error.
2. `refuse(code, message)` writes `Refused` in staged mode and fails in hashed mode.
3. `program_address` and `associated_token_address` search for the canonical bump in staged mode,
   and `Ready` returns the bumps in order. In hashed mode each takes the next stated bump, with the
   canonical check of 4.6. A missing, non-canonical, or left-over bump fails the builder. The search
   is in the `offchain` module, which does not compile for Solana.
4. `stated(chosen)` records a choice that the build makes from live state in the same bytes as the
   bumps, and returns the planner's bytes in hashed mode, so the hashed build makes the same choice.
   The planner states the bytes, so a builder checks them against live state and uses them only for
   a choice that another program checks. The Orca builder states the tick array that holds the price
   when the plan is made. It names five arrays around it, and refuses once the price is more than one
   array away (`priceLeftTickWindow`). Whirlpool checks that each array is the pool's.
5. The library's creates (`create_account_funded_by_payer`, its seeded form, and the ATA creates)
   name the rent payer. A builder names it in another program's instruction with
   `Meta::rent_payer()`, in a slot that the implementation declares (4.5). `Build::instruction`
   fails with `PayerOutsideFunderSlot` for the placeholder in a meta that `Meta::rent_payer` did not
   make, or in a role other than a writable signer. The planner and `begin_intent` refuse the
   payer outside a declared or built-in slot. A System create funds the rent-exempt minimum of its
   space, from the rent sysvar.
6. `account::slot` and `token::token_slot` read an account as `Uninitialized`, `Initialized`, or
   `Foreign`. An account that the System program owns with no data is `Uninitialized`, whatever its
   lamports: anyone can send lamports to an address, and an ATA, Anchor, or steel create allocates
   and assigns over them. A builder never asks an account's lamports whether it exists. A System
   create still refuses an address that holds lamports.
7. Code that more than one builder needs is in the library, each part behind a feature, so the
   other builders build to the same bytes. `stated` builds an intent that a builder takes as input
   (`stated-intent`). `token2022` builds Token-2022 transfers and resolves their hooks
   (`token2022`). `refusal::common` holds the refusal codes that several builders return.

**Result layout.** Every type is alignment-1 pod, read in place.

```rust
pub const RESULT_READY: u8 = 1;
pub const RESULT_MORE_ACCOUNTS: u8 = 2;
pub const RESULT_REFUSED: u8 = 3;
pub const RESULT_HASHED_READY: u8 = 4;
pub const PAYER_RENT_PLACEHOLDER: [u8; 32] = *b"sdp-intents/payer/rent\0\0\0\0\0\0\0\0\0\0";

#[repr(C)] pub struct ResultPointerV1 { pub kind: u8, pub account_index: u8, pub offset: PodU32, pub len: PodU32 }
#[repr(C)] pub struct ReadyHeaderV1 { pub num_instructions: u8, pub num_signers: u8, pub outputs_len: PodU16, pub num_bumps: u8 }
#[repr(C)] pub struct InstructionHeaderV1 { pub program: [u8; 32], pub num_accounts: u8, pub data_len: PodU16 }
#[repr(C)] pub struct AccountMetaV1 { pub address: [u8; 32], pub role: u8 }
#[repr(C)] pub struct HashedReadyV1 { pub kind: u8, pub instructions_hash: [u8; 32], pub num_instructions: u8, pub num_signers: u8, pub outputs_len: PodU16 }
```

| Result | Bytes |
| :-- | :-- |
| `Ready` | Header, the outputs in borsh, 32 bytes for each signer, one byte for each bump, then the instruction section: for each instruction, its header, its `AccountMetaV1` entries, and its data |
| `MoreAccounts` | A count, then 32 bytes for each address. At most 4 rounds and 64 accounts. |
| `Refused` | Code length, message length, the code, and the message |

Return data holds 1,024 bytes, so the signers and outputs of `HashedReadyV1` fit in 987. A changed
call is a new instruction, such as `build_deposit_v2`.

### 4.3 Trust

| Recipe | Trusted as |
| :-- | :-- |
| Static | Data in the registry |
| Program | Code, with its upgrade authority |
| Remote | An operator (4.16) |
| Shielded | The spender's client, which builds and proves the spend, within the pool and the assertions (4.17) |
| Flow | Each step as its own recipe. A program or remote flow also trusts its builder or endpoint to pick useful steps (4.19). |
| Read | As its kind (4.20) |

The postconditions and the payer rules (4.5) bound the instructions of every recipe. Outputs and
refusals trust the recipe, except an output that the implementation binds to an account. The
planner and `begin_intent` refuse a build that returns another address for it. The message comes
from the implementation, and the display from the interface.

**No pins.** Trust in an implementation includes its builder's upgrade authority, and a pin would
stop `prepare` at each upgrade. A customer that requires fixed code accepts only builders with no
upgrade authority. The plan records each builder.

### 4.4 Simulation and RPC

The planner runs `prepare` with no IO, and returns each fetch, simulation, and remote call for its
caller to answer. The client answers over RPC. The service answers from an account cache, and
simulates in LiteSVM over it, or with `simulateTransaction` under `--simulate-on-rpc`. LiteSVM runs
every feature, so a feature that the cluster has not activated can change a result.

**Plans.** The planner plans one step of a flow at a time (4.19), and each intent of a step in
order, as one segment. Each simulation runs the earlier segments first. A segment simulates with a
placeholder rent cap, and the planner then writes the measured cap, the only byte that differs from
the landed transaction. The last simulation sets the budget.

**Projected state.** A ring spend can run in one program instruction with the intents after it. Its
proof binds them, so it cannot run first in a simulation (4.17). The planner then starts each
simulation from the state that the spend's public legs leave: each withdrawal adds its amount to the
leg account's token account or lamports, and each deposit subtracts it. The planner derives nothing
from the intents that follow. Only the service's simulator can set that state. `begin_inner_intent`
rebuilds each intent against the real state, so a wrong projection fails the transaction.

**RPC.** Every read goes through the cache. Concurrent reads of one account share one fetch, which
a task of the cache runs, so a request that goes away never leaves it half done. The cache never
stores a failure, and it dates each account from when its read was sent.

1. At start, and then every 30 seconds, the service lists the registry. It follows the
   organizations and indexes, and the programs and fixed accounts that the approved
   implementations name, with their program data. It pins each version account, which never
   changes while it exists. The list routes read that listing through the cache, so no request
   calls `getProgramAccounts`. `/health` answers `ok` once the first listing is read.
2. The planner's first fetch asks for what the recipe needs, every account that it resolved, and
   the clock, which the service does not follow.
3. Each further `read` address level, and each builder round, adds one call.

| Flow | `getMultipleAccounts` | Simulations |
| :-- | :-- | :-- |
| SPL Token transfer | 1 | 1 |
| USDC and SOL transfers in one plan | 2 | 2 |
| Kamino deposit | 2 | 3 |

`simulation.unitsByInstruction` gives each instruction's compute units from the final simulation's
logs, or `null` for a builtin program.

**Bounds.** A request cannot add to the state that outlives it, and cannot spend more than its route
allows. Only the start-up read holds the cache's `Follower`, so a request handler cannot follow,
pin, or list an account.

| What | Bound |
| :-- | :-- |
| RPC calls | Each route has a budget: 200 for a plan, a step, a verify, or `matches`, 60 for a read, and 20 for a lookup. A call past it fails before it reaches the RPC, with `422 rpcBudget`. |
| Requests at once | 64. Past it the router answers `503 busy` at once, and after 90 seconds `504 timeout`. |
| Cached accounts | 256 MiB, least recently read first. The followed and pinned accounts stay. |
| Followed accounts | One websocket for all. 4,096 accounts from the start-up read, which refuses more, and the 64 programs that simulations ran most recently. |
| LiteSVM | A new one after 512 MiB of written accounts. |
| History | An event search reads 2 pages and 20 transactions. A witness search reads 2 pages. |
| Remote answers | 2 MiB (4.16). |
| Private bunker (4.17) | 2 chain reads at once, each at most 10 pages and 200 new transactions of a history that the service keeps, and 4 circuit files streamed at once. |

### 4.5 Signers, payers, and verification

| Signer | Declared in |
| :-- | :-- |
| `input:<name>` | An interface input with `"signer": true` |
| `payer:fee`, `payer:rent` | The plan request |
| `builder` | A builder's `Ready` result: a new account whose key the plan's caller holds |
| `provider` | A provider's signed transaction (4.16) |

The service holds no key, so it signs for no role. A program that signs for its PDA by seeds, such
as a bunker or a Squads vault, refuses a `builder` or `provider` signer. Its new accounts are signer
inputs.

`verify` simulates the final transaction and checks:

1. Each postcondition of the interface and the implementation.
2. `noOtherOutflows`: no balance of a signer input goes down except as a postcondition allows. A
   key's SOL includes the SOL of each account that it can withdraw or close (rule 3).
3. No owner, delegate, or close authority of a signer input's token accounts changes, with no
   postcondition needed. `delegates` and `noDelegate` (4.15) are the only exceptions. No
   authority of a mint, a Token-2022 mint extension, a stake account, a nonce account, a
   program's data account, a buffer, a lookup table, a vote account, or an account kind that the
   implementation declares changes either. The span cannot use a signer input's authority to create a token account that escapes
   it, or to mint past the stated inflows (**New accounts and mints**).
4. The fee payer loses at most the fee, a bundle's tip, the rent cap, and the SOL that an outflow
   postcondition lets it send.
5. No instruction names a payer or a signer input, except as the fee payer, in a funder slot, or
   where the interface requires that signer.

Rules 4 and 5 and `invokesOnly` replace Kora's sponsorship checks and Earn's `sponsoredPrograms`.
An implementation's cluster replaces `assertPlanTargetsCluster`.

**Funder slots.** A funder slot is an account of an instruction that funds an account that the
instruction creates. The funder of a System create and of an ATA create is built in. An
implementation declares every other slot in `funderSlots`, such as Squads'
`proposal_create`:

```json
"funderSlots": [{ "program": "SQDS4ep65T869zMMBKyuUq6aD6EgTu8psMjkvj52pCf", "dataPrefix": "dc3c49e01e6c4f9f", "account": "3" }]
```

`program` is an address or `{accounts.<name>}`, `dataPrefix` is hex, and an absent prefix matches
every instruction of the program. A slot's `"prefund": { "maxLamports" }` bounds the lamports that its
instruction puts above the rent-exempt minimums of the accounts that it creates. Whirlpool funds a
position of 216 bytes as an account of 440 bytes, so its open declares 3,953,280 lamports, the rent of
440 bytes at the highest rate that a cluster charges. The planner counts the prefund as rent, up to
the bound, so the rent cap holds it. The planner and `begin_intent` read the slots from the approved
implementation that they verify, for each recipe that builds a span. A payer that is a signer input
can stand anywhere. A builder places the rent payer with `Meta::rent_payer`, and the library refuses
the placeholder in any other meta, such as one copied from a stored message.

**Account kinds.** An implementation declares the accounts of other programs that hold authorities
in `accountKinds`:

```json
"accountKinds": [{ "name": "Squads multisig", "owner": "SQDS4ep65T869zMMBKyuUq6aD6EgTu8psMjkvj52pCf",
                   "discriminator": "e07479ba44a14fec", "authorities": [{ "offset": "40" }] }]
```

A kind matches an account of `owner` whose data starts with `discriminator`, and is `dataLength`
bytes long when the kind states it. Each authority is a 32-byte key at `offset`. A `tag` in hex
sits before the key, and the key is set only when the tag is there. Rule 3 keeps the tag and the key
of each authority that names a signer input.

**Threats.** A malicious approved implementation can declare a slot in any program, so a payer can
stand where a program takes its lamports. The rent cap still bounds what the rent payer loses, and
rule 4 bounds the fee payer to the fee and the rent cap. So a slot spends at most rent. A missing or
wrong kind loses only defense in depth. `begin_intent` still rebuilds the recipe, which is the
primary check, and the other postconditions still hold.

**Bunker texts.** A bunker text holds no hash that its owner cannot review, so the text alone names
one operation:

1. A string or a label that is not a plain token prints in quotes (**Rendering**). The compiler
   refuses a message whose values can run together, and one that leaves out an input that can change
   the transaction. The lint reads sample texts of each implementation back (4.1, rules 2 to 4).
2. The fee payer and the rent payer show when they are not the signer (4.1, note 1).
3. The interface version follows from the implementation line and the interface's head (4.10).
4. A builder value that shapes the instructions is rebuilt from the chain, or the text prints it,
   such as a Whirlpool deposit's plan price.
5. A token relay fee moves between the associated token accounts of the printed mint and recipient.
6. The order of the accounts changes nothing that the registry compares.

History renders a text that states `Commitment v1:` with the rules from before quotes. It renders a
text from before that line with the legacy rules when only they match the owner's signature.

**CLI signing assurance.** A provider simulation can become stale before settlement.
The signer supplies the original request independently of the plan and opts into simulation-only signing with a local flag.
The RPC can fail or provide false simulation results. A failed simulation blocks signing. A false result can conceal the provider's proposed effects.
An address book can appear only for the reviewer selected locally from the transaction's signers.

**New accounts that sign.** Some operations create an account whose address must sign, such as
Pump.fun's `create_v2` mint and Metaplex Core's `CreateV2` asset. The interface names the account as
a signer input, such as `token.launch`'s `mint`. Under a wallet whose PDA signs by seeds, every
signer input other than the PDA is a new account:

1. The planner records each signer input of the interface, by name, with whether its account held
   lamports or data before the transaction. `CheckCall` marks exactly these inputs as signers of the
   outer call, never the PDA, and never from the built instructions' flags. It refuses an input whose
   account existed or that is the fee payer, so the key cannot be one that the caller controls some
   other way.
2. A bunker's caller generates the key, puts its address in the input, and co-signs the final
   transaction. The signed step lists `signers`: the fee payer as `payer:fee`, and each new account as
   `input:<name>`. The list is information only. A client signs only with keys that it generated for
   the request, for signers that the message requires, and only a transaction that runs the approved
   vault alone: the `open` of its bunker for the owner, and one execute with the text signature that
   the client approved (`sign_new_accounts`). The local wallet signs a relay as its fee payer alone.
   It sends a co-signed relay only with the caller's `bunkerText`, the owner, the vault and that
   signature, and checks the same rule.
3. A relay signs only as the fee payer. Kora pays the network fee of each signature, so the text's
   relay fee is the quote times the signer count. The count includes the write of the signature
   buffer when the owner's signature does not fit the execute. The service and the wallet's review
   decide that with one function (`unsigned_signature_placement`). The service does not submit a relayed step with a
   new signer. It answers the transaction, and the caller signs as the new key and sends it to
   `POST /v1/bunker/relay` with `signatures`. The gateway checks each signature before Kora signs.
4. A Squads proposal names Squads' ephemeral signers (4.7.1).
5. Onchain, a program that runs an intent as its PDA (`sdp-intents-inner-intent`) lets a key other
   than the PDA sign the span only when its account is new before the span: no lamports, no data,
   and owned by System (`FreshAccount`). A relayer's fee payer holds lamports, so its signature
   never reaches the intent, and only the PDA or a new account pays the span's rent. `begin_inner_intent`
   also refuses a builder's signer that is a payer, and lets a payer that is no signer input sit
   only in a funder slot that funds only rent (F33), as `begin_intent` does.
6. A relayer reads a relay with `Relay::parse`, which refuses the fee payer as a signer or a
   writable account outside the places where the relay program takes a payer: an `open` payer, a
   paid execute's payee, each check's fee payer, a ring `register` payer, and the ring's payer of
   each private spend (`PAYER_SLOTS` in `sdp_intents_check_call::relay_payer`). The Kora gateway,
   the local wallet and the verifier module all read relays so, and a test of the ring program
   fails when a program's `Accounts` struct takes a payer that the table does not name. The ring
   program passes an outer signature only to the ring's payer.

A malicious service can name another address as a new account. The owner's text shows the address,
and the client's key cannot sign for it. A key that the client generated signs only a transaction
that runs the owner's approved text, and nothing else. So the service cannot use the key to create
the account for someone else.

**Authority over SOL.** A key can take the lamports of an account that it can withdraw or close:
a nonce account's authority, a stake account's withdrawer, a token account's close authority or,
with none, its owner, a program's data account's or a buffer's upgrade authority, a lookup table's
authority, a vote account's withdrawer, and a Token-2022 mint's close authority. A declared kind
does not say which of its keys can, so each of its set keys counts. An outflow bound,
`noOtherOutflows` and a payer's bound limit the change of the key's lamports and the SOL of those
guarded accounts together, less the amount of a native token account, which the token guards
bound. So the span cannot move a signer's SOL out through a nonce withdrawal, a stake withdrawal,
or a close to another key. An inflow bound limits the key's own lamports, because SOL that moves
between its own accounts arrives nowhere. A token account that a `closes` names is in no sum: its
own guard requires no lamports, and its owner's bound rises by them.

**New accounts and mints.** The guards come from the accounts that the span can write, not from
what the instructions claim to do:

1. A guarded account that holds nothing before the span can end as a token account: one with no
   lamports, a System account with no data that does not sign, or a blank token account. If it
   ends owned by a signer input, it has no close authority, and no delegate unless a `delegates`
   of that owner and mint names it, for at most its `max`. If it ends owned by another key, it is
   not the associated token account of a signer input under either token program. A blank
   account of a signer input keeps that owner. An inflow's new account has its own stricter guard.
2. A mint whose mint authority is a signer input before the span, or a new mint whose authority is
   one after it, ends with a supply of at most its supply before plus the inflows of that mint
   that the postconditions state.
3. An authority guard of a native kind passes when the account closes, because the SOL rule counts
   where its lamports go.

The rule reads the authority before and after the span, not during it. A new mint that a signer
input controls in the span and passes to another key before the span ends has no supply ceiling.

**Assertions.** The registry checks the postconditions onchain. `sdp-intents-guards` builds the
guards and evaluates them, so the planner, `begin_intent`, a program's `begin_inner_intent`, and
`end_intent` share one evaluator.

1. The guarded accounts are those that a built instruction names writable, the fee payer, and
   those that the span names readonly and another instruction makes writable. A transaction makes
   an account writable in every instruction, so the span can write those too.
2. Before the built instructions, `begin_intent` writes the guards to the fee payer's intent
   scratch account, the registry PDA of `"intent_scratch"` and the payer. Each guard holds its value before the span:
   a lamport floor of one account or of a key's SOL, a token amount floor, a supply ceiling, the
   rules of a new account, or the bytes of a field that must keep its value. The fields are a
   token account's owner, delegate, and close authority, the authority fields of a mint and its
   Token-2022 extensions, a stake account, a nonce account, a program's data account, a buffer, a
   lookup table, or a vote account whose authority is a signer input, and the tag and key of a
   declared authority that a signer input holds, at any offset (rule 3). `begin_intent` accepts
   only the payer's PDA as the scratch account. `begin_inner_intent` also accepts a new account
   that signs: no lamports, no data, and owned by System. A plain System create makes it,
   so a wallet that signs the transaction can never be the scratch account that `end_intent`
   closes to the payer.
3. `end_intent` comes right after the built instructions. It returns the scratch account's rent to
   the payer, then fails unless each value moved within its bound. A new ATA holds at least its
   inflow, its owner, and no delegate or close authority. A System account that exists and signs
   in the span keeps its owner and its data length, so the span cannot assign it to another
   program or allocate it with the key's signature. The payer's lamports are read before it funds
   the scratch account and after the refund, so no bound counts that rent.
4. No built instruction names the scratch account, so only the registry writes it. A begin call
   refuses a scratch account that a begin call of the same slot wrote, so its bytes always come
   from that call. The header records that slot. A scratch account from an earlier slot belongs to
   a transaction that ended, so the next begin call at the PDA closes it to the payer that its
   header records, with no guard evaluation, and creates a new one. The account exists only
   between the begin call and `end_intent`, so a second segment of the payer creates it again, and
   one that is still open stops the next one for the rest of its slot. The signer's verifier refuses a
   `begin_intent` or an `end_intent` that names another scratch account than the fee payer's PDA.
5. The rent cap is the rent-exempt minimum of each account that the simulation shows as new, with
   the prefund that a funder slot declares, and no more than the rent payer loses in the simulation,
   less its fee. Another signer, such as an
   owner that a program charges, can fund a new account. The cap is in `begin_intent`'s data and
   in the message.
6. The guards need `begin_intent`, so an intent without `verifyIntent` has no guards, and its
   postconditions hold only in the simulation.

A guard bounds one account, so a token flow is bounded on one account of its owner.

**Closed accounts.** `closes { from, mint }` states that each token account of `from` of `mint`
closes in the span. `token.close` and `token.transferAll` use it, because they move a whole
balance that no input states.

1. A closed account holds nothing. Its guard requires zero lamports, and no amount or authority
   check, because the account has no fields left.
2. The lamport guard of `from` rises by the lamports of the accounts that close, so their rent
   must come back to `from`.
3. `noOtherOutflows` leaves the closed accounts to their `closes` guard.
4. An inflow above zero to an owner and a mint that a `closes` names cannot hold, so the planner
   refuses the plan.
5. `end_intent` and the planner read any token account that the span closed (no lamports, or
   no data) as a zero balance, for every token guard. A closed account meets an outflow bound when
   ending at zero does, and never meets an inflow above zero. Its authority guards do not apply,
   because the account has no fields left.
6. A flow cannot promise `closes`, because a flow that stops after a step has not closed the
   account. A step's `closes` counts as an outflow with no bound.

A `read` segment, such as the balance at byte 64 that `token.close` burns, is read again by
`begin_intent` when the transaction runs. A balance that changed after the plan builds other bytes,
so `begin_intent` fails with `WrongInstruction`, and nothing moves. With `verifyIntent` off, the
transaction carries the planned amount, so it burns or sends that amount or fails.

**Rendering.** The message is restricted ASCII on one line (4.1, note 4). It names a token by mint
address, because anyone can name a token "USDC", unless the signer's own book labels it. It renders
an amount in decimal units. The display can use token symbols.

A string or a book label prints as it is when it is a plain token: letters, digits, `.`, `_`, `/`,
`@` and `-`, and not `none`. Any other string or label prints in quotes, with `"` and `\` escaped,
such as `"Bonk Inu"`. So each value ends where its token or its quotes end, and no value can hold
the words of the template around it. An absent value prints `none`. Empty bytes print `""`.

**Names.** An implementation can name addresses that it derives, so that the message prints a label
beside a base58 address, such as `<address> ("multisig vault 0")`. Each entry of `names` is an
address, a `pda` or an `{accounts.<name>}`, and a label template that names only inputs:

```json
"names": [{ "address": { "pda": { "program": "SQDS4…", "seeds": ["multisig", "{inputs.multisig}", "vault", 0] } },
            "label": "multisig vault 0" }]
```

Each renderer, the registry included, derives each address itself and prints the label for an
`address` value that equals it, so a label comes from the approved document. The outer message's
names also apply to each nested message.

**Labels.** A signer's book names addresses that no recipe derives, such as `USDC` or `Treasury`. A
label that another party can change is an attack on the signed text: a swap's publisher could
relabel a worthless mint `USDC`. So the two uses stay apart:

1. A user's book is the only source of labels in a message. Its labels apply to every message that
   the signer reads, nested ones included, ahead of the implementation's names. So a member's vote
   reads `transfer 1 SOL from treasury to Coinbase`, where `treasury` replaces "multisig vault 0".
2. An organization's list only suggests values to UIs. An interface names one in `suggestions`, and
   an input names a kind of entry in `labelKind`, such as `"labelKind": "vault"`. No message prints a
   list's labels. A plan request's `displayLists`, and a history page's `lists`, name the lists of
   the organizations that the person chose. The service then prints their labels in each display,
   after the signer's own, so a title reads `Send 1 USDC to Coinbase`.

A book and a list are the registry's `LabelsV1` account, at `"labels"`, the owner, and the SHA-256 of
the name. A user's book has the empty name. A book holds each address once and each label once, in
any case, so `BNKR` and `bnkr` are one label. A label is at most 30 printable ASCII characters
without `|`, `{`, or `}`, so it is shorter than any address. A kind is lowercase letters, digits, and
`.`.

**A book label stands alone.** A label of the signer's book prints in place of its address, such as
`transfer 1 BNKR from "my vault" to solflare-main`. Any other label prints beside its address. Three
rules make a book label name exactly one address:

1. Labels come only from the book of the signer who reads the text. The registry accepts only the
   book of a signer input. A bunker accepts only its vault's book. The CLI takes the book of the
   reviewer that it selects from the signers.
2. A book holds each label once, in any case. The registry refuses an add of a label that another
   address holds. The planner refuses a book that holds one label twice, and the registry refuses
   two hinted entries with one label. Only a book from before this rule can hold them.
3. `check_label_for_address` refuses a reserved label: `none`, `your vault`, `SOL` for any mint
   other than native SOL, and an own label for any address other than the book's owner. An own
   label is `Vault <n>`, which a bunker writes when it adds vault `n`, or `my vault`, which `open`
   wrote before vaults had indexes. A label is shorter than an address, so it cannot read as one.

**`my vault` names the signer.** The registry's writes, its builder and the CLI's lint refuse `my
vault`, in any case, for any address other than the owner of the book or list. The renderer prints
such an entry of an older book as its address, and never prints an implementation's `my vault`. So
`my vault` in a signed text names the signer: for a bunker, its vault. `open` now labels vault 0
`Vault 0`, which names the signer in the same way.

So an attacker can make a text name the attacker's address by a trusted label only with a
`labels.add` that the signer signed. That text prints each address that the book does not hold in
full. An implementation's name prints beside its address, so it never reads as a book label. A
relabel after a signature cannot move the signature to another address: the bunker renders the text
with the book as it is when the text runs, and a transaction signature commits to its instructions.

`chewing.glass/labels.add` writes a book. Its inputs are the owner and three arrays of one length: the
addresses, the labels, and the kinds. Its message prints each address that the book does not hold in
full: `label EPjF…Dt1v (in full), … as "USDC", …`. Copying a list into a book is a snapshot, so the
list's later edits never reach the book.

A plan request names the signer's book in `labels`. The planner and a signer's verifier render with
every entry of the book, and an entry whose address the text never prints changes nothing. Each entry
whose label the text holds becomes a hint, the entry's index. `begin_inner_intent` takes the book and
the hints and builds the same names, so it renders the same text. A label that appears by chance
costs a hint and changes no text. The book costs its
address twice, as an account and in the data, and each label 2 bytes. A label of 4 characters in
place of an address saves about 40 bytes of the text.

### 4.6 Verification in the transaction

Each intent is one segment:

```
[begin_intent] [built × N] [end_intent]
```

`begin_intent` is an instruction of the registry program, top-level, before its span.

- Accounts, readonly but the scratch account: the instructions sysvar, the payers, both indexes,
  both version accounts, the fee payer's scratch account, the System program, the implementation's accounts, a
  builder's extra accounts, and the guarded accounts. A flow step adds the flow's implementation
  version as the last account.
- Data: the intent, the builder's roles, the outputs, the implementation's bumps, and the builder's
  bumps, each a borsh `Vec<u8>`. Then the layout: the rent cap, the counts of guarded accounts and
  built instructions, whether `end_intent` follows them as a borsh `bool`, and the expiry. Then a flow step's context, as a
  borsh `Vec<u8>`: its position and the flow's intent, with each input that the step does not
  show blanked (4.19).

`begin_intent` refuses an output or a count that differs from what it derives, any call after the
expiry, and a step that is not its flow's. It checks:

1. The registry owns both indexes and both version accounts, and they name the intent's documents.
   The version is approved, and so is a flow step's flow. The `applies` hints hold.
2. Each account of the implementation resolves to the account at its place.
3. Static recipe: it builds the instructions once and compares each with its place in the span,
   byte for byte.
4. Program recipe: it calls the builder in hashed mode with the rent payer, serializes the span as
   it is, and compares the hash. Nothing maps back, so an owner can also pay the rent. Each output
   that the implementation binds must be the address of its account.
5. Remote recipe: it checks the assertions and each built program against `invokesOnly` (4.16).
6. It builds the guards from the postconditions and the guarded accounts as they are at that
   point, requires `end_intent` with the fee payer's scratch account right after the span, and
   writes the guards to the scratch account (4.5). It writes no text there.
7. Each account's signer flag in the sysvar is the one of the union of its roles in the span. A
   signature that another instruction raises fails, because the span could use the key's authority
   and no postcondition of the intent bounds it. A raised write makes the account guarded (rule 1
   of the assertions).
8. Each intent output's witness builds the instructions that the output hashes (4.7).
9. A step of a flow: the step's intent holds no flow field. `begin_intent`'s data carries the flow
   context: the step's position, with bit `0x80` set for the recovery after that step, then the
   flow's intent. The flow's implementation version is the last account. With
   `check_step_binding` in `spec`, it checks that the flow's intent names that implementation, that
   the flow names this step's interface and implementation at that position, and that each step
   input equals what the flow binds from its own inputs, payers, or literals. The signer's
   verifier runs the same check.

A span that runs past the transaction fails, and so does a span that holds a registry instruction
that checks intents (4.10). A state change between `prepare` and landing fails the transaction.

**Bumps.** Only the canonical bump is supported, and the plan states the bump of each PDA and ATA.
`begin_intent` derives each address with one SHA-256, and checks that the hash is off the curve and
that the hash of each higher bump is on it, about one extra pair. Any other bump fails the plan, and
the signer's verifier refuses it (`NonCanonicalBump`). A search costs 1,500 compute units for each
bump that it tries.

**Cost.** `begin_intent` reads the registry's documents without the checks of `parse`, which
`publish` already ran. It builds the implementation's instructions once, and the guards with their
values before the span. In LiteSVM, an SPL Token transfer to a receiver without an ATA costs 52,500 to 60,700
compute units and 1,017 bytes in all: `begin_intent` 37,000 to 39,200, the scratch account's
creation included, and `end_intent` 1,863. The range comes from the address searches of new keys.

**Signer.** A signer renders the message, the flow part included, from the transaction and the
registry, never from the service. The planner's `verify_transaction` does it with no IO,
`Client::verify_message` over RPC for any transaction version, and `@sdp/intents-verifier` in
WebAssembly against the signer's own RPC. A legacy or v0 fee is the unit price times the limit,
rounded up. Each instruction outside every span shows as unverified.

**Limits.**

1. Without `verifyIntent`, an intent has no onchain form and no guards, and the signer trusts the
   service for the instructions. Without `assertions`, the postconditions hold only in the
   simulation.
2. Outputs trust the builder.
3. A step of a program or remote flow proves its own intent. Its flow part proves only which flow
   picked it (4.19).

### 4.7 Onchain execution

A multisig wallet with a PDA vault can run static and program recipes, and static flows. Its signers
approve the message once, in place of a transaction. `execute` verifies the supplied instructions, signs with the vault, and checks the postconditions. A compromised SDP API can
then propose, and cannot move more than the postconditions allow. clear-msig
(`github.com/ChewingGlass/clear-msig`) is prior art.

For a static flow, the wallet stores the approved outer intent, and anyone calls `execute_step` to
run the next step (4.19) with no further approval. A remote recipe and a program or remote flow
have no onchain form. A builder upgrade between approval and
execution changes what runs, within the postconditions. The wallet must not enable CPI Guard,
because a PDA signs only by CPI.

**`begin_inner_intent`.** `begin_intent` reads only top-level instructions. A program that signs an
intent's instructions for a PDA, such as the ring program of 4.17, calls `begin_inner_intent` by
CPI with the built instructions as data, each account an index into its own accounts, and the other
arguments of `begin_intent`. It is the only intent endpoint that a program calls by CPI, and it
checks static and program recipes. It fails at the top level of a transaction, and it refuses a
registry intent instruction among the built instructions, as `begin_intent` refuses one in its
span. Its eight fixed accounts are the fee payer, the rent payer, the
two indexes, the two versions, the scratch account and the System program. The scratch account is
the fee payer's PDA or a new account that signs. The call always writes the guards and the intent's
part of the text to the scratch account, because return data holds at most 1,024 bytes and a text
can be longer. The last argument is the output policy: it allows or refuses a witness of an output
that nothing checks. The calling program picks it from its own state, never from the request. The
caller runs the instructions, then calls `end_intent`, which evaluates the guards and closes the
scratch account to its payer. No built instruction may name the scratch account. A built signer
must be a payer, a signer input, or an account that the builder creates.

**Bunker.** A bunker (`programs/bunker`) is the simplest such wallet. Its one owner signs text in
place of transactions, and a browser wallet shows the text as it signs. Each vault, a PDA
with no data at `["vault", bunker, index]`, holds funds, and anyone sends and pays.

```
[bunker.execute { vault_index, relay_fee, invocation, issued_at, lane, nonce, envelope, signature }]
```

1. The bunker expands the compact invocation. It reads the document IDs from the supplied registry version accounts.
2. The bunker calls `begin_inner_intent`, which checks the recipe, approvals, outputs, witnesses,
   and instructions. The registry renders the intent's part of the text into the scratch account
   of the relayer, the check's fee payer, and verifies no signature.
3. The bunker reads the part from the scratch account that it passed to `begin_inner_intent`. It
   adds the suffix and the off-chain message header of the envelope, and verifies the owner's
   signature over the full text. The scheme comes from `BunkerV1.owner_kind`, never from the
   request. The signature is a kind and opaque bytes, and only the module of the kind in
   `sdp-intents-owner-schemes` reads the bytes.
4. After a blank line, the suffix names the rent that the vault pays when it pays any (`Rent:`),
   a relay's fee (`Relay:`), `Vault: <index>`, `Network: <cluster>`, `Nonce:`, and `Valid:`, one
   per line. The nonce derives from the bunker's address, so the text names the bunker without a
   line of its own. The index fixes the vault, so a text runs only from the vault that it names.
   The rent line names the vault as the registry's part does: by the label of the hinted entry
   of the vault's own book that names the vault, or else by its address. The planner hints that entry.
   The bunker reads the nonce from its state. The nonce moves after the signature check, so the text runs once.
5. Clock must be at or after the signed start and strictly before expiry. The duration must not exceed the wallet policy.
   The default maximum is 300 seconds. The owner can set another positive duration, including 86,400 seconds.
   The policy bounds the declared validity window. It cannot prove when the owner created the signature.
   Public bunker messages no longer require SlotHashes. A 24-hour message can execute after the old slot window ends.
6. The bunker runs the supplied inner instructions as the vault, then calls `end_intent`, which
   evaluates the guards and closes the scratch account to the relayer.
   The registry still verifies these instructions. Builders need no new return format or return account.
   The vault can pay account rent within the signed cap. A signed fee can reimburse a relay.
7. The text uses the vault's book or no book. A changed label changes the canonical text and invalidates the signature.
   A change to the vault's book makes every unused text on a lane invalid. When a span changes the
   book's bytes, the bunker moves every lane. The epoch stays, because the texts that name it print
   no labels. A value that the owner does not see may make a text fail. It must never select between
   operations.

**Lanes and cancel.** A bunker keeps an epoch and eight lanes (`bunker-text/src/nonce.rs`). A text
names one lane's nonce as `Nonce: <lane>-<base58>`, so texts on different lanes land in any order.
A text that runs moves its lane, and a text that changes the vault's own book moves every lane. A
cancel takes `{ vault_index, lane, envelope, signature }` and its text has no window:

```
cancel every unexecuted text[ in lane <n>] of vault <vault>

Network: <cluster>
Nonce: <nonce>
```

A cancel of every lane moves the epoch, which moves every lane's nonce at once. A cancel stops the
texts of every vault of the bunker.

**Open.** The owner signs an open text, and anyone can send and pay for the `open`:

```
open bunker <bunker> with vault <vault>

Network: <cluster>
```

The text names the bunker, its vault and the network, so a signature opens no other bunker and no
bunker on another cluster. It names no nonce, because `open` creates the bunker's account and so
runs once. `OpenArgs` is `{ owner, kind, envelope, signature }`. The bunker is at
`["bunker", create_key]`. The create key is a new key that signs `open` once, beside the payer.
`BunkerV1.create_key` keeps it, and every other instruction derives the bunker from it, so the
address stays when the owner changes. The bunker has no state before `open`, so the kind in the
args selects the scheme. `open` verifies through the same function as the other owner texts: an
Ed25519 owner signs with the key in `owner`, raw or in an off-chain message, and an ML-DSA-44 owner
signs the raw text with the complete key account that `owner` names. Without the signature, anyone
could open a bunker for an owner and list it in that owner's key account. `open` also creates the
wallet lookup of vault 0, and adds the bunker to the owner's key account.

`open` also calls the registry's `label_bunker_vault`, signed by the bunker PDA, which
writes the vault as `Vault 0` into the vault's book and creates the book when it is missing.
`add_vault` calls it for its vault. Its data is `{ create_key, vault_index }`,
and the registry derives the bunker, the vault and the book from it, so no caller chooses the label
or the address. A book that names the vault already, holds every kind, or holds the label for
another address stays as it is, so a changed book never stops an open. Anyone can create an owner's book with this one
true entry, and with nothing else: no other entry, and no state that stops a later write by the
owner.

The service's wallet setup (`POST /v1/wallets`) answers `openText` for a bunker that is not open.
The caller signs it and sends the request again with `ownerKind`, `signature` and `signedForm`. The
service checks the signature before it builds the open. With relay execution, it then answers the
open's message, and the request again with `messageBytes` and the create key's
`createKeySignature` sends the open. Kora pays the rent. A page renders the open text itself (the owner review of kind `open`) and signs only when
the service's text is the same.

**Key account.** An ML-DSA-44 owner's key is too large for `BunkerV1.owner`, which holds its
SHA-256. `register_key` writes the key and its prepared form to the bunker PDA
`["owner-key", kind, sha256(key)]`. One instruction can grow an account by 10,240 bytes, so the
21,864-byte account takes three calls in one transaction. The account's length records the
progress, and each call continues from the progress that it finds. A sender who begins the
registration first therefore does not stop the owner's calls. A call on a complete account changes
nothing, and a key that differs from the stored one fails. Verification refuses an account that is
not complete. A key account does not close.

The key account lists the 32-byte addresses of its owner's bunkers after the fixed part. Only the
wallet reads the list, and no signature check depends on it. The wallet opens the first bunker
that the list names, so a bunker goes on a list only with the proof that the key's holder agrees.
`open` adds a bunker after the owner's signature of the open text. `accept_owner` moves it from the
old owner's list to the new one's, after the new owner's proof (4.7.3). A reader still compares each
bunker's owner. An Ed25519 key fits `BunkerV1.owner`, so its key account at `["owner-key", 0, key]`
holds only the header and the list. Its first `open` or `accept_owner` creates it, and
`register_key` refuses Ed25519.
`GET /v1/owners/{owner}/bunkers?kind=` answers the listed bunkers that still name the owner.

**Owner schemes.** `sdp-intents-owner-schemes` holds one module for each owner kind behind
`OwnerScheme`: its kind, its signature length, its identity, and `verify`. A stored-key scheme
(`StoredKeyScheme`) also states the length of its key and of its prepared form, and prepares the
key in parts. The key account's layout is generic over the scheme. An ML-DSA-44 owner signs only
the raw text, never an off-chain envelope.

`POST /v1/owner-keys` registers the key through Kora with the one canonical transaction of three
calls. It reads the account first, as `register_key` does. It continues a partial account with the
same key, answers a complete one with a `null` signature and no transaction, and refuses an account
with another key with a 409 `ownerKeyDiffers`. A sponsorship gives each owner one key registration
beside its one open. The rent of the key account, about 0.153 SOL, does not come back.

**Signature buffer.** An ML-DSA-44 signature is 2,420 bytes, so a large execute with its signature
can exceed the 4,096 bytes of a v1 transaction. `check-call` measures the signed transaction. When
it does not fit, the fee payer first sends `write_signature_buffer`, which writes the signature to
its buffer for the bunker at `["signature-buffer", bunker, writer]`. The execute then takes
`OwnerSignatureSource::Buffer` and names the buffer as its fifth account. It reads the signature
only from a buffer that the signing writer wrote for this bunker. It runs the intent, pays the relay
fee, and closes the buffer to the writer last. The close moves lamports directly, and a later call
copies the lamports of its own accounts only. So a call after the close makes the runtime refuse the
execute as unbalanced when the writer also takes the fee. `close_signature_buffer` returns the rent of a buffer that no execute read. Only the writer
can use or close its buffer, so a buffer gives no other account any power. The relay lands the
write first and quotes the signature of both transactions.

**Owner kind on the page.** The verifier's `ownerSignature` takes the owner's address, the text and
what the wallet returned, and no kind. It reads the kind from the bunker account, or before `open`
from the owner's key account, and the key from that account. The page therefore checks each
signature with the scheme that the chain records, and an open names that kind.

**Compact invocation.** The transaction omits the full signing text and the two 70-byte document IDs.
It also omits the portable intent header. Expansion restores the one canonical header.
The approval indexes remain readonly accounts. The interface index approves the implementation, and the implementation index approves its version.
The two version accounts remain the source of the published schema and recipe.

Public-key inputs, including address arrays, become readonly accounts unless the instruction already requires another role.
The encoder substitutes matching public-key bytes with account references throughout the invocation.
Relay mint and recipient keys come directly from the payment accounts. They do not appear again as fee arguments.
The transaction stores each unique account key once. Repeated account positions still require their account-index bytes.
Opaque instruction data remains unchanged after expansion.

The `sdp-intents-bunker-wire` format starts with a version byte of 1 and a little-endian expanded length of two bytes.
Tags 0 through 127 introduce one through 128 literal bytes. Tags 128 through 254 reference accounts 0 through 126.
Tag 255 introduces a full one-byte account index. The account table is the remaining check accounts, in order.
The expanded payload starts with a two-byte intent-tail length, then the intent tail and the remaining `CheckArgs` fields.
Expansion restores the registry discriminator, portable header, and IDs before the existing registry parser reads the check.
The decoder rejects unsupported versions, missing account references, length mismatches, and checks larger than 8,192 bytes.
The chunk reader borrows the encoded bytes and account keys. Bounded expansion materializes the existing registry CPI format.
Compaction and proposal-history decoding add no RPC requests. Proposal discovery reads the stated input from the compact payload.

Local fork samples retain the same account counts and readable signing messages:

| Operation and relay fee | Previous transaction | Compact transaction | Previous bunker data | Compact bunker data |
| :-- | --: | --: | --: | --: |
| SOL transfer, SOL fee | 1,550 bytes | 766 bytes | 986 bytes | 202 bytes |
| USDC transfer, SOL fee | 1,773 bytes | 954 bytes | 1,042 bytes | 223 bytes |
| SOL transfer, USDC fee | 1,738 bytes | 897 bytes | 1,043 bytes | 202 bytes |

The relay tests also execute a signing message longer than 1,024 bytes and check address-array references.
They reject changed text, input accounts, fee terms, rent caps, unsupported formats, and replays.
An insufficient fee balance rolls back the action. Existing Squads tests cover stated intents, witness discovery, and changed labels.

`execute` is the only public bunker execution path. Its optional relay fee replaces the separate
paid and unpaid instructions.
Private ring instructions retain their existing format and SlotHashes policy. They use the separate shared private wallet.

`sdp-intents-inner-intent` holds rules 5 and 6 for every program that runs an intent as its PDA.
`InnerIntent::as_pda` takes the PDA's seeds, a `SignedTextPolicy`, and a `RentPolicy`.
It refuses the PDA as a fee payer and any book that the policy does not allow.
`ExternalOnly` also refuses the PDA as a rent payer. The private ring retains this policy.
The bunker uses `SignedByOwner`. Its signed text binds the line `Rent: up to <amount> SOL from <vault>`.
Vault-funded rent requires onchain guarantees. The bunker reconstructs the clause from the actual check arguments.
`end_intent` enforces that cap. The request defaults the rent payer to the vault unless another payer is explicit.
Only `InnerIntent::begin` makes a `BegunIntent`, and only
a `BegunIntent` runs. The bunker allows the vault's book (`PdaBook`). The ring program of 4.17
allows no book (`NoLabels`), because anyone can write the buffer's book through `execute`.

In LiteSVM a bunker's SOL transfer costs about 118,400 compute units in 832 bytes
(`squads/measure.rs`). An SPL transfer costs about 121,500 compute units, of which rendering is about 37,000. The
signature check adds about 33,600 for a 360-byte text, and grows with the text, because the
program hashes SHA-512 itself: mainnet has no `sol_sha512` syscall yet. The text's cluster is a
build feature, as the registry's is. Public inputs and execution-time chain state determine the canonical text.

A bunker request identifies the spending vault, without its owner's key:

```json
{
  "spec": "sdp-intents@2",
  "kind": "plan",
  "wallet": { "address": "<vault address>", "type": "bunker" },
  "execution": { "type": "relay", "relay": "local-kora" },
  "intents": [{ "interface": "…", "implementation": "…", "inputs": {} }]
}
```

`type` selects the wallet resolver. It grants no authority.
The service reads `WalletLookupV1` at seeds `["wallet", vault]`, owned by the bunker program.
The lookup stores version 1, the bunker, the vault's index, the canonical bump, and five reserved bytes that must be zero.
Its data takes 40 bytes after the eight-byte discriminator. `open` creates the lookup of vault 0, and `add_vault` creates each other vault's. Nothing changes a lookup, so it is only the index from a vault to its bunker.
The service keeps the pair of a vault, because it never changes, and derives the vault again from the bunker and the index.
It reads the owner from the bunker state on each request, because the owner can change.
It validates the bunker state's program owner, discriminator, and stored authority.
Only this resolver constructs the authority used for signing. Client progress never supplies a trusted authority.

Setup uses `POST /v1/wallets` with `{ type: "bunker", createKey, owner, ownerKind, execution }`, and the signatures of the open as **Open** describes.
It creates the bunker state if absent and registers the lookup. Existing valid registration returns without a transaction.
Without relay execution, setup takes `payers.fee` and returns an unsigned transaction.
The owner's key is required for setup only. Normal operation requests identify the vault.

`POST /v1/intents` returns a `sign` step with `signs: "text"` and the resolved authority address.
The owner signs the text and sends its signature to `continue`.

**Signed forms.** The owner signs the raw text, or a Solana off-chain message v0 or v1 whose content is the text, as a wallet does for a Ledger.
The request then carries the message's header (`signedForm`: version, application domain, format and signers), never the text.
The bunker program and the registry rebuild the message around the text that they render, and require that the signers name the owner and that the version, the format and the length are ones the spec defines (`bunker-text/src/offchain.rs`).
Format 0 admits printable ASCII and line feeds, as the Ledger app checks it. The strict spec admits only `0x20..=0x7e`, but the format byte is only a display hint.
The leading `0xff` stops a runtime from reading the message as a transaction, and the signed content is still exactly the text, so the header adds no trust.
With relay execution, the service builds, validates, signs through Kora, and submits the transaction itself.
It records the submission and advances the flow. The response includes `transactions: [{ step, signature }]`.
The client receives a result, a wait, or the next operation's authorization. It receives no relay dispatch hint.
Without `execution`, the service returns the transaction for `payers.fee` to sign and submit.
That transaction has `checkedBy: "bunker"` as display metadata. The fee payer checks the transaction's relay shape itself.
Progress uses version 2. Version 1 progress and the former `signer: { bunker: owner }` request are rejected.

**Wallet message lifetime.** `BunkerV1.max_message_age` holds the seconds of a `MessageAge`, from 120 to 30 days.
`open` writes the default of 300 seconds. The bunker refuses an account whose age is outside the bounds.
The service defaults `options.validForSeconds` to this policy. A caller can request a shorter duration.
The service refuses a longer request. The program checks the signed duration against the bunker's policy at execution.
`execute` reads the age from the bunker, so it takes no wallet lookup.

The owner changes the age with the admin intent `bunker/settings.configure` (4.7.3). The vault signs
`configure`, which writes the age and moves the epoch and every lane, so every pending text stops.
A setting outside the bounds, or the current one, fails without a state change.

A cancel (`POST /v1/wallets/{vault}/cancel`) takes an `execution`, and Kora sponsors it as it sponsors setup.
The gateway and a relayer's wallet admit only the shapes of `RELAY_SHAPES` in `check-call::relay_payer`, and the fee payer signs or pays only where a shape's program takes a payer.
The registry test `squads::relay_outflow` runs each bunker shape at 6,960 lamports a byte and pins Kora's `max_allowed_lamports` at the smallest step that holds the largest count, 154,000,000 lamports.
The registration of an ML-DSA-44 key counts the most, because its rent does not come back. The next are an ML-DSA-44 buffer write, about 0.0183 SOL, which the execute returns, and an open with an execute, about 0.0099 SOL.
Wallet execution uses `payers.fee` instead and returns a transaction for that payer to submit.
Metadata includes `maxMessageAgeSeconds`.

**Optional relay fee.** A `relay_fee` in `execute` adds an exact payment from the vault to a relay.
Its signed text adds the line `Relay: <amount> SOL to <recipient>` to the bunker suffix.
A token fee instead reads `Relay: <amount> base units of token <mint> to <recipient>`. The full mint and recipient addresses are signed.
The instruction runs the checked intent, then pays the fee. Either both succeed or neither changes state.
An `execute` with no `relay_fee` pays no relay.

SOL payments use a System transfer signed by the vault PDA. Token payments use `TransferChecked`.
The source must belong to the vault; the destination must belong to the signed recipient.
The program checks the token accounts after the intent's CPI and measures the payment's received amount.
The destination must receive the exact amount. Transfer-fee tokens and hooks needing extra accounts are unsupported.
The fee is separate from the intent's postconditions and rent allowance.
The vault can pay account rent, but cannot pay the network fee.

The local playground can use Kora through `--bunker-kora`, with a fixed fee amount and mint.
Kora's built-in paid path checks SPL payments. This gateway instead admits one paid `execute` with its exact quote.
It also permits an `open` for that same bunker. Kora uses free pricing and checks its own policies and simulation.
The gateway verifies Kora's signature and unchanged message, then submits through the service's RPC.
The owner signs only text. The quote defaults to 5,000 lamports for each signature.
The vault pays operation account rent. Kora funds the initial bunker state, the vault's book, and the wallet lookup.
The vault needs SOL for rent even when the relay fee uses a token.
If a submitted transaction fails, Kora can still pay its network fee. The vault's reimbursement rolls back.
The pinned Kora build needs `kora-prefund.patch` to reconstruct Anchor's `CreateAccountAllowPrefund` CPI.
The patch preserves the original instruction bytes and account order. Its test covers funded and prefunded account creation.

The gateway reads Kora's signer once at startup.
Wallet resolution adds two live account reads per start or continuation: the lookup, then the bunker state.
The state read also supplies the nonce. Text planning reads Clock once and does not fetch bunker state again. The lookup read also supplies the expiry policy.
Wallet metadata reads the state and lookup in one batch. Setup also reads both in one batch.
An existing registration adds no blockhash read or submission.
A confirmed setup adds one uncached batch read that verifies registration and replaces cached absence.
A confirmed relay submission refreshes its writable accounts in batches before the service advances the flow.
A delayed older read cannot replace a later read from the same slot.
If that refresh fails after confirmation, `confirmedRead` includes the confirmed signature in its error details.
The transaction already landed. The client must retain that receipt instead of starting the operation again.
SOL fee planning adds no account read. Token fee planning adds one live mint read to select the token program.
Each submission adds one Kora `signTransaction` call before the existing RPC submission and confirmation.
Kora's internal RPC work depends on the transaction and its policy.

**Relay threat model.** This is a Critical change under SDLC §2 because it adds onchain fund movement.
The owner-to-planner boundary carries untrusted text and instructions.
The program binds the signature to the fee terms, rent payer, rent cap, and intent.
The wallet hint and progress cross an untrusted client boundary. Neither can supply the signing authority.
The resolver checks canonical addresses, program ownership, account versions, and the stored authority against chain state.
The gateway-to-Kora boundary carries an unsigned transaction. The gateway accepts only its configured payer and exact quote.
Wallet setup uses a separate admission path that requires the exact canonical registration message.
Setup cannot transfer user funds. An abusive local client can spend relay funds on new wallet registrations.
An intent cannot spend the relayer's lamports. The bunker refuses a span signer other than the vault
that is not a new account, and the gateway refuses the relayer outside its payer places (4.5).
The quote counts each signer of the message's header, and the signature buffer's write when the execute reads one, because the network charges each signature.
Kora pays the rent of one bunker, its vault's book, its wallet lookup, and the growth of the owner's
key account for each paid execute with an `open`. The fee does not cover it, because the fee can be a token, which has no rate to SOL here.
A compromised planner can propose misleading fees, but cannot change a signed fee or bypass the registry check.
A compromised gateway can spend the local relay's funds within Kora's policies. It cannot debit a bunker without signed authorization.
Signed text and transactions are public. Generated local keys and API keys stay in the ignored local test directory.
The PoC does not change the private bunker path. Production use requires the Critical change's security review.

| Dependency | Fails | Lies or goes stale | Disappears |
| :-- | :-- | :-- | :-- |
| Planner and registry | Planning or execution fails atomically | The program checks the signed text against registry output | No new execution |
| Kora | The gateway returns an error | Changed messages or invalid signatures fail; a stale payer needs a restart | No new submission |
| Local RPC | Planning, simulation or confirmation fails | The onchain program still checks authorization; local balances are test data | No new submission or confirmation |
| Token program | The whole execution fails | Only the two known token programs may pay; the program checks the exact credit | No token fee payment |

The service checks the owner's signature before it builds the transaction. The text's nonce and
validity window come from chain state when the step plans. `begin_inner_intent` takes no flow context, so a step
of a flow plan has no bunker call, and the call is refused before the owner reads any text. `progress` holds the bunker's call between the
two steps, and a caller that changes it gets a transaction that the bunker refuses.

**Multisig members.** A proposal states the transaction as an `intent` input, whose value is the
inner intent's document. `{inputs.transaction.interface}` and `{inputs.transaction.implementation}`
are the registry's version accounts of the documents that it names. The implementation passes them
to its builder, with the document as an argument. The builder reads both documents, resolves the
inner intent over `MoreAccounts` rounds, and builds a static recipe with the engine. A builder under
CPI returns only a hash, so for a program recipe the planner simulates the inner builder at the top
level and passes its result as `{builder.intent}`. The multisig's builder compiles that build into
the multisig's instructions.

The registry checks the build, not the multisig's builder. It calls the inner builder by CPI with
the stated payer as the rent payer, and the build's hash and outputs must equal the inner builder's.
The stated payer is the account of the builder's call that the implementation marks `statedPayer`,
here the multisig's vault 0. A static recipe's build must hold the outputs that the engine binds.
The inner builder can be the registry itself, because the runtime lets a program call itself, and
refuses a call back into the registry from the multisig's builder. `begin_intent` also checks that
the inner implementation is approved. The message shows the inner implementation's message with the
build's outputs, such as an upgrade's executable hash.

A stated intent can be a static flow whose steps fit one transaction, such as
`bpf.program.release`. The build holds each step's intent and build. When the flow binds every input
of a step to its own inputs or literals, the build holds only the step's exact versions, and the
builder, the registry, and the planner derive the intent with one function (`DerivedStepIntent`).
A build names each address of its instructions by one byte, an index into the step builder's call,
the stated payer, and the step implementation's addresses, which the registry expands before it
compares the hash. The multisig's builder checks that each step is the flow's step with the inputs
that the flow binds and the flow's options.
`begin_intent` checks that the flow's and each step's implementations are approved. The message
nests the flow's block, then each step's under it. The flow's block states the checks of a step that
rebuilds its instructions. A step states its own `Checked:` line only when its checks differ, such as
a step with a remote builder:

```
propose tx 2 of <multisig> as <bunker vault>
  chewing.glass/bpf.program.release@2.0.0
  release
  Checked: guarantees, instructions
    chewing.glass/bpf.program.upgrade@2.0.0
    upgrade program <program> to executable with SHA-256 <hash> from buffer <buffer>; its upgrade authority's verify record names <repository> at commit <commit>
    chewing.glass/pmp.program.setIdl@1.0.5
    set IDL of program <program> to json/utf8/uncompressed bytes with SHA-256 <hash> from buffer <buffer> as <vault>
```

An approval or an execution names a stored transaction. Its `intent` output binds that
transaction's instructions in message form, where each account takes the union of its roles, and
what checks them when they run (`sdp_intents_engine::intent_output`):

- nothing: `SHA-256(0 ‖ form)`;
- one intent: `SHA-256(1 ‖ len ‖ intent ‖ form)`;
- a flow: `SHA-256(2 ‖ steps ‖ form)`, where `steps` chains the flow's intent and each step as the
  flow's build holds it.

`form` is the SHA-256 of the message form. The stored checks, the `verify_intent_v1` instructions of
4.7.1, are not in the form, because the bound intents stand for them. The witness's `Checked:` line
says what checks the transaction when it runs. The registry derives it from the output: the
witness's own checks when the output binds the witness, and `none` when it binds nothing.
The transaction carries a witness: the intent that builds those instructions, and its accounts.
`begin_intent` and `begin_inner_intent` build the witness as `begin_inner_intent` builds any intent,
and accept it only when the output binds its instructions and either nothing or the witness itself.
A stated flow's witness holds each step as a part, and the parts' instructions and steps together
must give the output. So a witness that builds the stored instructions but is not what the stored
checks verify does not match, and the vote never renders an intent that the execution does not
check. The message renders the outcome where the message names the output.

For a transaction that an intent proposed, the service takes the witness from the read that the
interface names for the output (4.21): the intent that the first stored check holds, with the vault
as the rent payer. Any other transaction needs the caller's witness. A member,
or a bunker's owner, reads what the vote is for:

```
chewing.glass/squads.v4.approve@1.3.1

approve tx 1 of <multisig> as "Vault 0"
  chewing.glass/system.token.transfer@1.0.2
  transfer 1 SOL from <vault 0> ("multisig vault 0") to <recipient>
  Checked: guarantees, instructions

Vault: 0
Network: Mainnet
Nonce: 0-<nonce>
Valid: <date> <from> to <to> UTC
```

A config transaction changes the multisig itself. `multisig.proposeAddMember`,
`proposeRemoveMember`, `proposeThreshold`, and `proposeTimeLock` are static recipes.
`multisig.approveConfig` and `executeConfig` output the change in words. The builder refuses a
spending limit, because its execution needs the limit's accounts. Squads takes the payer of
`config_transaction_execute` only for an action that adds a member, and grows the multisig from it
only when the members do not fit. The builder names the rent payer only for that growth, the member
when the members fit, and no payer for other changes.

`multisig.propose`, `approve`, and `execute` name no multisig. Squads v4 implements each with
`squads-builder`. Another multisig version is another builder, with no change to the bunker or the
registry.

1. A stored transaction holds a check before each intent's instructions (4.7.1). A nested message
   states its implementation, its outcome, and what checks it when it runs.
2. A witness or a stated intent has a static or a program recipe, or is a static flow of them. It
   holds no intent, and its builder names no signer. A stated intent's message names no account
   and no payer.
3. A stored transaction that loads keys from lookup tables takes a `MoreAccounts` round for the
   tables. Its account indexes run over every table's writable keys, then every table's readonly
   keys. `vault_transaction_execute` takes the loaded accounts table by table, writable then
   readonly. `ResolvedKeys` (`sdp-intents-engine`) owns both orders. A proposal loads keys from the
   proposer's tables (4.7.1). The builder refuses a proposal that does not fit one Squads
   transaction. Batches wait for a design of approvals across transactions.
4. An approval with its witness is about 1,560 bytes, so it needs a v1 transaction.
5. A proposal of `bpf.program.release` is 3,915 bytes, 3,432 when its stored message loads keys
   from a table, and a bunker's proposal is 2,950. Each fits a v1 transaction's 4,096 bytes. The
   tests refuse to send a larger transaction, because LiteSVM runs one of any size.

**Program administration.** `program.upgrade` runs the upgradeable loader's `Upgrade` from a buffer
(`bpf.program.upgrade`). `program.setIdl` runs the program metadata program's `SetData` on the canonical
account of the seed `idl` (`pmp.program.setIdl`). Both builders read the buffer, so the message
names what lands: the SHA-256 of the executable with its trailing zeros trimmed, as `solana-verify
get-program-hash` computes it, or of the IDL's stored bytes, with their format. An upgrade's message
also names the repository and commit of the verify record (`otter_verify`) of the authority, which
the builder requires to be the program's upgrade authority. The record is the authority's claim,
which a verified build service checks by a rebuild. A stored check builds again when it runs and
compares each output, so a changed buffer or record stops the execution. Hashing a large executable
costs about one compute unit for every two bytes. The loader sends the buffer's lamports to `spill`.
The implementation passes the authority as `spill`, and the builder refuses another key
(`spillNotAuthority`).

#### 4.7.1 Verification stored in the Squads transaction

Status: stages 1 and 2 built, with the proposer's expiry and rent cap, and lookup tables. The
change is Critical under SDLC §2, because it changes authorization and onchain logic, and needs a
security review before production.

A **stored check** is a `squads-builder.verify_intent_v1` instruction in the vault transaction. It is
not the registry's `begin_intent`, which runs once in the transaction that proposes or votes. A
proposal stores a check before each intent's instructions, so Squads checks the intent whenever it
executes the transaction, from any client:

```
squads-builder.verify_intent_v1   the intent, its outputs, and the builder's roles
[built × N]
registry.end_intent            when the intent keeps its assertions
```

**Execution.** Squads runs `verify_intent_v1` as a sibling of its segment. The check:

1. Authenticates the vault transaction account: its owner, discriminator, and address from the
   stored bump. It reads the stored message with `ResolvedKeys`.
2. Requires the transaction's ephemeral signer 0 as a signer. Squads derives that signer from the
   transaction's address and signs for it only while it executes that transaction. So a check that
   another transaction of the vault stores cannot read this one.
3. Requires that every instruction of the message is a check at the position that its data names,
   an instruction of the segment after a check, or the registry's `end_intent` after a segment
   whose check says so. That `end_intent` names the vault and the binding signer. No
   instruction of a segment calls `squads-builder` or names the binding signer.
4. Requires each role in the message to hold the builder's role. A raised signature fails, except
   the vault's, which pays as a fee payer does. A raised write holds, and the check passes each
   account to `begin_inner_intent` writable as the message makes it, so the registry guards the raised
   write. The propose builder guards an account that one segment writes in every segment that
   names it.
5. Finds the intent that the check verifies with `BoundIntent::of` (`squads-builder-layout`), from
   this check and the first one. A message without a flow holds one check, whose intent is whole.
   When the first check holds a witness, each check holds a step of that flow. The check then
   requires the flow's account to be the version account that the flow intent's implementation id
   derives, and that implementation to be a flow, so a witness alone never makes a check a step.
6. Calls `registry.begin_inner_intent` with the segment's instructions as data, as the bunker does,
   and the output policy that allows unchecked outputs. The registry writes the guards and the
   intent's part of the text to the binding signer as its scratch account, which the vault funds.
   The check therefore names the text's accounts, such as the amount mints and the publisher.
   `end_intent` after the segment evaluates the guards and refunds the vault.

The registry stays the only verifier, and `squads-builder` holds no copy of its code. The registry
trusts `squads-builder` to read the stored message faithfully. Bunker → Squads → `squads-builder` →
registry → builder is five frames, the limit. A top-level execute is four. A stated intent whose
builder is `squads-builder` reenters it, so the propose builder refuses it (`reentersBuilder`).

**Wire.** The check's argument is its position, then its segment's length in the low 6 bits of a
byte whose top 2 bits are its flags (asserted, and whether it holds a rent cap), then a body in the
form of
`sdp-intents-bunker-wire`, which references the check's accounts (`StoredCheck`,
`squads-builder-layout`). That library, which `squads-builder` owns, also writes Squads' compact
message. `ResolvedKeys` (`sdp-intents-message`) owns the two orders of a message's loaded keys. Each check holds the proposer's expiry, which it passes to `begin_inner_intent`.
A stated flow verifies each step as its own
segment. The first check holds the flow's intent, each check holds its step as the flow's build
holds it, and the check derives the step's intent from the flow's implementation version. A vote
binds the flow's intent and each step as the checks hold them, and checks the steps' binding to the
flow through its witness.

**Approval.** A vote checks the coverage of rule 3. Its optional `expiresAt` and `rentCap` outputs
state the bounds of the stored checks: the earliest expiry, and the vault's loss in lamports beyond
each intent when every segment is guarded. The text prints each in an optional segment, as
`, expiry <unix time>` and `, rent cap <lamports> lamports`. The vote's `transaction` output binds the segments' instructions and the intent that each
check verifies, from `BoundIntents` (4.7). Each account takes its role in the message, so a write
that the message raises shows, except the vault's: a check raises the vault to a writable signer to
fund the scratch account, so the vault takes the roles that the checks state. The vote's witness is the
one check's intent, or the flow that the checks hold. `multisig.approve` and `multisig.execute`
name it as the `intent` output of the `multisig.storedIntent` read (4.21), which
`squads.v4.storedIntent` serves, so the service fills it and a caller names none. A transaction without checks, such as one from the Squads app, needs the
caller's witness, and its block states `Checked: none`.

**Proposer's options.** `multisig.propose` takes three optional inputs:

- `expiresAt`: the Unix time after which every check refuses its segment. The builder refuses a time
  that has passed. The proposal states the Unix time, each vote states it in UTC, and a vote
  refuses the transaction after that time.
- `lookupTables`: tables that the stored message loads keys from. A key that is no signer and no
  program loads from the first table that holds it. Each check names the tables, so that it can
  read the stored message. The builder refuses a table that loads no key, and a deactivated table,
  because its program closes it and the transaction then cannot run.
- `rentCap`: the lamports that the vault may lose in each segment beyond what the intent states,
  zero when it is absent. Each check passes it to `begin_inner_intent` as the rent cap of the guards,
  which bound every lamport that the vault loses beyond the stated outflows, rent or not. The
  proposal states it in lamports, because an amount display names a mint or a decimals input, and
  the interface has neither. Each vote states it in SOL in those words when it is above zero.
  A cap of zero fails any transaction that creates an account, so the wallet states a measured cap
  when the command states none. `POST /v1/proposals/rent` plans the transaction with the vault as
  its fee and rent payer and answers the rent cap of its `begin_intent`. The cap goes into the
  wallet's own request, so the member's review matches the plan, and the proposal's text states it.

A proposal leaves out an option that it does not set.

**New accounts.** Squads signs for a vault transaction's ephemeral signers by seeds, and only while
it executes that transaction. Signer 0 binds the checks. The stated intents' signer inputs other
than the vault are new accounts, once each, in the interfaces' order, and take signers 1, 2, and so
on. The propose builder requires each to equal `ephemeral_signer_address(transaction, i)`
(`notEphemeralSigner`). It creates the
transaction with that many ephemeral signers, and the compact message accepts them as signers.
`squads.v4.propose` declares these addresses as its stated signers (4.21), so a client,
the service or `sdp-intents prepare`, sets each new account that the request leaves out, and the
person never names one (`sdp_intents_client::set_stated_signers`). Anyone who knows the next
index can fund an ephemeral signer. The first stored check moves those lamports to the vault while
Squads signs for the ephemeral signers, so a program that creates the account there still runs. The
binding signer is one of them, so the registry finds it new when it writes the guards there.

**Builds that change.** A proposal stores the build of its intent. When the transaction runs, each
check builds the intent again, and a build that changed makes the execution fail. The members then
reject the proposal and propose again. So a builder does not make its instructions depend on state
that anyone can change, such as whether an associated token account exists: it creates the account
idempotently every time. The propose builder refuses only a recipe that the registry
cannot build again: a remote, shielded, or read recipe (`notBuildable`).

The vault funds a new account that a stored intent creates, such as a first deposit's collateral
account. The guards count that rent against the proposal's `rentCap`, so such a proposal needs a
rent cap that covers it, or its execution fails.

**Stage 2: guarantees.** Stage 1 checks instructions and outputs. Stage 2 checks the
postconditions too. The check's `begin_inner_intent` writes the guards to the binding signer, which the
vault funds, as `begin_intent` writes the fee payer's scratch account (4.5). Squads signs for that account
only while it executes this transaction, so it needs no address search, and two transactions of the
vault never share one. The stored `end_intent` after the segment evaluates the guards and closes
the account to the vault. The check requires that instruction, so a stored intent's guarantees hold
whenever Squads executes it, from any client. The stored message holds the System program and the
`end_intent` of each segment, so a two-step release proposal grew from 4,033 bytes to 4,047. The
IDL step's `end_intent` also reads the accounts that the upgrade step writes, which Squads runs
writable in both steps, so the proposal is 4,051 bytes.

In LiteSVM an execution of a stored 1 SOL transfer costs about 174,800 compute units against 164,500
in stage 1, in 1,661 bytes against 1,718, and 22 accounts against 23. The stored check costs 19,000
units against 10,600: the guards take about 6,500 and the scratch account's creation 1,600. The stored
`end_intent` takes 930, and Squads' own work grows by about 4,500 for that instruction and its
accounts. The execute intent's `end_intent` takes 1,350 in place of 13,100 of assertions.
Binding the checked intents and guarding raised writes add about 1,700 units to that execution, and
about 3,000 with a lookup table. The text that each check renders into the scratch account brings
that execution to about 223,000 units in 1,591 bytes (`squads/measure.rs`). They add about 18,000 to a release's execution, about 4%, because
its IDL step guards the two accounts that its upgrade step writes.

**Not built.**

1. The document IDs of a stored intent take 140 bytes, which the version accounts could supply.

| Dependency | Fails, lies, or disappears |
| :-- | :-- |
| A definition | Absent, changed, or unapproved: verification fails. |
| A builder | A changed build fails execution. A compromised builder keeps its existing trust. |
| `squads-builder` | Its upgrade authority can make the registry check other instructions. |
| Squads | The vault cannot execute. A compromised Squads can use the vault's authority. |
| RPC or the service | Proposal or approval can fail. The onchain checks decide authorization. |
| A lookup table | Closed: the transaction cannot run. A key at an index never changes, so a table cannot change the instructions. |

The tests (`squads/checked.rs`) execute directly through Squads, and refuse a stored instruction
that the intent does not build, a check that reads another transaction of the vault, a check at
another position, roles that differ from the builder's, a check after its expiry, and a stored
intent whose instructions move more than its outflow, which `end_intent` fails. `squads/attacks.rs` holds the shapes that an audit proved, each refused: a check that
verifies a carried intent under another witness, a witness that builds the instructions but is not
what the checks verify, a stored message that raises a write that no check states, and the relay
shapes of 4.5. A stored message that loads keys from a table executes, and a table that loads no key is
refused (`squads/lookup.rs`). A release runs five frames deep under a bunker, in LiteSVM and on a
mainnet fork (`e2e/squads.mjs`). Kamino Lend deposits and withdrawals of USDC and SOL execute after
another deposit and 1,000 slots change the reserve, and a first deposit without a rent cap fails
when it runs (`squads/kamino.rs`). A vault sends a Token-2022 mint with token metadata, also after
someone creates the recipient's token account. A proposal of a hook mint's send fails when it runs
after the hook's meta list changes (`squads/token2022.rs`).

#### 4.7.2 Bunker scope

A bunker's owner can limit the vault to a list of intents, and lock the list so that it never
widens again. The vault then acts as a very explicit multisig of one.

The `open` instruction sets the default scope to `bunker` and `solana.org`. A build with the `devnet`
feature also adds `chewing.glass`, which publishes the prototype's implementations. The instruction
creates these entries in the open transaction. An admin intent must widen this scope before the owner
can use another publisher's implementation.

**Layout.** The bunker's account is an Anchor v2 `Slab<BunkerV1, ScopeEntry>`. The header is the
fixed part: the owner, version 1, the owner's kind, the epoch, the eight lanes, the bump,
`scope_mode`, the maximum message age, the create key, the config authority, and the owner proposal
commitment (4.7.3). The last seven bytes are reserved and must be zero. Zero bytes of the config
authority field mean that the bunker has no config authority.
`const` assertions pin each offset and the 431-byte size, in the program and in `bunker-text/src/account.rs`, whose
`BunkerAccount::parse` every off-chain reader uses. A `u32` count and the entries follow, sorted by
key. Each entry is 128 bytes:

```rust
#[repr(C)] pub struct ScopeEntry { pub kind: u8, pub key: [u8; 32], pub name_len: u8, pub name: [u8; 94] }
```

The name is the rule in readable form, so the wallet lists the scope without a lookup. A longer name
is refused (`ScopeNameTooLong`). The IDL of a slab shows only its header. The service's
`GET /v1/bunkers/{bunker}` and the wallet decode the entries.

**Entries.** A rule has one canonical text, and a text in another form is refused:

| Rule | Permits |
| :-- | :-- |
| `org:<organization>` | Every implementation that the organization publishes |
| `interface:<organization>/<name>@^<major>` | Every implementation of the interface at that major version |
| `impl:<organization>/<name>@<major>.<minor>.<patch>` | One implementation version |
| `wrapper:<organization>/<name>@<major>.<minor>.<patch>` | One implementation version, which checks its stated inner intent itself. The bunker does not check that inner intent's implementation. |

The key is SHA-256 of `sdp-bunker/scope/v1`, the kind byte (1 to 4), the organization's registry
account (`["org", SHA-256 of the organization]`), the SHA-256 of the name, and the version rule as
little-endian `u16`s. An organization rule stops after the account. These are the values that a
registry version account holds, so the check reads no name. `crates/bunker-text/src/scope` pins the
bytes in a test.

**Check.** Under any mode but open, each execute, paid or not, checks before the registry renders:

1. The bunker reads every account of the check that the registry owns and that holds an
   `ImplementationV1` discriminator. The registry reads an implementation only from such an account
   among the accounts that its caller passes. So this covers the intent's own implementation, a
   flow's, each step's, each stated intent's, each witness's, and each step of a witnessed flow.
2. For each one, the candidates are the implementation's organization, the interface that it
   implements at that major version, the implementation itself, and the implementation as a
   wrapper. The ids come from the version account, never from the request.
3. A binary search over the entries finds a candidate, or the execute fails with `OutOfScope`.
4. The bunker then calls `begin_inner_intent` with the output policy that refuses unchecked
   outputs. The registry refuses a witness that matches its intent output only as instructions that
   nothing checks when they run (`UncheckedOutput`), such as a Squads transaction from the Squads app. Nothing would then hold the
   instructions to the intent that the witness names.

The check over-approximates. A version account that an intent only names, such as the version that
`registry.remove` closes, must also be in the scope. A scope therefore refuses more, never less.

**Wrappers.** A `wrapper:` entry is for an intent that states an inner intent and checks it
itself, such as the guard of 4.7.5. When a `wrapper:` entry permits
the intent's own implementation, step 1 skips the implementation of its stated inner intent, and
only that one. The bunker finds the stated intent as the registry does: the interface's input of
type stated intent, read from the intent in the `begin_inner_intent` data. It skips that
implementation by its id, so the same version account in another role passes too. A stated
flow's steps, each witness and every other version account are still checked. A `wrapper:` rule
names one exact version, so a new version of the wrapper needs a new entry. An `impl:` entry for
the same implementation checks the stated intent as before.

**Nesting.** Every intent of the tree must pass, outer and inner. A Squads vote binds the stored
intents that its witness names, and a proposal states its intent, so a scope of
`{multisig.approve@^2, token.transfer@^1}` lets the vault approve only proposals whose stored intents
are transfers. A proposal that stores a Kamino deposit fails with `OutOfScope`. A raw proposal with no
stored check fails with `UncheckedOutput`. A Squads configuration change is an interface of its own,
such as `multisig.proposeAddMember`, so the scope names it as any other intent. A flow passes only
when the flow and each step pass.

**Rejection.** `multisig.reject` (`squads.v4.reject`, Squads' `proposal_reject`) has no intent
output, so its check reads no stored intent and the scope check does not recurse into one. A
rejection authorizes nothing that the proposal holds. A vault whose scope holds
`multisig.reject@^1` can reject any proposal, also one that it cannot approve. The builder keeps the
checks of an approval: the proposal belongs to the named multisig and index, it is active and not
stale, and the member can vote. One rejection serves a vault and a config transaction alike.

**Changed votes.** While a proposal is active, a member's approval replaces their rejection, and a
rejection replaces their approval. An approved proposal takes no rejection. `multisig.cancel`
(`squads.v4.cancel`, Squads' `proposal_cancel`) stops it instead, also when it is stale. It has no
intent output, as a rejection does not, and the proposal is cancelled once a threshold of members
cancel it. The builder refuses a repeated vote of one kind. It also refuses a cancellation that the
proposal account has no room for, because `proposal_cancel` does not grow the account.

**Editing.** The owner changes the scope with two admin intents (4.7.3). `bunker/scope.widen`
adds entries, and can make a scoped vault open. `bunker/scope.narrow` removes entries, and can make
an open vault scoped. Neither moves the scope the other way (`ScopeWidening`, `ScopeNarrowing` in
`crates/bunker-text/src/scope/change.rs`). Each intent states the mode after the change, `open` or
`scoped`. The bunker parses each name, derives its organization's account, and hashes the key
itself. No caller supplies a key, so a key and its name always agree. An add of a held entry, a
removal of a missing one, or a change that changes nothing fails. Each change moves the epoch and
every lane, so it cancels every unsent text.

**Locks.** The mode only says whether the vault checks intents. The admin rules in the scope say how
the scope can change, because the scope check applies to the admin intents as to any other. A wallet
offers each admin intent as an `impl:` rule, and derives its label from the rules that the scope
holds:

| The scope permits | Label |
| :-- | :-- |
| `scope.widen` and `scope.narrow` | Editable |
| `scope.narrow` only | Narrow only |
| neither | Frozen |

The program does not force a scope to keep `owner.propose`. A wallet warns before a change that drops it.

**Rent.** The slab resizes to its entries. The vault pays the shortfall of rent by a System transfer
that it signs, and the slab's `refund` returns a surplus to the vault. The account always holds its
rent-exempt balance. `scope.widen` bounds the vault's SOL outflow by its `maxRent` input, and the
text's rent line states the cap. The relayer never pays: a relayer that paid for an add could have
its rent refunded to the vault by a later removal.

**What scope does not cover.** A cancel stays allowed in every scope, because it only revokes unsent
texts.

**Costs.** A bunker send of 1 SOL, measured in LiteSVM (`squads/scope.rs`):

| Scope | Compute | Transaction |
| :-- | --: | --: |
| Open | 116,795 CU | 788 bytes |
| 10 entries | 117,805 CU | 788 bytes |
| 500 entries | 117,882 CU | 788 bytes |

The check costs about 1,000 CU, and the search grows with the logarithm of the entries. It adds no
transaction bytes. Each entry holds 128 bytes of rent, about 0.00089 SOL, which the vault pays.

**Threat model.** This is a Critical change under SDLC §2: it changes onchain custody logic.

| Threat | Control | Test |
| :-- | :-- | :-- |
| An intent outside the scope runs | Every implementation version account must pass | `each_kind_of_entry_permits_the_send_and_another_entry_refuses_it` |
| A request claims in-scope ids | The ids come only from registry-owned version accounts | `a_version_account_that_the_registry_does_not_own_never_passes` |
| An extra in-scope account hides an out-of-scope one | The check reads every implementation account | the same test |
| A nested step or a stored intent is out of scope | Stated intents, witnesses and flow steps pass the same check | `a_flow_with_one_out_of_scope_step_is_refused`, `a_scoped_member_refuses_an_out_of_scope_stored_intent` |
| A wrapper rule lets more than the stated intent through | Only a `wrapper:` entry for the intent's own implementation skips, and only the stated intent's implementation. An `impl:` entry skips nothing. | `a_wrapper_rule_skips_only_the_stated_intent` |
| A wrapper lets its inner intent through without a check | The owner trusts that one exact version. The registry still checks the inner intent's approval and build. | None: the wrapper's own tests |
| A raw Squads proposal runs without its intent's checks | `begin_inner_intent` with the refusing output policy refuses an unchecked witness | `a_scoped_member_refuses_a_raw_proposal` |
| A rejection is taken as an approval | A rejection has no intent output and authorizes nothing. An approval of the same proposal still checks the stored intents. | `a_scoped_member_rejects_an_out_of_scope_proposal_that_it_cannot_approve`, `a_rejection_names_its_proposal_and_refuses_a_closed_one` |
| The paid relay path skips the check | The one `execute` runs every intent through `Execution::run` | `the_paid_execute_checks_the_scope` |
| A relayer stores a key that the owner did not read | The bunker hashes each key from the signed names | `scope_entries::named` |
| A narrowing widens, or a widening narrows | Each direction has one checked constructor | `each_direction_moves_the_mode_one_way`, `widen_and_narrow_each_move_the_scope_one_way` |
| A locked scope changes | The scope check applies to the admin intents | `a_scope_without_propose_owner_refuses_it` |
| A scope change replays | Each change moves the epoch and every lane | `an_admin_call_moves_the_epoch_and_every_lane` |
| Rent drains the relayer or strands the vault | The vault pays and receives rent, and the account stays rent-exempt | `widen_and_narrow_each_move_the_scope_one_way` |
| The search misses a held key | Binary search equals a linear scan for random scopes | `binary_search_equals_a_linear_scan` |

| Dependency | Fails | Lies or goes stale | Disappears |
| :-- | :-- | :-- | :-- |
| Registry version accounts | The execute fails | The registry writes a version once, so its ids cannot change | No intent of that version runs |

#### 4.7.3 Bunker admin intents

The owner changes a bunker only through intents of the registry organization `bunker`, whose
authority is the bunker program's upgrade authority (`definitions/bunker`). Each intent's only
signer is a vault of the bunker, and its static recipe calls one bunker instruction whose only
authority is that vault's signature. A vault signs only through `execute`, so every change is a text
that the owner signed. A bunker with a config authority takes these changes only from that key.

| Interface | Implementation | Instruction | Changes |
| :-- | :-- | :-- | :-- |
| `owner.propose` | `bunker.owner.propose` | `propose_owner` | Stores the commitment of a proposed owner |
| `owner.cancelProposal` | `bunker.owner.cancelProposal` | `cancel_owner_proposal` | Clears the proposal |
| `settings.configure` | `bunker.settings.configure` | `configure` | The maximum message age |
| `scope.widen` | `bunker.scope.widen` | `widen_scope` | Adds entries, and can open the vault |
| `scope.narrow` | `bunker.scope.narrow` | `narrow_scope` | Removes entries, and can scope the vault |
| `vault.add` | `bunker.vault.add` | `add_vault` | Creates vault `n`'s lookup and labels it `Vault <n>` |
| `configAuthority.set` | `bunker.configAuthority.set` | `set_config_authority` | Sets the config authority, while the bunker has none |

1. Each recipe reads the bunker and the signing vault's index from the vault's `WalletLookupV1`, so
   the text names only the vault. `programs/bunker/tests/admin.rs` pins the offsets that they read.
2. The owner changes in two steps. `owner.propose` names the new owner, its kind and an expiry. The
   expiry is at most seven days after the call (`LONGEST_PROPOSAL_SECONDS`). The bunker stores only
   `sha256("sdp-bunker/owner-proposal" || bunker || owner || kind || expiry || epoch)` in
   `BunkerV1.owner_proposal`, and lists nothing. The epoch is the one after the proposal's own
   move. So each later admin call cancels the proposal, and a new proposal replaces the old one.
   `owner.cancelProposal` clears it. The new owner is an address, so the vault's book can label it.
3. The new owner then sends `accept_owner`, which is not an intent. Anyone may send it, and no vault
   signs it. It takes the owner, the kind and the expiry, and the bunker computes the commitment
   again and compares it with the stored one. The clock must be before the expiry. An Ed25519 owner
   proves its key as a signer of the transaction, so a funded key can accept. An ML-DSA-44 owner
   cannot sign a transaction, so it signs `accept ownership of bunker <bunker>\n\nNetwork:
   <network>\nProposal: <commitment>`, in the args or in the payer's signature buffer. The bunker
   verifies it with the complete key account of the proposed owner. The commitment names the
   bunker and the epoch, so the signature accepts nothing on another bunker or after the epoch
   moves. Only after the proof does the bunker move from the old key account's list to the new
   one's (`ProvenOwner`). Without the proof, an authority could list a bunker under a victim's key,
   let the victim fund it, and take it back. The accept clears the proposal and moves the epoch and
   every lane. The payer pays the rent of the growth and gets back the rent of the shrink, and the
   first bunker of an Ed25519 owner creates that owner's key account. The relay sponsors an
   ML-DSA-44 accept (`POST /v1/wallets/{vault}/accept-owner`) only for the proposal that the bunker
   stores, before its expiry.
4. Each instruction but `add_vault` moves the epoch and every lane (`BunkerNonces::after_admin_call`),
   so every text signed before it stops. `add_vault` changes no authority, scope or existing book.
5. The vault pays the rent of growth and gets back the rent of a shrink. An interface that can charge
   rent bounds the vault's SOL outflow by its `maxRent` input. The others state that no SOL leaves
   the vault. None states `noOtherOutflows`, because the vault's rent is an outflow.
6. `execute` enables its admin discriminators only for static implementations that the registry
   organization `bunker` publishes. `BegunIntent::steps` hands those calls back to the bunker.
   The bunker invokes them as the vault through the handle of its `Slab` and checks the account again.
   An admin call can resize the account. The bunker refuses all other calls to itself.
7. A relayer never sends an admin instruction at the top level: it fails without the vault's
   signature (`an_admin_call_that_the_vault_does_not_sign_is_refused`).

**Config authority.** A bunker can hand its admin instructions to one key, such as a cold key or a
Squads vault. The key sits in `BunkerV1.config_authority`, a `ConfigAuthority` in
`bunker-text/src/account.rs`. Zero bytes are `ConfigAuthority::Owner`, so the ten devnet bunkers
needed no migration.

1. Each admin instruction takes an `authority` signer, and one check accepts it (`admin::admits`).
   With no config authority, the signer must be the vault at the call's `vault_index`, as before.
   With one, the signer must be that key, and `vault_index` is not read.
2. So with a config authority, an admin intent that the owner signs fails with `WrongAuthority`.
   The config authority sends each instruction directly as a signer of the transaction, and pays
   or gets back its rent. A direct call runs no scope check, so the admin rules of the scope bind
   only the owner.
3. While the bunker has none, the owner sets one by `bunker/configAuthority.set`. Its text prints
   the full address and says that the key alone then changes the bunker. Once one is set, only it
   changes or clears it with `set_config_authority`. `None` gives the admin instructions back to
   the owner. The zero address is refused, because it reads back as no config authority.
4. Each change moves the epoch and every lane, as the other admin calls do.
5. The owner keeps `cancel` and every intent that is not an admin intent.

| Threat | Control | Test |
| :-- | :-- | :-- |
| Another organization's implementation requests a Bunker admin call | `execute` authorizes its own calls from a registry-owned `bunker` static implementation | `only_a_static_implementation_from_the_bunker_organization_supplies_own_calls` |
| The owner's key leaks and changes the scope or the owner | With a config authority, only that key signs an admin call | `a_config_authority_takes_the_admin_calls_from_the_owner` |
| Another key calls an admin instruction | `admits` accepts only the vault or the config authority | `an_admin_call_that_another_key_signs_is_refused` |
| A config authority lists a bunker under a victim's key, lets the victim fund it, then takes it back | A proposal lists nothing. `accept_owner` needs the new owner's proof, and `open` the owner's signature of the open text | `listing_a_bunker_under_a_key_that_did_not_sign_fails_at_accept_owner`, `listing_a_bunker_under_a_key_that_did_not_sign_fails_at_open` |
| A key other than the proposed one accepts | The commitment binds the owner, the kind and the expiry | `an_accept_by_another_key_than_the_proposed_one_fails` |
| A proposal stays usable after the owner changes its mind | The expiry, `cancel_owner_proposal`, and every admin call through the epoch | `an_accept_after_the_expiry_fails`, `an_accept_after_a_cancel_fails`, `an_accept_after_another_admin_call_fails` |
| An ML-DSA-44 accept text replays on another bunker or after the accept | The text names the commitment, which names the bunker and the epoch | `an_accept_text_for_another_bunker_or_replayed_after_accept_fails` |
| An accept closes another writer's signature buffer to its payer | Only a buffer that the payer wrote for the bunker is read and closed | `an_ed25519_accept_that_names_a_signature_buffer_fails` |
| An old config authority acts after a handover | The check reads the stored key on each call | `the_config_authority_calls_each_admin_instruction_directly` |
| A bunker with no config authority changes behaviour | Zero bytes are the owner, and the vault check is the old seeds check | `the_admin_recipes_read_the_fields_of_the_lookup_and_the_bunker`, `squads::admin` |
| The config authority is lost | Nothing recovers the admin calls. The owner still moves funds within the scope and cancels. | None |

**Program pause.** One account at the bunker program's PDA of `"pause"` holds the pause authority
and a `paused` flag. A pause stops every bunker at once during an incident.

1. Only the program's upgrade authority creates it, once, with `initialize_pause`, as the registry
   creates its config. It starts unpaused.
2. The pause multisig signs `set_paused` directly. A pause holds until the pause multisig ends it.
   Only the current program upgrade authority can set a new pause authority. Rotation clears the
   pause in the same instruction.
3. `execute` takes the pause account read-only, at its fixed address after the signature buffer,
   and refuses with `Paused` while it holds. Every later account of `execute` moves one place
   (`check-call`, `execute_accounts`). The service's history inserts the pause account into an
   execute that landed before the pause, so recorded transactions still read.
4. While paused, no intent runs, admin intents included. These keep running: `cancel`,
   `register_key`, `open`, `accept_owner`, the signature buffer calls, and the config authority's
   direct admin calls. So a bunker with a config authority can replace a stolen owner key while no
   funds move.
   A bunker without one can still cancel its texts.

```mermaid
stateDiagram-v2
    state "Bunker owner lifecycle" as Owner {
        [*] --> Active: Open with the default scope
        Active --> Active: Set config authority or change scope
        Active --> Proposed: Propose owner
        Proposed --> Active: New owner accepts
        Proposed --> Active: Cancel or expire proposal
        Proposed --> Active: Admin change moves epoch
    }
    state "Global program pause" as Program {
        [*] --> Executable: Initialize
        Executable --> Paused: Pause authority pauses
        Paused --> Executable: Unpause, or rotate pause authority
    }
```

The program pause applies to all bunkers independently of their owner proposals.

| Trust boundary | Failure and impact |
| :-- | :-- |
| Registry version accounts | A missing or invalid account stops execution. A compromised registry upgrade can change the publisher validation and the approved instructions. |
| Clock and loader | A missing Clock or invalid loader state prevents the dependent operation. |
| Pause multisig | A stolen pause key can hold the pause until the upgrade authority rotates the key. It cannot change Bunker ownership or sign as a vault. |
| Deployment authority | A lost upgrade authority prevents pause authority rotation. A stolen upgrade authority can replace the Bunker program. |

#### 4.7.4 What is formally verified

The property: the bunker changes its config authority or its owner proposal, or signs as a vault,
only when the current owner or the config authority signed something in that transaction. It
changes its owner only when the proposed owner proved its key in that transaction, for the proposal
that the bunker stores.

| Property | How it is proven |
| :-- | :-- |
| `owner`, `owner_kind`, `config_authority` and `owner_proposal` change only through writers that take a witness | Type: the fields are private to `state/bunker.rs`. `propose_owner`, `clear_owner_proposal` and `set_config_authority` take an `AdminApproved`, `accept_owner` takes a `ProvenOwner`, and `opened` takes an `OwnerApproved`. |
| A `ProvenOwner` exists only for the owner of the stored proposal, after its proof | Type: two constructors in `rotation`, each from a `StoredProposal`, whose one constructor compares the commitment and the expiry. `ProvenOwner::signed` takes an Anchor `Signer`, and `ProvenOwner::by_text` takes the ML-DSA-44 signature that `verify_as` accepts. Kani: `only_the_proposed_ed25519_key_proves_by_signing`. |
| An `OwnerApproved` exists only after the owner's scheme accepted the signature, of the owner's kind | Type: one constructor, at the end of `owner_signature::verify_as`. Kani: `the_owner_witness_needs_an_accepted_signature`. |
| An `AdminApproved` exists only for the config authority when one is set, and only for the vault PDA of the call's index when none is set | Type: one constructor in `admin`, from an Anchor `Signer`. Kani: `admits_only_the_config_authority_or_the_vault`. |
| The writers change only their own field | Kani: `the_owner_writer_changes_only_the_owner_and_the_proposal`, `the_proposal_writers_change_only_the_proposal`, `the_config_authority_writer_changes_only_the_config_authority`. |
| The bunker signs as a vault only after `verify` returned in the same execution | Type: only `ApprovedVault::signer_seeds` gives vault seeds, and only `VaultSigner::approve`, which consumes an `OwnerApproved`, makes an `ApprovedVault`. `inner-intent` takes the PDA's address to check and render the intent, and the seeds only in `BegunIntent::steps`. |
| No other file builds vault seeds or adds a signing call, and each witness has one constructor file | Pinning test: `tests/vault_signing.rs` (`only_the_approved_vault_builds_signing_seeds`, `only_the_known_calls_sign`, `each_witness_has_one_constructor_file`). |
| The signature covers exactly the rendered part and the suffix | Kani: `signature_accepts_only_the_raw_text`. |

CI runs every harness on each pull request and each push to `main` (the `kani` job), so a change
that breaks a proof fails its checks.

The harnesses stub what Kani cannot run. `anchor_lang::find_program_address` is a syscall, so a
stub returns any address and asserts the seeds and the program. `brine_ed25519::verify_strict`
accepts or refuses any signature, so the harnesses assume nothing of Ed25519.

Assumed and not proven:

1. The Solana runtime: that a `Signer` signed the transaction, that a PDA signs only through its
   program's seeds, and that the PDA derivation is collision free.
2. The Ed25519 and ML-DSA-44 implementations. The ML-DSA-44 path has no harness.
3. The registry's rendering of the text, and its check that the instructions are what the
   implementation builds.
4. That the text that the owner chose to sign is what the owner meant to authorize.
5. An `OwnerApproved` names no bunker. Each handler verifies its own bunker's owner, and a witness
   does not outlive its handler.

#### 4.7.5 Future work: guard program

Not built. This section states the design that the `wrapper:` rule (4.7.2) and the config authority
(4.7.3) prepare for. A guard adds spending policy to a bunker without a change to the bunker.

1. A `policy.guard` intent wraps an inner intent, as `guard <inner intent>`, the way
   `multisig.propose` states an inner intent.
2. Its builder emits `guard.before`, the inner intent's instructions, and `guard.after`. The
   registry builds the intent again and compares the instructions (4.6), so a caller cannot drop
   the guard calls.
3. The guard program is a separate program. Its state is at `PDA["policy", vault]`, and only the
   bunker's config authority changes it.
4. The state lists the inner intents that the guard allows. Each has:
   - a delay, which an earlier `policy.schedule` intent starts;
   - a cooldown between runs;
   - a circuit breaker on the vault's holdings;
   - minimum, maximum or equal limits on the inputs.
5. The circuit breaker limits the loss of holdings, as an absolute amount or as a percent of the
   holdings before the run. Its window decays linearly. This is the logic of Helium's circuit
   breaker. The guard does not depend on Helium code.
6. The holdings are only the vault's lamports and the token accounts that the vault owns. So a
   guarded bunker can still use Squads, swaps and lending, which move value into other accounts.
7. The bunker's scope permits only `wrapper:` the guard implementation. The bunker then checks the
   guard and not the inner intent, and the guard holds the list of inner intents.
8. The guard holds no signer and cannot move funds. But it holds the inner scope, so a bug in it can
   let an inner intent through. The registry's approval and rebuild checks still apply to that
   inner intent.

#### 4.7.6 Owner signers on mainnet

The bunker checks only that the owner's key signed the text. The signer must show the owner the
text that it signs, so the signer is part of the design. A signer renders the text itself, from
the chain. It never shows text that a wallet page or the service supplies.

| Owner key | Signer on mainnet | What shows the text |
| :-- | :-- | :-- |
| Ed25519 | A hardware wallet that signs Solana off-chain messages, such as Ledger, or a wallet that signs messages | The device or the wallet. A Ledger shows an off-chain message of up to 1,212 bytes. |
| ML-DSA-44 | An ML-DSA-44 signer outside the wallet page, such as a browser extension | The signer. It renders the text with the verifier and shows it before it signs. |

No hardware wallet signs ML-DSA-44 today, so the ML-DSA-44 signer is software. Its rules:

1. It holds the key outside every web page's origin, so no script in the wallet page can read the
   key or make it sign.
2. The wallet page sends it only the unsigned execute: the args and the account keys. The signer
   reads the documents and accounts, renders the text, and signs only that text.
3. It reads each document from two RPC providers and refuses a mismatch, as the verifier of 4.5
   does.
4. It loads no remote code. Each release is built from a reviewed commit, and its hash is
   published.
5. It asks the owner to approve each signature, with user verification such as a passkey.

On devnet, a passkey signs in the wallet's origin. That route is a demo. A mainnet build of the
wallet refuses it: `SignerOriginOf<"mainnet">` does not accept the wallet's origin as the passkey's
relying party, so a mainnet build that keeps it fails `tsc`.

### 4.8 Versions and compatibility

Interfaces and implementations use semver, and a version is published once. An intent can name a
range, which resolves against the head (4.10). `prepare` pins the exact version.

| Change | Interface | Implementation |
| :-- | :-- | :-- |
| Major | An input or output removed or retyped, or a postcondition loosened | A new builder, call, or endpoint, a changed static instruction or flow step, or a loosened postcondition |
| Minor | An optional input added, a postcondition tightened, or input sources, witness sources, intent checks, label kinds, or `"affects": false` added or changed | A postcondition tightened, an optional input handled, or a funder slot, an account kind, or stated signers added |
| Patch | Display wording | Message wording, or a read binding added or changed |

An implementation binds its interface's inputs and outputs by position, so a later version in a
major keeps each input, output, landed output, and postcondition of the version below it at its
position, and adds only optional inputs, landed outputs, and postconditions.
`sdp_intents_spec::check_minor_successor` owns the rule. `publish` checks a new interface version
against the live versions on each side of it in its major, and the compiler checks it against the
catalog.

**Spec version.** Each document states `"spec": "sdp-intents@2"`, and its header holds the version
byte `2`. A reader refuses any other version, so a document has one encoding. The message names no
spec version, because the ids fix it. A reader rejects an unknown key or code, because an ignored
check is a loosened check.

**Value types.** `u8` to `u128`, `i8` to `i128`, `bool`, `address`, `mint`, `string`, `bytes`, and
arrays of them, and `intent` (4.7). An `intent` input is an intent that the signer states, at most
one for each interface. An `intent` output is one that the recipe's accounts hold. In JSON an
integer is a string, an address is base58, and an absent value is `null`.

An input whose display names a mint is an amount: base units as a string, such as `"1626367"`, or `{
"decimal": "1.626367" }`. The service converts a decimal with the mint's decimals, and refuses more
fractional digits than the mint has. The documents and `begin_intent` see only base units.

A display can name the mint by an output, such as a vault's share mint in `vault.withdraw`. Such an
amount takes a decimal only when the implementation binds the output to an account. The service
resolves the account with the amounts at zero, then converts. Otherwise the amount takes base
units. An account address must not depend on an amount.

### 4.9 Binary form and limits

The binary form is canonical. JSON is the authoring form, and `sdp-intents-compiler` compiles it.
The registry and onchain readers use only the binary form.

1. Each table is an array of one fixed-size alignment-1 entry type, read in place as `&[T]`.
2. A variant is a tag and a 6-byte payload of indexes. A list is a `RangeV1` into another table.
3. Addresses are in one table and named by 1-byte index. Only names, templates, and literals are
   in the byte pool. There are no optional fields.
4. A view holds references only, allocates nothing, and fits the 4 KB SBF stack frame. `parse`
   checks every table, code, index, and range once. `parse_published` skips those checks for a
   document that the registry published. An accessor still fails on an index out of bounds.
   `parse` builds only off chain. `publish` calls `parse_without_hints`, which reads each
   client-hint table as opaque bytes: the table lies inside the document, and its count is within
   its limit. The client hints are the input sources and reads, the witness sources, the intent
   checks, the keywords, the rank rule, the suggestions and input kinds, the landed outputs, the
   events and outcomes, the compute nodes, the read bindings, and the `applies` messages. No program
   reads one. A document whose hints fail `parse` still publishes, and every client refuses it.
5. `parse` checks that each name is an id part. `publish` also checks that the name hashes to the
   id's `name_hash`, through `NameHasher`, so a message names the document that the seeds name.
6. A template is readable only through `Template::parts`, which refuses literal text that is not
   printable ASCII or that holds `|`, and a placeholder that the template's place cannot name. An
   implementation's message and an interface's text name no account. `parse` walks each template,
   and each render walks it again, so a document that `parse_published` read is checked too.

```rust
#[repr(C)] pub struct DocumentHeaderV1 { pub magic: [u8; 4], pub version: u8, pub kind: u8, pub body_len: PodU16 }
#[repr(C)] pub struct SemverV1 { pub major: PodU16, pub minor: PodU16, pub patch: PodU16 }
#[repr(C)] pub struct DocumentIdV1 { pub publisher: [u8; 32], pub name_hash: [u8; 32], pub version: SemverV1 }
#[repr(C)] pub struct DocumentRefV1 { pub id: DocumentIdV1, pub name: PoolRefV1 }
#[repr(C)] pub struct PoolRefV1 { pub offset: PodU16, pub len: PodU16 }
#[repr(C)] pub struct TableRefV1 { pub offset: PodU16, pub count: u8 }
#[repr(C)] pub struct RangeV1 { pub first: u8, pub count: u8 }
#[repr(C)] pub struct ValueRefV1 { pub source: u8, pub index: u8 }

#[repr(C)]
pub struct InterfaceDocV1 {
    pub header: DocumentHeaderV1,
    pub id: DocumentIdV1,
    pub name: PoolRefV1,
    pub display: PoolRefV1,
    pub inputs: TableRefV1,
    pub outputs: TableRefV1,
    pub post_conditions: TableRefV1,
    pub addresses: TableRefV1,
    pub literals: TableRefV1,
    pub output_amount_mints: TableRefV1,
    pub landed_outputs: TableRefV1,
    pub suggestions: InterfaceSuggestionsV1,
    pub reads: TableRefV1,
    pub read_inputs: TableRefV1,
    pub input_sources: TableRefV1,
    pub keywords: TableRefV1,
    pub witness_sources: TableRefV1,
    pub intent_checks: TableRefV1,
    pub pool: PoolRefV1,
    pub flags: u8,
}

#[repr(C)]
pub struct ImplementationDocV1 {
    pub header: DocumentHeaderV1,
    pub id: DocumentIdV1,
    pub implements: DocumentIdV1,
    pub cluster: [u8; 32],
    pub recipe_kind: u8,
    pub name: PoolRefV1,
    pub message: PoolRefV1,
    pub url: PoolRefV1,
    pub applies: TableRefV1,
    pub applies_messages: TableRefV1,
    pub post_conditions: TableRefV1,
    pub addresses: TableRefV1,
    pub accounts: TableRefV1,
    pub seeds: TableRefV1,
    pub instructions: TableRefV1,
    pub instruction_accounts: TableRefV1,
    pub segments: TableRefV1,
    pub output_bindings: TableRefV1,
    pub literals: TableRefV1,
    pub names: TableRefV1,
    pub events: TableRefV1,
    pub event_fields: TableRefV1,
    pub event_types: TableRefV1,
    pub landed: TableRefV1,
    pub event_filters: TableRefV1,
    pub outcomes: TableRefV1,
    pub outcome_outputs: TableRefV1,
    pub compute_nodes: TableRefV1,
    pub computed_outputs: TableRefV1,
    pub read_bindings: TableRefV1,
    pub funder_slots: TableRefV1,
    pub account_kinds: TableRefV1,
    pub authorities: TableRefV1,
    pub stated_signers: StatedSignersV1,
    pub own_inputs: TableRefV1,
    pub own_input_kinds: TableRefV1,
    pub own_input_sources: TableRefV1,
    pub read_inputs: TableRefV1,
    pub steps: TableRefV1,
    pub step_inputs: TableRefV1,
    pub flow_max_tier: u8,
    pub shielded: ShieldedV1,
    pub pool: PoolRefV1,
}

#[repr(C)] pub struct AppliesV1 { pub kind: u8, pub value: ValueRefV1, pub owner: u8, pub discriminator_len: u8, pub discriminator: [u8; 8] }
#[repr(C)] pub struct PostConditionV1 { pub check: u8, pub args: [ValueRefV1; 3], pub programs: RangeV1 }
#[repr(C)] pub struct AccountV1 { pub name: PoolRefV1, pub flags: u8, pub source: u8, pub payload: [u8; 6] }
#[repr(C)] pub struct SegmentV1 { pub source: u8, pub encoding: u8, pub payload: [u8; 6] }
#[repr(C)] pub struct InstructionV1 { pub program: u8, pub accounts: RangeV1, pub segments: RangeV1 }
#[repr(C)] pub struct OutputBindingV1 { pub output: u8, pub account: u8 }
#[repr(C)] pub struct LiteralV1 { pub value_type: u8, pub bytes: PoolRefV1 }
#[repr(C)] pub struct NameV1 { pub label: PoolRefV1, pub source: u8, pub payload: [u8; 6] }

#[repr(C)] pub struct InputV1 { pub name: PoolRefV1, pub value_type: u8, pub flags: u8, pub amount_mint: ValueRefV1 }
#[repr(C)] pub struct OutputV1 { pub name: PoolRefV1, pub value_type: u8 }
#[repr(C)] pub struct LandedOutputV1 { pub name: PoolRefV1, pub value_type: u8, pub amount_mint: ValueRefV1 }
#[repr(C)] pub struct InterfaceSuggestionsV1 { pub owner: [u8; 32], pub name: PoolRefV1, pub input_kinds: TableRefV1 }
#[repr(C)] pub struct InputKindV1 { pub input: u8, pub kind: PoolRefV1 }
#[repr(C)] pub struct InterfaceReadV1 { pub name: PoolRefV1, pub interface: DocumentRefV1, pub inputs: RangeV1 }
#[repr(C)] pub struct ReadInputV1 { pub name: PoolRefV1, pub value: ValueRefV1 }
#[repr(C)] pub struct InputSourceV1 { pub input: u8, pub kind: u8, pub payload: [u8; 6] }
#[repr(C)] pub struct WitnessSourceV1 { pub output: u8, pub read: u8, pub intent: PoolRefV1 }
#[repr(C)] pub struct IntentCheckV1 { pub output: u8, pub builds: u8, pub rent_payer: u8 }

#[repr(C)] pub struct ComputeNodeV1 { pub op: u8, pub value_type: u8, pub payload: [u8; 6] }
#[repr(C)] pub struct ReadBindingV1 { pub read: PoolRefV1, pub implementation: DocumentRefV1, pub inputs: RangeV1 }
#[repr(C)] pub struct EventV1 { pub name: PoolRefV1, pub program: ValueRefV1, pub discriminator: [u8; 8], pub fields: RangeV1 }
#[repr(C)] pub struct EventFieldV1 { pub name: PoolRefV1, pub field_type: u8 }
#[repr(C)] pub struct EventTypeV1 { pub kind: u8, pub payload: [u8; 3] }
#[repr(C)] pub struct LandedV1 { pub output: u8, pub kind: u8, pub payload: [u8; 6] }
#[repr(C)] pub struct EventFilterV1 { pub path: PoolRefV1, pub value: ValueRefV1 }
#[repr(C)] pub struct OutcomeV1 { pub name: PoolRefV1, pub event: u8, pub filters: RangeV1, pub message: PoolRefV1, pub outputs: RangeV1 }
#[repr(C)] pub struct StepV1 { pub name: PoolRefV1, pub interface: DocumentRefV1, pub implementation: DocumentRefV1, pub inputs: RangeV1,
                               pub recover: DocumentRefV1, pub recover_implementation: DocumentRefV1, pub recover_inputs: RangeV1 }
#[repr(C)] pub struct StepInputV1 { pub name: PoolRefV1, pub value: ValueRefV1 }
#[repr(C)] pub struct FunderSlotV1 { pub program: ValueRefV1, pub account: u8, pub data_prefix: PoolRefV1, pub prefund_lamports: PodU64 }
#[repr(C)] pub struct AccountKindV1 { pub name: PoolRefV1, pub owner: ValueRefV1, pub discriminator: PoolRefV1, pub data_len: PodU16, pub authorities: RangeV1 }
#[repr(C)] pub struct AuthorityV1 { pub offset: PodU16, pub tag: PoolRefV1 }
#[repr(C)] pub struct StatedSignersV1 { pub program: ValueRefV1, pub seeds: RangeV1, pub first: u8 }
#[repr(C)] pub struct ShieldedV1 { pub protocol: u8, pub deposits: u8, pub withdrawals: u8, pub circuit: DocumentRefV1 }
```

`IntentDocV1` holds both ids at exact versions, the option flags, and each input in borsh: the
interface's inputs, then the implementation's. Every part of a recipe is a plain field of the fixed
part. A table that the recipe does not use is empty, and the flow's tier and the shielded part are
zero unless the recipe is theirs, so a document has one encoding. `const` assertions pin the size of
each fixed part, 169 bytes for an interface and 373 for an implementation, and its offsets.

- `output_amount_mints` holds one `ValueRefV1` for each output: the mint of its `amount` display,
  or source `0`. An `amount` display can name its mint as an address of the addresses table.
- `InterfaceSuggestionsV1` names the labels list that suggests input values (4.5). An
  `InputKindV1` names an input's label kind, or an output's when `input` has bit `0x80` set.
- `InterfaceReadV1` names a read interface at its lowest version, and a range of `ReadInputV1`, each
  bound to an input or a literal (4.21). `InputSourceV1` holds `1` from (the read's index and the
  output's name), `2` default (a `ValueRefV1`), or `3` new.
- A `WitnessSourceV1` names a read and its `intent` output. Each `IntentCheckV1` holds three indexes
  into the read's own outputs (4.20).
- `applies_messages` holds no entry, or one `PoolRefV1` for each `applies` hint. A bound hint holds
  its `u64` bound in `discriminator`, and an extension hint a Token-2022 extension type as a `u16`.
- The account flag `4` marks the stated payer (4.7). The names table holds `NameV1` entries (4.5).
- The event, field, type, landed, filter, outcome, and outcome output tables hold the landed
  bindings and a flow's outcomes (4.1, 4.19). An outcome output is a `LandedV1` of the outcome's
  event. The event filters and the outcome tables are empty unless the recipe is a flow.
- `computed_outputs` holds one compute node index for each output of the interface, and is empty
  unless the recipe is a read (4.20).
- A `ReadBindingV1` names a read of the interface, the lowest version of the implementation that
  serves it, and a range of `read_inputs`, which reuse `ReadInputV1` (4.21). A read binds nothing.
- `FunderSlotV1` and `AccountKindV1` hold a program as a `ValueRefV1` of an address or an account. A
  prefix, a discriminator, a tag, and a kind's name are in the pool (4.5).
- `own_inputs`, `own_input_kinds`, and `own_input_sources` reuse `InputV1`, `InputKindV1`, and
  `InputSourceV1`, whose `read` indexes the read bindings. Value source `11` names an
  implementation input by its place, so a reader requires `n + m` values in an intent.
- A postcondition can name a literal only as its amount, an unsigned integer such as `0`.

| Code | Values |
| :-- | :-- |
| `ValueRefV1` source | `0` none, `1` input, `2` output, `3` payer (`0` fee, `1` rent), `4` account, `5` address, `6` literal, `7` builder bumps, `8` the interface version account of a stated intent input, `9` its implementation version account, `10` the stated build, `11` implementation input |
| Account flag | `1` writable, `2` signer, `4` stated payer |
| Account source | `1` value, `2` static, `3` PDA, `4` ATA, `5` account bytes |
| Segment source | `1` literal, `2` reference, `3` account bytes |
| `applies` | `1` owner, `2` input present, `3` input absent, `4` input equals, `5` input not equals, `6` input at least, `7` has extension, `8` lacks extension |
| Check | `1` outflow, `2` inflow, `3` `noOtherOutflows`, `4` `invokesOnly`, `5` `delegates`, `6` `noDelegate`, `7` `closes` |
| Event type | `1` scalar: a value type in the first payload byte, and zero bytes after it |
| Landed binding | `1` sum (event, fields joined by `+`), `2` increase, `3` decrease (owner, mint) |
| Recipe | `1` static, `2` program, `3` remote instructions, `4` remote transaction, `5` shielded, `6` flow, `7` read, `8` remote outputs |
| Interface flag | `1` read |
| Input flag | `1` signer, `2` optional, `4` no effect, `8` rank higher, `16` rank lower |
| Input source | `1` from, `2` default, `3` new |
| Compute node | `1` value, `2` field, `3` exists, `4` length, `5` rent, `6` add, `7` sub, `8` mulDiv, `9` equals, `10` select, `11` and, `12` or, `13` ensure |
| Value type | `1` to `10` integers, `11` bool, `12` address, `13` mint, `14` string, `15` bytes, `16` intent output, `17` stated intent input, `0x80` plus a code for an array, and `0x40` on an optional output |

Only a program recipe's builder call can name sources `7` and `10`. The compiler is deterministic:
a decompile and compile gives the same bytes. `sdp_intents_spec::limits` holds the limits, and the
compiler and `publish` check each document against it. The compiler's writer fails a document whose
count or offset does not fit its field, so no element of the JSON is dropped without a finding.

| Limit | Value |
| :-- | :-- |
| Document | 10,000 bytes, so a version account fits a 10,240-byte CPI allocation |
| Byte pool, template | 4,096 and 256 bytes |
| Inputs, outputs, postconditions, literals | 32, 32, 16, 32 |
| Reads, read inputs, compute nodes, read bindings, implementation inputs | 8, 32, 64, 8, 8 |
| `applies` hints, keywords | 4, 8 |
| Funder slots, account kinds, authorities | 8, 4, 8 |
| Data prefix, discriminator, tag, kind name | 8, 8, 4, and 32 bytes |
| Addresses, accounts, seeds, instructions, segments | 32, 32, 32, 12, 48 |
| Instruction accounts, names | 128, 32 |
| `read` address depth, builder rounds | 4, 4 |
| Flow steps, step inputs | 8, 128 |
| Events, event fields, event types, event filters, outcomes, outcome outputs | 8, 64, 64, 16, 4, 32 |
| Circuit sources | 8 |

### 4.10 Registry

The registry is an Anchor v2 program with zero-copy accounts. A program cannot read the genesis
hash, so the build sets the one cluster that a deployment serves: mainnet by default, or devnet or
testnet by feature. `sdp-intents-spec` holds the one table of cluster names and hashes. `publish`
refuses an implementation for another cluster (`WrongCluster`).

An organization owns interfaces and implementations. Anyone can propose an implementation for any
interface.

**Organizations.** At launch, the config's admin creates each organization, with the requester's key
as its authority, so no one takes a name such as `solana` before its owner. A request is a pull
request that adds `<organization>/organization.json`, which the admin's multisig votes on. The admin
can open creation to anyone, and close it again. Only the program's upgrade authority creates the
config, once, so no one can take it between the deploy and its first use. `create_organization`
refuses until the config exists.

| Account | Seeds | Contents |
| :-- | :-- | :-- |
| `RegistryConfigV1` | `"config"` | The admin, and whether only the admin creates organizations |
| `OrganizationV1` | `"org"`, SHA-256 of the name | Authority and name |
| `VersionIndexV1` | `"index"`, kind, organization, name hash | Authorities, head, versions, and approved implementations |
| `InterfaceV1`, `ImplementationV1` | Kind seed, organization, name hash, version | Publish slot and the document |
| `BufferV1` | `"buffer"`, writer, a `u32` | A document while it uploads |
| `LabelsV1` | `"labels"`, owner, SHA-256 of the name | The kinds, then the entries `LabelV1 { address, kind: u8, label_len, label: [u8; 30] }` (4.5) |

```rust
#[repr(C)] pub struct VersionEntryV1 { pub version: SemverV1, pub publish_slot: PodU64, pub approved: PodBool, pub removed: PodBool, pub tier: u8 }

#[repr(C)]
pub struct VersionIndexV1 {
    pub kind: u8,
    pub organization: Address,
    pub name_hash: [u8; 32],
    pub update_authority: Address,
    pub approve_authority: Address,
    pub interface: Address,
    pub approve_new_versions: PodBool,
    pub has_head: PodBool,
    pub head: SemverV1,
    pub version_count: PodU32,
    pub approved_count: PodU32,
    pub deprecated: PodBool,
    pub replaced_by: Address,
    pub end_of_life: PodU64,
}
```

1. An index ends with two unbounded lists: its sorted version entries, then the addresses of an
   interface's approved implementations. Discovery needs no `getProgramAccounts`.
2. An authority of `Address::default()` means the organization's authority.
3. A version of an implementation is approved when the interface's list holds the implementation
   and the version's `approved` is set. Only the interface's approve authority changes either. An
   `approve` that lists the implementation first clears the `approved` of every other version, so
   a listing revives no earlier approval. An unlisting reads the implementation index only as a key
   in the list, so it works on an index that no longer parses.
4. With `approve_new_versions`, `publish` approves a new version of an approved implementation,
   unless the version's trust tier (4.16) is worse than the highest approved version's. A flow's
   tier is the worst tier of its steps, which other documents hold, so the flow only states it.
   The policy never approves a flow version, and the approve authority approves each one. The
   service refuses a later step version above the stated tier. An approve authority that turns on
   `approve_new_versions` trusts the implementation's publisher to ship later versions with no new
   review. This is an accepted authority.
5. A range resolves to the highest version that is not above the head. A version above the head is
   reachable only by its exact version, so a publisher can test before it moves the head.
6. `remove` closes a version account and keeps its entry, and `publish` refuses a version that
   exists. So an id names one document forever.
7. The first version of a name creates its index. Only the organization authority publishes it,
   and the new index's authorities are the organization authority. An implementation's index links
   to the interface index that `publish` checked against its `implements`, and the link never
   changes. A later `publish` never rewrites the index.
8. A stolen update authority can publish, move the head, remove, and deprecate. It cannot change a
   published version, and the approve authority can unapprove at any time.
9. A deprecation (`update_index`) marks an interface or an implementation deprecated, with an
   optional end of life and a replacement of the same kind, and of the same interface for an
   implementation. A deprecated document still plans. The service ranks it last in `matches`, and warns in the first
   answer of a request that pins one. An index file states `"deprecated": { "replacedBy":
   "chewing.glass/other", "endOfLife": "2027-06-30" }`.
10. A reader groups an organization's documents by the parts of the name before each `.`, so
    `vault.deposit` is under `vault`.

| Instruction | Signer | Effect |
| :-- | :-- | :-- |
| `initialize_config` | Program upgrade authority | Creates the config with an admin and a definition pause authority, with organizations gated |
| `set_config` | Admin | Moves the admin, or gates or opens organization creation. It never changes the pause authority. |
| `create_organization` | The admin while gated, otherwise any key | Creates an organization, whose authority need not sign |
| `set_organization_authority` | Organization authority | Changes it |
| `write_buffer`, `close_buffer` | Any key, the buffer's writer | Uploads a document in parts |
| `publish` | Update authority, or the organization authority for the first version | Checks the buffer's SHA-256, `parse`, the limits, the ids, the cluster, and an implementation's message (4.5, rules 2 and 3) |
| `update_index` | Update authority | Moves the head, moves the update authority, or sets the deprecation |
| `remove` | Update authority | Removes a version that is not the head |
| `update_approvals` | Interface's approve authority | Moves the approve authority, or sets the approval policy |
| `approve`, `unapprove` | Interface's approve authority | Approves a version, lists the implementation, or takes it off the list |
| `begin_intent` | None | Checks the instructions after it in the transaction, and its flow step, and writes the guards to the fee payer's scratch account (4.6) |
| `begin_inner_intent` | None | Checks an intent against instructions passed as data, and writes its guards and its part of the text to the scratch account. A program calls it by CPI (4.7) |
| `end_intent` | None | Evaluates the guards after the span or the caller runs, and closes the scratch account to its payer (4.5) |
| `label_bunker_vault` | The bunker PDA of the create key, by CPI from `open` and `add_vault` | Writes vault `n` as `Vault <n>` into the vault's book, unless the book names the vault already (4.5, 4.7) |
| `set_definition_paused` | Definition pause authority | Pauses or unpauses one interface or implementation |
| `set_definition_pause_authority` | Definition pause authority | Hands the role to another key |

**Definition pause.** A global pause authority can switch off any interface or implementation
fast, such as a malicious builder. It is separate from each interface's approve authority.

1. Each version index ends its fixed part with a `paused` flag. A published version account never
   changes, so the flag cannot sit on a version. The flag added one byte to `VersionIndexV1`.
2. The pause authority sits in the config. `initialize_config` names it, and after that only the
   pause authority moves it (`set_definition_pause_authority`). `set_config` has no field for it,
   so a stolen admin key cannot undo a pause.
3. `check_indexes` refuses a paused interface or implementation with `DefinitionPaused`. Every intent
   that a check uses passes its two indexes there: its own, a flow's and each step's, each stated
   intent's and each witness's. A Squads stored check passes the same indexes when Squads executes,
   so a pause after a proposal stops its execution. The check fails closed: an index that does not
   parse refuses.
4. `registry.setDefinitionPaused` (a change of the registry builder `build_admin_v1`) and
   `registry.setDefinitionPauseAuthority` (a static recipe) state each change as text, so a pause
   multisig reads it. These intents run through `begin_intent`. So while their own documents are
   paused, the pause multisig signs `set_definition_paused` directly.
5. While a document is paused, every other intent runs, and so does each administration
   instruction that a key signs directly. The service refuses to plan a paused document
   (`paused`), lists `paused` beside the deprecation, and leaves a paused implementation out of
   matches. The planner's simulation fails with `DefinitionPaused`.

**Administration as intents.** The `registry.*` interfaces of `chewing.glass` make each change that an
authority signs an intent: approve, unapprove, set the head, remove, deprecate, clear the
deprecation, set an authority, set the approval policy, and publish. A multisig whose vault holds an
authority proposes the change as a stated intent (4.7). The registry's own `build_admin_v1`
instruction builds each change. Each implementation states its change as the variant tag after the
discriminator. The changes take each document as its id, such as
`chewing.glass/bpf.program.upgrade@1.1.0`, and derive the accounts from the SHA-256 of that text, so the id in
the message is the document that the change touches. The outputs name what changes: the approved
versions after the change, or the head or the authority that it replaces.

1. `begin_intent` calls these builders by CPI into the registry itself. Under a Squads proposal,
   the registry, not the Squads builder, calls them to check the stated build (4.7).
2. Only `publish` is an intent of an upload. A writer fills the buffer with no authority check. The
   message names the document's id and SHA-256 from the buffer, so a buffer that changes after the
   plan fails `begin_intent`. A missing index is created, with the organization authority as its
   authorities.
3. A span can hold the registry's administration instructions, but no instruction that checks
   intents, such as `begin_intent`.
4. The config and the organizations are intents too, so a multisig can hold every registry
   authority. `registry.setOrganizationsGated` and `registry.setAdmin` are static recipes on the
   config. `registry.createOrganization`, `registry.addLabels`, and `registry.removeLabels` run
   registry builders, because each derives an account from the SHA-256 of a name. Only
   `initialize_config` stays outside, because the upgrade authority runs it once.
5. A builder refuses only what decides its text: an id that does not parse, a document that does
   not exist or whose name is ambiguous, and a change that does nothing. The registry instruction
   checks each authority and each state when it runs, also when a Squads proposal executes later.

### 4.11 Token transfers

| Implementation | Recipe | For |
| :-- | :-- | :-- |
| `system.token.transfer` | Static | Native SOL: the System program as the mint, selected by an `equals` hint |
| `splToken.transfer` | Static | An SPL Token mint, with no memo |
| `token2022.transfer` | Builder | A Token-2022 mint without a transfer fee config |
| `token2022.transfer.withTransferFee` | Builder | A Token-2022 mint with a transfer fee config. The message adds `less transfer fee that mint withholds`. |

An extension hint picks the Token-2022 implementation, and `begin_intent` checks it again. A mint
gets its extensions before it is initialized, so a mint without a transfer fee config never gets one.
`token2022.transferAll` and `token2022.transferAll.withTransferFee` split the same way.

The builder library's `token2022` module handles each extension, and `token-2022-builder` calls
it. No interface names an extension.

The published `token.transfer` interface caps gross sender debit. The System and SPL Token
implementations require exact recipient credit. Token-2022 can withhold a fee. The private
implementation binds the recipient and amount in the note statement. The
`token.transferAll` interface requires closing the source account. Its implementation
chooses the recipient instruction and the fee policy. A scope for either interface can
include implementations with different receipt guarantees. A scope that requires exact
credit can select an implementation that enforces it.

The payment interfaces give the caller a choice of receipt contract.

| Interface | Receipt |
| :-- | :-- |
| `token.payment@1.0.0` | Exact recipient credit in the requested SOL or SPL Token amount. |
| `token.netPayment@1.0.0` | Token-2022 recipient credit of at least the requested minimum. A separate input caps the gross debit. |
| `token.paymentAll@1.0.0` | SPL Token or Token-2022 recipient credit of at least the requested minimum, with source closure. |
| `token.privatePayment@1.0.0` | A Privacy Rings note with the requested owner, mint, and amount in the verified spend statement. |

The public payment assertions read recipient balances onchain. A changed transfer fee can make
the minimum fail and roll back the debit. Private payment evidence depends on the spender's
local verification and the Privacy Rings program.

| Extension | Builder |
| :-- | :-- |
| `TransferHook` | Resolves the extra accounts, in rounds. A destination that the transfer creates reads as the mint and the owner that the ATA program writes. A meta that asks for a signer is refused (`hookNeedsSigner`), because Token-2022 passes none. |
| `MemoTransfer` on the destination | Adds the memo, or refuses with `memoRequired` |
| `TransferFeeConfig` | Uses `transferChecked`. The display shows the amount after the fee. |
| `NonTransferable`, paused `Pausable`, `InterestBearingConfig`, `ScaledUiAmountConfig` | Refuses |
| `PermanentDelegate` | The display warns that the delegate can move the tokens |

SDP sends from the owner's largest token account. The implementations use the owner's ATA, because
a recipe cannot search accounts by owner.

### 4.12 Earn precedent

`EarnVaultTransactionPlan` splits building from signing, as a plan does here. `providerTransaction`
becomes a tier 3 transaction (4.16), `sponsoredPrograms` becomes `invokesOnly`, capabilities by
method become separate interfaces, and an SDK per provider becomes a builder. ADR 0002, "money out
beats money off", becomes a registry rule: no `vault.deposit` implementation without a
`vault.withdraw` implementation for the same vaults.

| Earn plan | This design |
| :-- | :-- |
| `EarnVaultInstruction` | The same shape |
| `assetIdentity` against the catalogue | The `asset` input and the `shareMint` output, bounded by postconditions |
| `providerTransaction` | A provider's signed transaction, at tier 3 (4.16) |
| `sponsoredPrograms(cluster)` | `invokesOnly` |
| Capabilities by method presence | Separate interfaces, such as `vault.deposit` and `vault.withdraw` |
| An SDK per provider | A builder per provider, ideally in the provider's program |

ADR 0002, "money out beats money off", becomes a registry rule: no `vault.deposit` implementation
without a `vault.withdraw` implementation for the same vaults.

### 4.13 Definitions and CLI

The definitions live in `definitions/<organization>/` as JSON: an `organization.json`, and
a folder for `interfaces`, `implementations`, and `circuits`. A dot in a name is a folder, and a part
of a name is camelCase. An implementation's name is its protocol, then its product when it has one,
then the interface that it implements, such as `kamino.vault.withdraw` and
`jupiter.lend.vault.withdraw`. A protocol that serves one interface family leaves the family out,
such as `squads.v4.propose` and `splToken.transfer`.

A document with one version is one file, such as `implementations/kamino/vault/withdraw.json`, and
that version is the head. A document with several versions is a folder of `<version>.json` files.
The `index` key of one file holds the registry settings: the authorities, the approval policy, the
approvals, and the deprecation. In a folder, `"head": true` in it marks the head. The compiler skips
`index`. The catalog keeps every version, and a range resolves to the highest version that it
covers, in semver order. An organization's labels lists are `<organization>/labels/<name>.json` (4.5). The registry
follows the repository.

| Command | Effect |
| :-- | :-- |
| `sdp-intents lint` | Checks the schema, the round trip, references, encodings, `implements`, version bumps, and approvals. The tree must deploy to an empty registry: the lower bound of each `implements` range and of each read binding is the version that the tree holds. |
| `sdp-intents plan` | Prints the steps that make the registry hold the definitions. It refuses a tree that `lint` refuses, and a published version whose bytes differ. |
| `sdp-intents apply [--multisig <multisig>]` | Sends those steps. With `--multisig`, each step that needs the authority is a registry intent (4.10) nested in `multisig.propose`, and `--execute` approves and executes it with the keypair. A publish then creates its index, and an approval lists its implementation. A gated organization's creation, an authority move, a deprecation, and a labels change are registry intents too. Only a buffer write needs the writer's key. |
| `sdp-intents multisig-create [--member <address>] [--threshold <n>]` | Creates a multisig through `multisig.create` |
| `sdp-intents init-registry --admin <key> --pause-authority <key>` | Creates the config, signed by the upgrade authority, once |
| `sdp-intents set-organizations-gated on\|off`, `set-registry-admin <key>` `[--multisig <multisig>]` | Changes the config as the admin, or proposes `registry.setOrganizationsGated` or `registry.setAdmin` to the admin vault's multisig |
| `sdp-intents prepare <request> --rpc <url>` | Plans a one-step request over RPC, with no service |
| `sdp-intents verify <plan>`, `send <plan>` | Renders the plan's message as the signer does, and lists unverified instructions. `send` signs and sends a plan that verifies, compiled as `--version legacy\|0\|1` and `--lookup-table` say. |
| `sdp-intents start <request>`, `continue <progress>`, `recover <owner>` (design only) | Runs the loop with no service, and lists an owner's stopping points (4.19) |

An action of the CLI names an interface, such as `multisig.propose`, and the one implementation that
the tree's index approves. Each input that the interface fills from a read takes the read's output,
so the CLI names no protocol. A GitHub workflow will run `lint` and `plan` on each pull request, and
`apply --multisig` on merge. `just e2e` publishes the definitions to a surfpool mainnet fork, then
plans, verifies, and sends every flow of 4.14 with both the service and the CLI.

### 4.14 Prototype

The repository root holds two Cargo workspaces: `crates/`, the libraries and tools on Agave 4.3,
and `programs/`, with its own `Cargo.lock`, so Anchor v2 never unifies with the service. `spec` and
`engine` are `no_std`, and `planner` and `message` do no IO.

| Crate | Holds |
| :-- | :-- |
| `spec` | The binary documents, views, limits, builder ABI, and cluster table. `no_std`, `bytemuck` only. |
| `compiler`, `engine` | JSON to binary and the lint checks. Binding, account resolution, and instruction building, `no_std` with no heap. |
| `guards`, `planner`, `message` | The guards and their evaluator, `prepare` and the signer's verifier, and transaction messages, with no IO |
| `client`, `verifier-wasm` | The planner and verifier over RPC, and the verifier as WebAssembly for `packages/sdp-intents-verifier` |
| `chain`, `service` | The account cache, its subscriptions, LiteSVM, and RPC counters, and the JSON API over them |
| `cli`, `registry-client` | The CLI, and the registry's instructions and views without Anchor |

**Flows.** Each lands in the e2e with every onchain check that its tier allows.

| Interface | Implementations | Recipe |
| :-- | :-- | :-- |
| `token.transfer` | `system.token.transfer`, `splToken.transfer`, `token2022.transfer` | static, builder |
| `vault.deposit`, `vault.withdraw` | `jupiter-lend-*`, `kamino-*` | builder |
| `vault.deposit`, `vault.withdraw` | `ondo.usdy.vault.*`, through an SDP adapter of Jupiter swaps (4.16) | remote, tier 2 |
| `vault.deposit`, `vault.withdraw`, `vault.requestWithdrawal`, `vault.cancelRequest` | `hastra-*` | static |
| `vault.requestDeposit` | `testProvider.vault.requestDeposit`, as legacy, v0 with a lookup table, and v1 | remote, tier 3 |
| `token.transfer`, `private.shield`, `private.unshield` | `privacyRings.token.transfer`, `privacyRings.private.shield`, `privacyRings.private.unshield` | shielded, tier 2 |
| `token.transfer` | `privacyRings.token.transfer.shieldFirst`: shield, then transfer privately | flow |
| `token.balance`, `vault.position`, `vault.list` | `splToken.balance`, `token2022.balance`, `kamino.vault.position`, `kamino.lend.vault.position`, `kamino.vault.list` | read: static, builder, remote (4.20) |
| `stake.liquid.value`, `stake.list`, `multisig.state`, `multisig.proposals` | `marinade.liquid.value`, `splStakePool.liquid.value`, `stakeProgram.list`, `squads.v4.state`, `squads.v4.proposals` | read: static, builder (4.20) |

**Service.** `sdp-intents-service --rpc <url>` serves each registry document as definition JSON
decompiled from its bytes. A list reads the registry listing that the service keeps (4.4), and one
index or version reads only its derived addresses. With `--allow-tamper`, it honors the playground's tamper
switch. The playground's keys are in `sdp-intents-local-wallet`, which only the page and the e2e
call. It builds, proves, records, checks, signs, and sends Privacy Rings spends.

The service separates HTTP controllers, Serde request contracts, shared HTTP middleware, and service operations.
`crates/service/README.md` describes the source layout. Each controller declares its routes and their fixed RPC budgets.
Shared middleware records metrics and enforces those budgets. Response serialization reads the current request's RPC counters.
Progress version 3 stores one attempt per step and exact document versions for each step and recovery. The service reads confirmed transaction history before it returns settled outputs.
Malformed HTTP field types return `400 invalidRequest`. Compiler diagnostics retain `422 invalidIntent` and JSON pointers.
Registry-defined inputs remain JSON. Metrics include deserialization failures and use fixed route names without request data.

| Route | Body | Returns |
| :-- | :-- | :-- |
| `GET /v1/registry` | | Every organization, interface, and implementation |
| `GET /v1/organizations`, `/v1/interfaces`, `/v1/implementations`, `/v1/circuits` | | Every one of that kind |
| `GET /v1/{interfaces\|implementations\|circuits}/{organization}/{name}` | | One index: its head, versions, authorities, and deprecation |
| `GET /v1/{interfaces\|implementations\|circuits}/{organization}/{name}/versions/{version}` | | One version, with its document |
| `GET /v1/interfaces/{organization}/{name}/implementations` | | The interface's implementations, each with its approval |
| `POST /v1/interfaces/{organization}/{name}/versions/{version}/matches` | `{ inputs, payers, all }` | Each implementation, with its status and deprecation, and for one that applies the inputs with each amount in base units |
| `POST /v1/intents`, `POST /v1/intents/continue` | A plan request, or `{ progress, signatures?, built?, stop? }` | `{ progress, steps, next, pendingUntil }` and the RPC calls (4.19). The first answer adds `warnings`. |
| `POST /v1/intents/recover` | `{ owner }` | The owner's stopping points (4.19). Not built. |
| `POST /v1/verify` | A message or a transaction of any version, and the plan's message | What the transaction proves |
| `POST /v1/read` | `{ interface, implementation, inputs, allowUnapproved?, funder? }` | A read's outputs, rendered and in borsh, and the RPC calls (4.20) |
| `POST /v1/reads` | `{ reads: [{ interface, implementation?, inputs, allowUnapproved? }], funder? }`, at most 100 reads | Each read's answer as `POST /v1/read` gives it, or `{ error }`, in order, and the RPC calls of the batch (4.20) |
| `POST /v1/landed` | `{ signature, plan }` | Each intent's landed outputs, or `notFoundYet` (4.1) |
| `GET /v1/labels/{organization}/{name}`, `GET /v1/labels/book/{owner}` | | A list's or a book's entries (4.5) |
| `GET /v1/wallets/{address}/history` | `?before, limit, lists` | The wallet's landed transactions, each intent with its signed text and its display. A vote's display renders its stored intent's display. |
| `/v1/intents/prover/*` | The Privacy Rings prover's API | The service's prover's answer (4.17) |
| `GET /metrics` | | Requests, RPC calls, and cache reads |

**Playground.** `apps/intents-playground` explores the registry against a local surfnet, and is
never deployed. It verifies each plan with `@sdp/intents-verifier` in the browser before it sends.
Two switches show the checks: a malicious remote endpoint, which the assertions refuse, and a
tampered plan, which `begin_intent` refuses onchain.

### 4.15 Async settlement

Some providers take the money at once and settle later: an order at the next NAV strike, a
cross-chain mint, or a redemption that an operator pays. Such an interface is a request. Its display
says `later`, such as `paid later in {inputs.asset}`, and no other interface's display does. Each
implementation's message says who settles and when, such as `Hastra pays later, with no deadline`.
The UX lint refuses an implementation of a request whose message does not say `later`
(`unstatedSettlement`).

| Interface | Providers |
| :-- | :-- |
| `vault.requestDeposit` | WisdomTree subscription, Plume mint |
| `vault.requestWithdrawal` | Hastra par redemption, WisdomTree and Plume redemptions |
| `vault.cancelRequest` | Hastra `cancel_redeem`, Plume cancellation |
| `vault.redeem` | Hastra par redemption, as a flow that ends in an outcome (4.19) |

1. A request bounds only what leaves the owner, and never promises an inflow that settles later. Its
   message says who settles, by when, and how to cancel.
2. `delegates { from, mint, to, max }` lets `to` take at most `max` from the owner's accounts of
   the mint, the one authority change that rule 3 of 4.5 allows. `noDelegate { from, mint }` states
   that no delegate remains. `end_intent` checks both.
3. An implementation pins where the money goes, such as WisdomTree's standing wallet for each fund
   and currency. A new wallet is a new version, which the approve authority approves.
4. A `flow` implementation can end in named outcomes, such as Hastra's `fulfilled` and
   `cancelled` (4.19). A flow that joins a request and its claim step is not built (10).

Hastra's implementations are static, at tier 1. Its operator pays a redemption with no deadline, and
the owner can cancel until then. A par redemption is one plan of two intents: an unstake from PRIME
to wYLDS, then a `vault.requestWithdrawal` of that wYLDS. Hastra's program makes the owner pay the
request account's rent, so those plans name the owner as the rent payer.

### 4.16 Remote recipes and trust tiers

A remote implementation names an endpoint. The request is `{ spec: "sdp-intents-remote@1",
interface, implementation, inputs, payers, priorityFeeLamports }`. The answer is one of two forms:

```json
{ "kind": "instructions", "instructions": [ … ], "outputs": { … } }
{ "kind": "transaction", "transaction": "<base64 wire transaction>" }
```

An SDP adapter wraps a provider that does not implement the protocol, and holds the provider's
credentials. The service and the signer check what it returns.

**Instructions** get the registry's guards, and `begin_intent` checks each built program
against `invokesOnly`, which a remote implementation must state.

**Unknown kinds.** The guards of a remote build check each kind that they read: token accounts,
mints, wallets, nonce, stake, loader, lookup table, vote, and label accounts, and the kinds that the
implementation declares. Each such account keeps its kind's layout after the span, and a known kind
whose data does not parse stops the plan. No guard checks an account of another kind, such as a
swap's pool, or a Token-2022 extension that the guards do not read. The endpoint can change such an
account in any way that the invoked programs allow. `invokesOnly` limits the top-level programs, and
the balance postconditions and rule 3 (4.5) bound what the span does to each signer input. The
guarantees of a remote build end with a sentence that states this (4.1).

**Transaction** is for a provider that must sign, such as Plume. The plan keeps it as it is:

1. It is the step's only intent, with no `begin_intent` and no assertions.
2. It is legacy, v0, or v1. The verifier reads a v0 transaction's lookup tables.
3. The provider signs only for an account that the implementation lists, or a new account, and
   never for a payer or a signer input.
4. The fee payer is the request's. The priority fee is at most the request's.
5. The provider picks the blockhash, so a slow signer can miss it.
6. The signer's verifier plans the request again, with the provider's transaction as the answer,
   and checks every postcondition and payer rule in a new simulation.

| Tier | Recipes | Proves |
| :-- | :-- | :-- |
| 1 | Static, program | `begin_intent` rebuilds the instructions, and `end_intent` checks the postconditions |
| 2 | Remote instructions, shielded | `end_intent` checks the postconditions, and `begin_intent` limits the programs |
| 3 | Remote transaction | Only a simulation, by the service and by the signer |

`prepare` refuses a tier 3 implementation unless the intent turns both onchain checks off.

**Transport.** The service and the client call an endpoint through one transport. It follows no
redirect and no proxy, reads at most 2 MiB of an answer, and stops after 45 seconds. An endpoint's
error text reaches the caller cut to 256 characters. The operator's policy decides what an endpoint
may be, and a document never does:

- `public`: `https` at a host name. The transport connects only to the name's public addresses, so
  a name cannot reach loopback, private, or link-local addresses.
- `local`: public HTTPS and the loopback origins in `SDP_INTENTS_PROVIDER_ORIGINS`.

The service uses `public` unless `--endpoints local` enables configured loopback origins.
The CLI uses `SDP_INTENTS_PROVIDER_ORIGINS` to enable those origins.
The chain RPC URL has no effect on provider access.

### 4.17 Private intents through privacy rings

Intents can run inside Solana Privacy Rings (`github.com/helius-labs/privacy-rings`, which calls
itself Zolana), which Helius launched on mainnet in November 2026. Section 10 lists what of this
section is built. The rest is design.

**Notes.** A shielded pool holds **notes** (UTXOs) in place of balances: a fixed amount of one asset
with an owner. A spend consumes whole notes and creates new ones.

```rust
struct Utxo { owner, asset, amount: u64, blinding, utxo_data: Option<Vec<u8>>, ring_data, ring_program_id }
```

The chain stores each note's **commitment** in a Merkle tree, the note **encrypted** to its owner's
viewing key, and a **nullifier** for each spent note, which the program accepts once. A spend's
**ZK proof** shows that each spent note is in the tree, that its nullifier is correct, and that the
amounts balance for each asset. Each mint has one pool vault.

| Step | Public | Hidden |
| :-- | :-- | :-- |
| Deposit (shield) | The depositor, the amount, the recipient | Nothing. It spends no note, so it has no proof. |
| Spend in the default ring | The owners | The amounts and assets |
| Spend in a policy ring | That a spend happened | The owners too |
| Withdraw to a public address | The recipient and the amount | The sender, when a relayer pays the fee |

A policy ring is its own program, which checks its rules and calls the pool by CPI. The pool commits
a note's `utxo_data` and never reads it.

**The rule.** A new private feature is JSON. It changes SDP's ring program only when it needs public
behavior of its own. It changes the host, the client's wallet or custody, only when the protocol
changes what the owner signs, or a proof uses a new proof system. The host holds the keys, the
statement check, the signing rules, the signature, and a verifier for each proof system. A circuit
never changes in place: a new circuit is a new pin.

**The statement.** A `shielded` recipe states what a spend does, not how to build it:

| Field | Holds |
| :-- | :-- |
| `notes` | The notes that the spend creates: owner, asset, amount, and data |
| `deposits` | Public amounts that the spend takes from an account into the pool |
| `withdrawals` | Public amounts that the spend pays from the pool to an account |
| `circuit` | The circuit document that the spender proves with, at its exact version |
| `ring`, `bind` | The policy ring program, and the digest of its action. Design only. |

For each asset, the spend consumes the notes created plus the withdrawals, less the deposits. The
spender's client picks notes that cover it and returns the change to the spender:

```json
{
  "kind": "shielded",
  "protocol": "privacy-rings",
  "pool": "ring1GaLCuJnkUMVkX2JeZLTTX17wKsV4fZmPVzXANW",
  "circuit": "chewing.glass/privacyRings.confidential@1.0.0",
  "accounts": [{ "name": "spender", "address": "{inputs.owner}" }, { "name": "recipient", "address": "{inputs.to}" }],
  "notes": [],
  "withdrawals": [{ "to": "recipient", "asset": { "value": "{inputs.mint}", "encoding": "address" }, "amount": { "value": "{inputs.amount}", "encoding": "u64le" } }]
}
```

A spend whose deposits fund exactly its notes, all owned by the depositor, uses the pool's
`deposit`, which has no proof and names each owner in the clear. Every other spend, a deposit for
anyone else included, is one `transact` with a proof.

| Data | Who fetches it | Why |
| :-- | :-- | :-- |
| The spender's notes and balance | The host only | Finding them needs the viewing key |
| Merkle proofs, non-inclusion proofs, policy answers | Anyone, the service included | A wrong one fails the proof onchain and loses nothing |
| A recipient's registry record, a ring's config and rule table | The host, from the chain | A substituted record sends the funds to another owner |

**Circuits.** Helius holds every circuit. The pool program compiles in a verifying key for each
family and shape. Helius's Go prover (gnark) proves with keys from Helius's CDN
(`proving-keys.lock`), at about 370 bytes for each constraint: 9 MB for a transfer of one note, and
480 MB for 49 notes in an anonymous ring. A proof of one note takes 46 ms natively. A circuit is a
registry document (kind 4):

```json
{
  "kind": "circuit",
  "id": "chewing.glass/privacyRings.confidential",
  "version": "1.0.0",
  "protocol": "privacy-rings",
  "proofSystem": "groth16-bn254",
  "provingKeys": "e1969901…",
  "module": "<SHA-256 of the WebAssembly prover>",
  "sources": ["https://…/proving-keys/78751f5d1c591777"]
}
```

`provingKeys` is the SHA-256 of the circuit's keys: each key's name, a zero byte, and the key's
SHA-256, sorted by name. `privacyRings.confidential` pins only the default ring's confidential
transfer keys, so a change to Helius's merge or forester keys leaves it valid. A recipe names the
circuit at its exact version, so the spend that the host checks carries the digest. The host
refuses a digest that its compiled table does not produce, checks the SHA-256 of each key that the
prover reports, and verifies each proof against the pool's verifying key before it signs.

Only hashes are onchain, because an account holds at most 10 MB, and a wrong proving key only makes
proofs that fail. An app circuit adds its verifying key, under 1 KB. Later, the host fetches a
circuit's `module` and keys from any source, checks them by hash, and runs the module with no
network, no storage, and no signing or viewing key. The host verifies and re-randomizes each proof.
Helius's ZK-program SDK (arkworks) runs in WebAssembly. It is not known whether the pool's gnark
circuits do.

**Where the proof runs.** The prover sees all of the spend's private inputs: the spent notes, the amounts, the
recipients, and the nullifier secret. The caller chooses the prover. The host can prove with keys
from any mirror, checked by hash, and then nobody sees the witness. The service can prove with its
cached keys, and then it sees the spend. Either way the host signs, and SDP cannot move funds.

A service that proved a spend saw the owner's nullifier secret, one key for each owner. With it, the
service can tell when the notes that it saw, such as the change, are spent later. Notes that it
never saw stay private. Finding notes, choosing blindings, checking the proof, and the signature
never leave the host. The service's prover runs at most four proofs at once, and answers 503 with
`Retry-After` when all four run. It keeps no witness (6). An attested enclave can later hold this
trust in place of SDP's operators.

**SDP's ring program.** The program runs any registry implementation for a shielded owner, and
keeps no state for any owner. A user's position is a note of the vault's share mint. A buffer PDA
holds the program's float of each mint and runs every inner intent:

```
execute { spend, check }
```

1. The spend's withdrawal pays the asset to the buffer, and its deposit pays `minShares` from the
   float into a new note of the owner. The pool settles both legs inside `ring_transact`, so the
   float pays first.
2. The inner intent of `check`, such as a vault deposit, runs as the buffer. `begin_inner_intent` and
   `end_intent` check it (4.7). Its `minShares` postcondition refills what the note took.
   The buffer pays no fee and no rent.
3. No balance of the buffer may end the call lower than it started. The balances are the buffer's
   lamports and each token account that the buffer owns at the start or at the end of the call. A
   token account that the call creates counts from zero. A token account that leaves the buffer
   fails the call, and so does a new delegate, close authority, or state.

An exit is the reverse: share notes in, a vault withdrawal, and a note of the asset out. The
program requires `spend.ring_data_hash` to equal the hash of the call: its arguments, `check`, and
every account but the pool's. The planner plans the inner intent from the spend's projected state
(4.4), and the wallet quotes it by simulating that plan.

A share note is spent only with its owner's keys, a call takes from the float only what the vault
refills, and a signed spend pays for no other call. So one owner cannot spend another's deposits. A
stuck float stops calls and loses nothing.

**Privacy.** A user hides among the private holders of the vault's share mint. Each call shows its
public legs: the asset and share amounts, and when. Wallets round every public amount down to a grid
of 0.01 of its token, and the float keeps the remainder, a fee to SDP of at most one grid step for
each leg that the message shows. Notes split and merge privately, so an entry and an exit need not
match. Hiding each user's amount needs a batch with a ZK app circuit, which is not built.

**What a protocol needs.** No program code: implementations of `vault.deposit` and
`vault.withdraw`, a pool SPL interface for the share mint, and a float. The pool accepts Token and
Token-2022 mints whose extensions are only interest-bearing, metadata, group, scaled UI amount,
confidential transfer, or transfer fee. Transfer fees are not tested. A position that is not a
fungible token, such as a lending obligation, a position NFT, or a stake account, cannot be a note.
A request interface cannot refill the float in the same call.

A private deposit and its withdrawal on a mainnet fork, with every check on
(`packages/sdp-intents/specs/private-earn-spike.md`):

| Call | Size as v0 with a lookup table | Compute units |
| :-- | :-- | :-- |
| Kamino USDC: enter / exit | 1,433 / 1,461 bytes, over 1,232, so v1 at 2,423 / 2,637 | About 400,000 / 441,000 |
| Jupiter Lend USDT: enter / exit | 1,428 / 1,434 bytes, so v1 at 2,325 / 2,362 | About 322,000 / 340,000 |

The program holds the float, so it is Critical. Protocol governance must activate the ring, unless
the protocol sets `ring_activation_is_permissionless`. `ring_authority_transact`, which spends notes
with no owner signature, stays off. The ring sets no auditor key unless compliance needs one,
because the auditor reads every note. Any active ring can spend an owner's default-ring notes when
the owner signs.

**ZK apps (design only).** An app's program checks its own proof, which shares `private_tx_hash`
with the pool's spend. An amount that the circuit computes is a bound in the statement, and the host
still signs only the pool's spend, after its statement check. So an app cannot move more than the
statement allows.

**What the user signs.** The owner signs `SHA-256(private_tx_hash ‖ external_data_hash)`, over
every note, amount, leg, and fee. On the `ConfidentialSigner` rail that the prototype uses, that is
the Solana signature of the owner's transaction, so the owner is visible. `ConfidentialEddsa` and
`AnonymousRingEddsa` check the digest inside the proof, and a relayer pays. A Ledger shows the
digest as 32 opaque bytes. A custody policy engine, or a Ledger app as Zcash has, recomputes it
from the intent before it signs.

**A bunker's private spends.** A bunker's `execute` carries the text in public data, so a
circuit checks the owner's signature of a text that names private amounts. The circuits are in
`circuits`. SDP's ring program runs them behind its `private` feature, off by default.

1. One shared PDA of the ring program owns every bunker owner's notes, in the default ring, and
   signs for them by CPI. So a spend shows only that a bunker owner spent. Unused slots are the
   pool's dummies, so a spend hides its counts.
2. `bunker-register` registers an owner once. The nullifier secret derives from the wallet's
   signature of the Privacy Rings derivation message, which Ed25519 makes deterministic. The proof
   shows that a user tree leaf holds the owner's key and that nullifier key. The leaf hides both.
   The proof's one public input is the leaf, so anyone can send a landed proof again. `register`
   creates the leaf's registration account with Anchor's `init`, so the second call fails, and its
   signer pays the rent.
3. `bunker-spend-small` and `-large` prove that a registered owner signed a text of up to 552 or
   1,224 bytes, padded with spaces. They also prove that every note that the spend consumes or
   creates is that owner's: the shared PDA's, in the default ring, under the registered nullifier
   key, and marked with the owner's data. A transfer's output is the one exception (item 6). The
   proof binds to the spend's `private_tx_hash`.
4. Each output gets a recovery record in the program's instruction: its asset, amount, and
   blinding, padded with a Poseidon of the nullifier secret. So the owner rebuilds every note from
   the wallet and the chain alone, whatever ciphertext a page wrote.
5. The program renders the text, recomputes its commitment with `sol_poseidon`, and binds each
   public leg to it. The private text ends with a recent slot and its hash. It has no nonce,
   because the spend's nullifiers make it run once. `shield_private` allows one SPL deposit, from
   the signer that the text names. Its spend opens with an address slot of the shared PDA, because
   the pool needs a real first slot. `execute_private` allows legs only to and from the buffer, and
   each balance of the buffer ends the call where it started or at most one grid step above, which
   the text names. A proof fixes the note's amount before the vault pays, so the note takes the
   quote rounded down. The text prints no labels.
6. `transfer_private` pays another owner of the pool, who needs no bunker. The text names the
   recipient, the amount in base units, and the mint. The program commits to the text with `*` in
   place of the amount and the mint, and the circuit renders both from the recipient's note. So a
   text that names other values gets no proof. The recipient's nullifier key comes from the pool's
   user registry.

A bad ciphertext delays the recipient until the owner rebuilds the note from its record. The
private instructions use the seeded verifiers in the local test build. Anyone can forge proofs
for these verifiers. Release builds exclude the private instructions and their verifiers.
Production authorization requires reviewed setup provenance and pinned circuit identities. Xark
is unaudited.

**The user tree's roots.** The tree's account holds only the frontier. Each registration keeps the
root that its leaf made, and a spend passes the registration of the root that its proof names.
Nothing removes a root, so a proof stays valid however many owners register after it. A
registration costs the rent of a 72-byte account, so 2^20 registrations, which fill the tree, cost
about 1,500 SOL of rent and as many proofs. Every registration writes the one tree account, so
registrations run one at a time. If registration throughput matters, the next step is to shard the
tree.

| Circuit | Constraints | Proving key | Browser, 8 workers | Native, 16 cores |
| :-- | :-- | :-- | :-- | :-- |
| `bunker-register` | 496,560 | 96 MB | 4.0 s | 1.7 s |
| `bunker-spend-small` | 660,885 | 130 MB | 6.8 s | 2.3 s |
| `bunker-spend-large` | 932,493 | 182 MB | 8.0 s | 2.8 s |

The times are from a decoded key, before the transfer check, which adds about 1% of the
constraints.

| Call, on a mainnet fork | Size | Compute units |
| :-- | :-- | :-- |
| `register` | About 610 bytes, as v0 | 102,000, in LiteSVM |
| `shield_private` of USDC | 2,020 bytes, as v1 | 310,000 |
| `transfer_private` of USDC | 1,814 bytes, as v1 | 298,000 |
| `execute_private`, into Kamino USDC | 3,260 bytes, as v1 | 599,000 |

**Limits.** Deposits and public legs show amounts and times, so a large odd amount soon after a
shield links the two. A transfer shows its recipient, as every default-ring output does. The indexer
learns which owner tags a wallet asks for, and which notes it is about to spend.

**The prototype.** It runs the Privacy Rings release `cli-v0.10.0` on the surfnet, with the programs
that `programs/tools/zolana-artifacts.json` pins, and the `spr-*` 0.10.0 crates. The service's
`/v1/bunker/private/*` builds a bunker's spends for the playground, which proves in a browser worker
with xark-wasm. The spike builds only with the service's `private-bunker` feature and the
`private-earn` feature of `sdp-intents-private-earn-spike`, so the default build and the workspace's
tests compile none of it.

1. The `shielded` recipe (kind 5) stores its notes, deposits, and withdrawals as pool
   instructions, in that order, so a static recipe's account sources and segments apply to them.
   Its `ShieldedV1` holds the protocol, the counts, and the circuit's id, which is
   `chewing.glass/privacyRings.confidential@1.0.0` for every Privacy Rings recipe.
2. `token.transfer`, `private.shield`, and `private.unshield` have Privacy Rings implementations for
   SOL and SPL tokens. A mint needs its SPL interface in the pool. Before an SPL withdrawal, the
   wallet creates the recipient's ATA idempotently, and the rent payer pays. The planner and the
   verifier accept only that instruction, once for each withdrawal, under Token or Token-2022.
3. The planner resolves the statement and returns a `build` (5, "Keys"). It places the pool
   instruction that comes back in `built` between `begin_intent` and the assertions, at tier 2.
   One `built` answers the plan, so a plan with a shielded intent holds no other remote or shielded
   intent.
4. The wallet proves through its own prover or the service's, checks the circuit's key set and each
   key's SHA-256, and verifies the proof.
5. A shielded intent's private inputs, which only its notes read, such as a private transfer's mint
   and amount, never go onchain. `begin_intent` gets the intent with each one blanked, and the
   planner and the registry skip each guarantee and `applies` hint that reads one. A signer's
   verifier renders the message from the whole intent in the plan, whose blanking gives the onchain
   bytes.
6. The wallet verifies every transaction before it signs. It refuses a pool instruction outside a
   shielded intent's built instructions, and an instruction in no segment unless the caller lists
   it. It signs a pool instruction once, and only when it built that whole instruction from exactly
   the statement that the verifier reports. A browser verifier cannot check the notes.

### 4.18 Coverage of SDP modules (design only)

| Module | Interfaces and recipes | Missing |
| :-- | :-- | :-- |
| Recurring payments | `subscription.authorize` and `subscription.collect`, through a builder that resolves the transfer-hook accounts. A cron prepares each collection. | A `delegates` postcondition with no limit, for an approval of `u64::MAX`, which the message calls "unlimited" |
| Compliance | None. Screening is off-chain, and a policy can refuse a `prepare`. | Nothing |
| Issuance | `token.create`, `mint`, `burn`, `freeze`, `pause`, `seize`, `setAuthority`, and list changes, through a Token-2022 builder, with the new mint as a `builder` signer | Postconditions on mint supply, authority changes, freeze, and pause |
| Earn | The vault interfaces of 4.14 | A Veda implementation. A split swap is a flow (4.19). |
| DvP | A static flow of `dvp.create`, `fund`, and `settle`, with `cancel` and `reclaim` as `recover` intents. Settlement asserts both parties' balances. | Step inputs from an earlier step's output, and a `settle` that anyone submits |
| Private Channels | Intents on L1 and on the channel chain, a cluster with its own genesis hash. The operator's release is async settlement. | The registry on the channel chain, and RPC that sends the gateway's token |
| Helius Rings | `shielded` implementations, and SDP's ring program (4.17) | The private intents of section 10 |

Token-2022 confidential transfers fit as Rings do: the client checks the encrypted amounts before
it signs. Their proofs usually take several transactions, so each transfer is a flow.

The model also lacks a registry and authenticated RPC on each other cluster. Schedules and
policies stay outside the model, and call `prepare`.

### 4.19 Flows

Section 10 lists what of this section is built. The rest is design.

A plan proves one atomic transaction. For an operation of several, such as a shield and then a
private transfer, a request and its claim, or a split swap, `prepare` returns a **flow**: ordered
steps under one message. The planner plans each step as an ordinary intent, with its own message,
checks, and tier. `begin_intent` refuses a `flow` recipe and checks each step's own intent.
`privacyRings.token.transfer.shieldFirst` is a flow of two steps:

```json
"recipe": {
  "kind": "flow",
  "steps": [
    { "name": "shield",
      "intent": { "interface": "chewing.glass/private.shield@^2",
                  "implementation": "chewing.glass/privacyRings.private.shield@^2.1.1",
                  "inputs": { "owner": "{inputs.from}", "mint": "{inputs.mint}", "amount": "{inputs.amount}" } },
      "recover": { "interface": "chewing.glass/private.unshield@^2",
                   "implementation": "chewing.glass/privacyRings.private.unshield@^2.1.1",
                   "inputs": { "owner": "{inputs.from}", "to": "{inputs.from}", "mint": "{inputs.mint}", "amount": "{inputs.amount}" } } },
    { "name": "transfer",
      "intent": { "interface": "chewing.glass/token.transfer@^1",
                  "implementation": "chewing.glass/privacyRings.token.transfer@^1.1.2",
                  "inputs": { "from": "{inputs.from}", "to": "{inputs.to}", "mint": "{inputs.mint}", "amount": "{inputs.amount}" } } }
  ]
}
```

| Step field | Meaning |
| :-- | :-- |
| `intent` | The interface, the pinned implementation (4.1), and the inputs |
| `recover` | The intent that returns the owner's funds when the flow stops after this step |

A step input names a flow input, a payer, or a literal. A step is done when its planned transaction
lands.

**Outcomes.** A flow can name terminal outcomes, and only an outcome holds an event condition. The
flow's `events` state each layout (4.1). After the last step lands, the first outcome whose event
a later transaction emitted ends the flow, and `done` names it with its outputs. While none holds,
the flow waits on all of them.

```json
"outcomes": {
  "fulfilled": {
    "event": { "name": "RedeemCompleted", "where": { "user": "{inputs.owner}", "vault": "{inputs.asset}" } },
    "message": "Hastra paid {landed.assetsPaid} of {inputs.asset} to {inputs.owner}",
    "outputs": { "assetsPaid": { "event": "RedeemCompleted", "field": "amount" } }
  },
  "cancelled": {
    "event": { "name": "RedemptionCancelled", "where": { "user": "{inputs.owner}", "vault": "{inputs.asset}" } },
    "message": "{inputs.owner} cancelled the request for {event.amount} of wYLDS"
  }
}
```

An outcome holds its event, the event's filters, a message, and its outputs. Its `where` filters at
least one address field. Its message can name `{event.<field>}` and `{landed.<name>}`. Each output
gives a landed output of the interface as a landed binding of the outcome's own event (4.1), so it
sums the field over every event that matches.

The service reads the history of a filtered address with `getSignaturesForAddress`, newest first,
back to the last landed step's signature or slot, and reads each candidate with `getTransaction`.
The slot is the cluster's status of the step's signature, never one that `progress` claims.
`progress` keeps the newest signature that a search read, so the next search stops there. One
search reads at most 2 pages and 20 candidates (4.4). A history that ends before the bound, a search
that reaches its limit, or a transaction that the RPC does not hold yet, leaves the search
incomplete: the flow waits, and its `wait` says `"history": "incomplete"`. The service refuses an
outcome's transaction whose logs are truncated, because an event that it holds can be missing.

`hastra.wylds.vault.redeem` implements `vault.redeem` with one step,
`hastra.wylds.vault.requestWithdrawal`, and these two outcomes. It cannot implement
`vault.requestWithdrawal`: that interface's delegation names its own outputs, and no flow binds a
step's outputs to the flow's yet.

**Position.** The planner scans the steps from the last to the first, and the last step whose
planned transaction landed is the position. The next step then plans. The flow is done when its
last step lands, or, when it names outcomes, when an outcome holds.

**Not built: a request, then a claim.** A deposit by request needs a claim step that waits until the
vault fulfils the request, and that names the request account of the first step. The language has
no `ready` wait, no condition on account data or a balance, and no `{steps.<name>.outputs.*}`
value (10). A design of such a flow:

```json
{ "kind": "implementation", "id": "acme.xyz/acme-vault-deposit",
  "implements": "chewing.glass/vault.deposit@^1",
  "message": "deposit {inputs.amount} of {inputs.asset} into Acme by request, then claim the shares",
  "recipe": { "kind": "flow", "steps": [
    { "name": "request",
      "intent": { "interface": "chewing.glass/vault.requestDeposit@^1",
                  "inputs": { "owner": "{inputs.owner}", "vault": "{inputs.vault}", "asset": "{inputs.asset}", "amount": "{inputs.amount}" } },
      "recover": { "interface": "chewing.glass/vault.cancelRequest@^1", "inputs": { "owner": "{inputs.owner}", "vault": "{inputs.vault}" } } },
    { "name": "claim",
      "intent": { "interface": "chewing.glass/vault.claimDeposit@^1",
                  "inputs": { "owner": "{inputs.owner}", "request": "{steps.request.outputs.request}", "minShares": "{inputs.minShares}" } },
      "ready": { "account": "{steps.request.outputs.request}", "data": { "offset": "72", "type": "u8", "equals": "2" },
                 "message": "the vault fulfils request {steps.request.outputs.request}" } } ] } }
```

| Flow | The next step comes from |
| :-- | :-- |
| Static | The list of steps |
| Program | A builder that the planner simulates against chain state. It returns the next intent, or done. |
| Remote | An endpoint that returns the next intent, or done |

A static flow has the limits of a static recipe, and keeps tier 1's proofs: each step's
`begin_intent` proves the step and its place in the flow (4.6), and a wallet can run the flow
onchain after one approval (4.7). A builder or an endpoint only picks the next step, which must
name `recover`.

**A step shows only its own inputs.** Each step's `begin_intent` carries the flow's intent with
every input blanked, except the inputs that the step binds to its own public inputs. So a value is
not onchain before the step that uses it, and a value that the steps keep private is never onchain.
A blanked input must be of fixed size or absent, so the planner refuses a step when a flow input
that the step does not show is present and of variable size.

**Stopping.** `continue` with `stop: true` returns a `wait` until no planned step after the landed
ones can still land, so a step and its recovery never both land. The service then plans the
recovery that the last landed step names, as a `sign` with `then: "done"`, or a `build`. Its
`begin_intent` marks the flow context as a recovery, which `begin_intent` and the verifier check
against the step's `recover`. A step that names no recovery leaves the funds where it put them.
`privacyRings.token.transfer.shieldFirst` recovers its shield with an unshield to the sender.

**Guarantees.** A flow's guarantees, the interface's and its own, must follow from its steps'
guarantees, which each step's transaction enforces. So they hold at every stopping point. The
compiler refuses a flow whose steps do not imply them, and the service checks again on the exact
versions that a request pins. `check_flow_guarantees` in `spec` checks the binary documents:

1. An outflow bound holds when the steps' bounds on the same account and mint add up to at most
   the flow's. A bound that names a flow input takes one step's whole bound, and the others must
   be zero. A step with no bound on the mint contributes zero only when it states
   `noOtherOutflows` for the account.
2. `noOtherOutflows` and `noDelegate` hold when every step states them. `noOtherOutflows` also
   needs each step's other outflows to fall under one of the flow's.
3. A recovery counts as a step, because it can run after any step. Each one pins its
   implementation, and its tier counts in the flow's worst tier.
4. A flow cannot state an inflow, because it can stop before it receives it.

**Rules.**

1. **Recoverable and discoverable.** At each stopping point, the owner holds the funds, or a
   `recover` intent that only the owner signs returns them. The owner finds each stopping point
   from its keys and the chain alone. The planner refuses a flow whose simulated state breaks this
   rule.
2. **In flight.** `progress` keeps each planned transaction until it lands or expires, and
   `continue` returns that same transaction in the meantime. So a step lands at most once, whoever
   signs or sends it. After it expires, the step plans again only when the cluster's record shows
   that its signature did not land. With no signature, `continue` refuses with `signatureNeeded`.
   A plan of instructions alone needs the signature of the transaction that the caller compiled.
3. **Pinned versions.** The flow pins every implementation version when its first step plans.
   An unapproved or removed version stops the flow, and `recover` still works.

**Message.** Each step's message starts with the flow part of 4.1, note 1. A program or remote flow
will name its builder or endpoint instead, because its steps are not known at the start.

**Packing and landing.** The planner packs a request's intents into as few transactions as fit, in
order, with each segment whole. A step joins the steps before it when its bytes do not depend on
their results, or when they land as a bundle. The service packs consecutive steps of a static flow
while each later step has a static or a program recipe. Each segment's `begin_intent` carries its
own step's position. The message starts `steps <i>-<j> of <n>`, with an outcome for each step.
`progress` records one transaction under each packed step.

| `land` | The steps reach the chain | The planner |
| :-- | :-- | :-- |
| `inOrder` | The caller sends each step after the step before it lands | Plans each step on the state that the earlier steps predict. A step whose state changed fails onchain, and the loop plans it again. |
| `bundle` | The caller sends one Jito bundle: at most 5 transactions, all or none, in order, with nothing between them | Simulates the steps in sequence, and adds the tip to the last transaction, within `tipLamports` |

With `landing: auto`, the planner bundles when the steps depend on each other's state and the
request sets `tipLamports`. Each transaction in a bundle is valid alone, so every stopping point
inside a bundle passes rule 1. A batch shares one blockhash, so it expires as one. A wallet of 4.7
needs no bundle.

**`progress`.** A JSON record of what the chain cannot show about the flow. Each answer replaces it
whole, and the caller never edits it. Its fields are public.

```json
{
  "v": 3,
  "request": { "spec": "sdp-intents@2", "kind": "plan", "payers": { "…": "…" }, "intents": [{ "…": "…" }] },
  "pins": {
    "request": [{ "interface": "chewing.glass/token.transfer@1.1.0",
                  "implementation": "chewing.glass/privacyRings.token.transfer.shieldFirst@2.0.3" }],
    "steps": [
      { "intent": { "interface": "chewing.glass/private.shield@2.0.0", "implementation": "chewing.glass/privacyRings.private.shield@2.1.1" },
        "recovery": { "interface": "chewing.glass/private.unshield@2.0.0", "implementation": "chewing.glass/privacyRings.private.unshield@2.1.1" } },
      { "intent": { "interface": "chewing.glass/token.transfer@1.1.0", "implementation": "chewing.glass/privacyRings.token.transfer@1.1.2" },
        "recovery": null }
    ]
  },
  "steps": {
    "shield": { "attempt": { "state": "transaction", "value": {
      "step": { "…": "the sign step, as next returned it" }, "expires": { "blockHeight": 289104452 }, "signatures": ["5Kd…"] } } }
  },
  "execution": { "type": "wallet" }
}
```

| Part | Holds | For |
| :-- | :-- | :-- |
| `request` | The plan request | What the flow does |
| `pins` | The exact versions of the request's documents, and of each step and its recovery | Rule 3 |
| `steps.*.attempt` | `empty`, `awaitingText` (a bunker text that waits for its owner's signature), or `transaction`: the step's sign step, its expiry, and the signatures that the caller sent, until it lands or expires | Rule 2 |
| `wallet`, `execution` | The wallet that the request names, and whether the caller or a relay sends | The service resolves the signer from the chain again on each call |
| `searched`, `outcome` | For each outcome, the newest signature that a search read, and the outcome that ended the flow | Outcomes |
| `stopping`, `stopped` | That the caller stopped the flow, and how many steps had landed then. A recovery records under `<step>.recover`. | Stopping |

It holds no position, key, secret, or note plaintext, and no one signs it. A changed value can stall
or repeat the caller's own flow, and every step still plans from the chain and passes the signer's
verifier.

**API.** The service keeps no flow state. Each `next`:

```json
{ "kind": "build", "step": "transfer", "spend": { "protocol": "privacy-rings", "circuit": { "…": "…" }, "spender": "…", "notes": [{ "owner": "…", "asset": "…", "amount": "250000000", "data": "" }], "deposits": [], "withdrawals": [], "pool": "…", "feePayer": "…", "rentPayer": "…" } }
{ "kind": "sign", "land": "inOrder", "steps": [{ "signs": "transaction", "message": "…", "transaction": { "…": "…" } }] }
{ "kind": "send", "land": "inOrder", "transactions": ["<base64 wire transaction>"] }
{ "kind": "wait", "step": "request",
  "until": { "outcomes": { "fulfilled": { "event": { "name": "RedeemCompleted", "where": { "user": "7xK…", "vault": "EPjF…" } }, "message": "…" },
                           "cancelled": { "…": "…" } } },
  "message": "the flow waits until one outcome holds: `fulfilled` or `cancelled`", "checkAfter": "2026-11-14T20:00:00Z" }
{ "kind": "done", "outcome": null, "outputs": {}, "message": "every step landed" }
{ "kind": "done", "outcome": "fulfilled", "outputs": { "assetsPaid": { "amount": "20000000", "decimals": 6, "uiAmountString": "20", "mint": "EPjF…" } },
  "message": "Hastra paid 20 of EPjF… to 7xK…", "signature": "…", "slot": "…" }
```

A `wait`'s `until` holds each outcome's event condition with the values bound, which a caller can
watch itself, or `landed` with the signatures of a step in flight. A `done` always holds `outcome`
and `outputs`, which are `null` and `{}` for a request that names no outcome. `pendingUntil` is the
latest block height at which a planned step can land.

**Continuity.** The last `progress` alone continues the flow. Without it, the caller loses no funds,
and can recover but not continue. `POST /v1/intents/recover`, not built, will find each stopping
point, and the viewing key finds the owner's notes (4.17). The caller waits until `pendingUntil`
before it starts the same operation again, so that an old planned transaction cannot land beside a
new one. The Rust client will run the loop with no service, and `@sdp/intents` keeps `progress` in a
store that the caller chooses.

### 4.20 Reads

A read interface states inputs and outputs and builds no instructions. A caller uses one before it
writes, such as for its shares before a withdrawal. The registry holds point reads, and lists of
addresses that a builder derives, such as a multisig's last 20 proposals or an owner's stake seeds.
Any other list comes from an endpoint, because a recipe never calls `getProgramAccounts`.

```json
{ "spec": "sdp-intents@2", "kind": "interface", "id": "chewing.glass/token.balance", "version": "1.0.0", "read": true,
  "inputs": [{ "name": "owner", "type": "address" }, { "name": "mint", "type": "mint" }],
  "outputs": [{ "name": "amount", "type": "u64", "display": { "amount": { "mint": "{inputs.mint}" } } }],
  "display": "Balance of {inputs.mint} held by {inputs.owner}", "postConditions": [] }
```

1. A read interface has no postcondition, no signer input, and at least one output. An output can
   have an `amount` display. An output of type `intent` holds a stated
   intent's document, such as the intent that a multisig's transaction stores. `POST /v1/read`
   returns it as `{ interface, implementation, inputs, options, display }`.
2. Only a read interface takes a `read` recipe, an endpoint that returns `outputs`, or a `program`
   recipe whose builder returns outputs and no instruction or signer.
3. A read implementation has no postcondition. Its `message` renders with the outputs.

| Recipe | Form | Example |
| :-- | :-- | :-- |
| Static read | `{ "kind": "read", "accounts": [ … ], "outputs": { "amount": <compute node> } }` | `splToken.balance` and `token2022.balance` read the owner's ATA. The `applies` owner hint on the mint picks one. |
| Program read | A builder instruction, such as `read_position_v1`, run in staged simulations over its `MoreAccounts` rounds | `kamino.vault.position` returns the shares, their value in the asset, and both mints. `squads.v4.proposals` lists open proposals, and `stakeProgram.list` lists stake accounts. |
| Remote read | `{ "kind": "remote", "url": "…", "returns": "outputs" }`. The endpoint answers `{ "kind": "outputs", "outputs": { … } }`. | `kamino.vault.list` lists the vaults of an asset from Kamino's API |

**Computed outputs.** A static read computes each output from a small expression, such as a token
balance from an account's bytes or a swap's minimum output from a pool's price. A client uses it to
fill an input before it plans (4.21).

```json
"outputs": { "amount": { "select": [{ "exists": "{accounts.tokenAccount}" },
  { "u64": { "account": "{accounts.tokenAccount}", "owner": "Tokenkeg…", "offset": "64" } }, "0"] } }
"outputs": { "minOut": { "mulDiv": [{ "sub": [{ "u64": { "account": "{accounts.curve}", "owner": "6EF8…", "offset": "8" } }, "…"] }, { "sub": ["10000", "{inputs.slippageBps}"] }, "10000"] } }
```

| Node | Value |
| :-- | :-- |
| `"{inputs.amount}"`, `"{accounts.pool}"`, `"10000"`, a base58 address | An input, an account's address, a `u128` literal, or an address |
| `{ "u64": { "account", "owner", "offset" } }`, and `u8` to `u128` and `address` | The bytes of an account that `owner` owns. A missing account fails the read. |
| `{ "exists": "{accounts.tokenAccount}" }` | `1` when the account exists, else `0` |
| `{ "len": "{inputs.name}" }` | The bytes of a string or bytes input |
| `{ "rent": { "bytes", "sysvar": "{accounts.rent}" } }` | The rent-exempt minimum of an account of that size, from the Rent sysvar |
| `{ "add": [a, b, …] }`, `{ "sub" \| "equals": [a, b] }` | Arithmetic on `u128`. An overflow or a negative result fails the read. |
| `{ "mulDiv": [a, b, c] }` | `a * b / c`, rounded down, with a 256-bit product. A quotient over `u128` or a divisor of zero fails the read. A product is `[a, b, "1"]`, and a quotient `[a, "1", b]`. |
| `{ "select": [condition, then, otherwise] }` | `then` when the condition is not zero |
| `{ "and": [a, b, …] }`, `{ "or": [a, b, …] }` | `1` or `0`. A value that is not zero is true. |
| `{ "ensure": [condition, value] }` | `value` when the condition is not zero. Otherwise the read fails with `ensureFailed`. |

Each node runs once, in order, and a node names only earlier nodes. A node fails when it uses a
failed node, when it is a field of a missing account or an arithmetic node whose result does not
fit, or when it is an `ensure` whose condition is zero. A `select` does not fail on the branch that
it does not take. A read that cannot price its inputs fails rather than answers. A client fills an
input only from a choice whose reads answer (4.21), so a quote that prices any input fills a wrong
one. `orca.whirlpools.swap.quote` 1.1.0 ensures that the sell and buy mints are the pool's two mints,
and the Kamino Lend quotes 1.1.0 ensure that the asset is the reserve's liquidity mint. Each reads
the System program as wrapped SOL. The service's error names the implementation and the condition as
its JSON. A literal of 32 to 44 characters is an address, also when every character is a digit,
such as the System program. A shorter decimal string is a `u128` literal. Equal nodes share one
index. Only the offchain reader evaluates nodes. No program runs them, and no check reads them.

A field reads as many bytes as its type holds, so its type has a fixed size. The account must be
owned by `owner`. A `select` over `exists` skips the field of a missing account, so
`splToken.balance` reads zero for an owner with no token account.

A program read's simulation needs a fee payer for the scratch account (4.2). The service's
simulator funds a fresh address. A service that simulates over RPC needs a funded `funder` in the
request.

`POST /v1/read` returns each output in base units. An output with an `amount` display returns as
Solana RPC returns a token amount: `{ "amount": "1500000", "decimals": 6, "uiAmountString": "1.5",
"mint": "EPjF…" }`. The decimals come from the mint that the display names, which the read fetches
to render its message.

**Batches.** `POST /v1/reads` runs up to 100 reads in one request. A read without an
`implementation` takes the one approved implementation whose `applies` checks hold for its inputs.
When none applies, its answer is the error `noImplementation`, and when more than one applies, the
error `ambiguousImplementation`. The batch loads its documents in three calls: the indexes that the
reads name, the approved implementation indexes, and then the versions with their organizations.
The reads then run in rounds over one account map. Each round fetches the accounts of every read,
every `applies` check, and every builder simulation together, in one `getMultipleAccounts` for each
100 addresses. So the batch fetches no account twice. A read's own error fails only that read. A
stated intent's check runs after the rounds, one read at a time, as in `POST /v1/read`.

**Trust.** A read proves nothing onchain, and the reader checks only that each output is a value of
its type. An endpoint's list is advisory. A write bounds what it moves with its own postconditions,
so a wrong read can make a plan fail, and cannot make it move more. `prepare`, `begin_intent`, and
`begin_inner_intent` refuse a read interface. For the approval rule of 4.10, a static or program read is
tier 1, and an endpoint is tier 3.

Landed outputs and event conditions (4.1, 4.19) are advisory in the same way. They read the RPC's
transaction history, which is offchain, so they prove nothing onchain, and each step's
postconditions still bound what it moves.

**RPC.** A read takes one `getMultipleAccounts` for the version indexes. A static read then takes
one more for the accounts and the input mints, so a cold `token.balance` is 2 calls. A program read
adds the accounts of each builder round and the output mints: 6 calls for `kamino.vault.position`.
With the version indexes cached, `multisig.state`, `multisig.proposals`, `stake.list`,
`vault.position` of a Kamino Lend reserve, and `stake.liquid.value` each take 2 calls.
`multisig.storedIntent` takes 1 call with the stated intent's documents cached, and its check adds
none for a static recipe. Cold, the documents and their organizations take 1 more call, and the
check's indexes 1 more. A program recipe's check adds 1 call for each builder round.

**What an `intent` output builds.** A read's `intent` output can name a `bytes`
output of the same read that holds an intent output (4.7.1), and an address output that pays the
intent's rent. `POST /v1/read` then builds the stated intent with that payer,
as a vote builds its witness, and adds `matches` to the intent's JSON: `true`, `false`, or `null`
with `unchecked`, the reason that the build failed. A client names a stored transaction by its
intent only when `matches` is `true`, which also means that the stored checks verify that intent.
The check is advisory as the read is, and a vote still builds its witness. The service takes a
witness only from a read of an approved implementation, whatever `allowUnapproved` a direct read
states.

```json
{ "name": "intent", "type": "intent", "builds": "{outputs.instructionsHash}", "rentPayer": "{outputs.rentPayer}" }
```

**Positions.** A wallet values a held token through a read, and names no protocol. The organization's
list names each place, such as a vault or a stake pool, by the label kind of the read's place input.
The read's output of label kind `position` names the place's token, and the amount output in
another mint is its value. A read of a place with no holding names the place's token, which never
changes, so the wallet keeps it. A held token of a place is a position, and one read values it.

**Token names.** `token.metadata` reads a mint's name, symbol, metadata URI, and whether the mint is a
collectible. `collectible.metadata` reads an asset's owner, name and metadata URI. A wallet shows a
list's label as a token's symbol before the token's own symbol, because a minter can name any token
`USDC`. No message prints either. A mint without metadata reads as empty texts. A wallet keeps a
token's answer for a day.

The wallet sends the reads that it starts in one task as one batch. On devnet a cold load of the
test vault, with no kept answers, made 44 read calls to the service (23 `POST /v1/read` and 21
`matches`). It now sends 2 to 4 batches, which take 5 to 9 `getMultipleAccounts`. A warm load
made 16 read calls with 20 `getMultipleAccounts`, and now sends 3 batches with 4 or 5.

### 4.21 Input sources

A client fills some inputs itself. An interface states where each value comes from, so a wallet
needs no code for each action. Nobody signs these declarations, and no check reads them. The
postconditions bound every value, whatever its source.

```json
"reads": [{ "name": "quote", "interface": "chewing.glass/token.swap.quote@^1",
            "inputs": { "amount": "{inputs.amount}", "sell": "{inputs.sell}", "buy": "{inputs.buy}" } }],
"inputs": [
  { "name": "minOut", "type": "u64", "from": "{reads.quote.outputs.minOut}" },
  { "name": "decimals", "type": "u8", "default": "6" },
  { "name": "mintAuthority", "type": "address", "optional": true, "default": "{inputs.creator}" },
  { "name": "mint", "type": "mint", "signer": true, "new": true }
]
```

1. `from`: the client fills the input from that read's output and never asks the person. An
   economic bound, such as a `quote` output or an amount, is the exception. The person states it,
   and the client offers the read's output as a suggestion that the person accepts.
2. `default`: the client fills the input and offers it as an option that the person can change. A
   default is a literal or another input of the same type. The compiler also fills an input that an
   intent leaves out with its default, so the service plans the intent. It does this only when the
   implementation's message prints the input, or when the interface is a read. So the signer reads
   each value that a default gives. An optional input that states `null` stays absent.
3. `new`: the client makes a fresh key for the input. Only a signer address takes it.
4. A signer without `new` is the person's own account.
5. A read input that the interface leaves unbound is an option of the action, and takes the read
   interface's own `default`, such as `slippageBps` with default 100 on `token.swap.quote`.
6. A read names a read interface by a caret range. A read interface states no reads, so the reads
   of an interface are one level deep. Each bound value is an input of the same type or a literal,
   and each `from` names an output of the same type as the input. The compiler checks the read
   interface in its catalog, so the read interfaces compile first.
7. A quote interface is named `<interface>.quote`, such as `vault.deposit.quote`. Its outputs have
   the names of the inputs that they fill. Each protocol implements it, as a static read with
   computed outputs where it can (4.20). `multisig.propose.quote` serves every `propose` interface
   of a multisig.
8. An implementation binds each read to the read implementation that serves it. A client runs the
   bound implementation. A read without a binding takes the read interface's one match by
   `applies`, and a client refuses more than one.

```json
"implements": "chewing.glass/token.create@^3.1",
"reads": { "quote": "chewing.glass/token2022.create.quote@^1" }
```

The compiler checks that the bound implementation implements the read's interface in the same
major. It requires a binding when two implementations of the read interface in its catalog have no
`applies` hints that exclude each other (`missingReadBinding`). Two hints on the same input exclude
each other when they require two values, present and absent, or two owners. The names of two
documents never relate them, so `token2022.create.quote` serves `token2022.create` only through
the binding.

An input that the person picks from a list states a `labelKind`, such as `mint`, `vault`, `pool`,
`validator`, `stake.account`, `metadata`, `multisig`, or `proposal`. A client may know these kinds,
and the interface's `suggestions` list holds the organization's entries of them (4.5). A list also
holds entries of the kind `program`, which a UI shows in place of a program's address.

**Lookups.** An input with a `labelKind` and a `from` of a read other than `quote` is a lookup. An
example is `vault.withdraw`'s `asset`, which the `position` read finds from the vault. A client
reads a lookup before it picks the implementation, because an implementation's `applies` may test
the input. No binding can pick the lookup's implementation yet, so it takes the read interface's
one match by `applies`. A client refuses an implementation that binds the read to another
implementation. The person may state the input instead, as for a vault without a `position` read.
An amount in an interface output's mint, such as `shares` in `{outputs.shareMint}`, takes the mint
from a lookup output of the same name. So `all` counts the shares that the person holds.

An output can state a `labelKind` too, such as `multisig.create`'s `multisig`. A client that keeps
a kind, such as a wallet that follows the multisigs that its book labels with the kind, offers to
add the address that a landed intent output. No message prints it. A read's array output of a kind
lists the entries of that kind, such as `stake.list`'s `accounts` of `stake.account`, so a client
finds the read by the kind of its input.

**Witness sources.** An `intent` output names where its witness comes from: an `intent` output of
a read. The read's intent check names the output that pays the witness's rent (4.20). The
implementation binds the read as it binds any read. The service runs the read for an intent that
holds no `witnesses`. The witness proves nothing until `begin_intent` builds it and compares it with
the output, so a wrong read fails the plan.

```json
{ "name": "transaction", "type": "intent", "from": "{reads.stored.outputs.intent}" }
```

**Stated signers.** A program that runs a stated intent later signs for an account only by seeds.
An implementation with a stated payer declares the address of each signer input of
the stated intent other than the payer: the program address of its seeds and one more byte, `first`
plus the input's place among those inputs. A client sets each one that the request leaves out, and
refuses another address. The builder checks the same addresses, so the declaration adds no trust.
`squads.v4.propose` declares Squads' ephemeral signers of its transaction (4.7.1):

```json
"statedSigners": { "pda": { "program": "SQDS4ep65T869zMMBKyuUq6aD6EgTu8psMjkvj52pCf", "seeds": [
  { "value": "multisig", "encoding": "utf8" }, { "value": "{accounts.transaction}", "encoding": "address" },
  { "value": "ephemeral_signer", "encoding": "utf8" }] }, "first": "1" }
```

**Implementation inputs.** An implementation declares inputs of its own, which only it reads, such
as the pool of an Orca swap. Each one is optional, and the implementation's message prints it, so
the signed text names the value. `Implementation::parse_without_hints` checks the message, so the
registry refuses at `publish` an implementation that hides one. A read binding can be an object that binds
inputs of the read implementation. `token.swap` declares a `route` read beside `quote`, with the
same inputs, so each Orca swap binds `route` to its route implementation and fills its pool from
it. A read implementation declares inputs, but binds no read, so reads stay one level deep.

```json
"inputs": [{ "name": "pool", "type": "address", "optional": true, "labelKind": "pool",
             "from": "{reads.route.outputs.pool}" }],
"reads": {
  "route": "chewing.glass/orca.whirlpools.swap.route@^1",
  "quote": { "implementation": "chewing.glass/orca.whirlpools.swap.quote@^2", "inputs": { "pool": "{inputs.pool}" } }
}
```

1. An implementation input is not a signer, has no `new`, and has no `amount` display. Its name is
   not the name of an interface input. `{inputs.<name>}` finds the interface's input first.
2. `from` names a read of the interface that the implementation binds. The output is of the
   input's type. A typed value overrides it.
3. A binding binds only the read implementation's own inputs. Each bound value is an input or a
   literal of the same type.

**Rank.** An interface input that a read fills can state `"rank": "higher"` or `"rank": "lower"`,
such as `minOut` of `token.swap` and `maxCost` of `token.create`. A client that quotes several
implementations ranks them by the value that each quote gives this input. The input is a `u64`, and
an interface ranks one input at most. A rank agrees with the postcondition that the input bounds:
`higher` on an inflow's `min`, and `lower` on an outflow's `max`. The spec and the compiler check
the rule with one predicate, `rank_faults`. A minor version can add a rank, and only a
major version can change or drop one.

## 5. Security

_SDLC §2 · §3.1 · §11_

**Tier: Critical** for production and for changes to authorization, onchain logic, or fund movement.
Builders and `begin_intent` decide fund movements. Section 9 lists the production gates.

**Touches.** Public addresses and chain state. In production: customer addresses, amounts, and
counterparties.

```mermaid
flowchart TB
  subgraph Untrusted["Untrusted: a lie fails the transaction"]
    SVC[Intent service]
    REM[Remote endpoints and adapters]
    SRPC[The service's RPC]
    PRV["The service's prover, when the caller asks: sees the spend"]
  end
  subgraph Signer["Signer side"]
    VER[Client verifier]
    SIGN[Signer]
    VRPC[The signer's RPC]
    WAL["The caller's wallet or custody: keys, notes, proofs"]
  end
  subgraph Chain["On-chain, in the same transaction"]
    REG[Registry: interfaces and implementations]
    VI[begin_intent]
    BLD[Builders, under CPI]
  end
  CALLER[Caller] -->|intent| SVC
  REM -->|result| SVC
  SRPC --> SVC
  REG -->|documents, simulated builders| SVC
  SVC -->|"flow: the next step's transaction and message"| VER
  SVC -->|"build: a shielded statement, through the caller"| WAL
  WAL -->|"built spend, through the caller"| SVC
  WAL -.->|"a spend's private inputs, to prove it"| PRV
  REG -->|documents| VRPC
  VRPC --> VER
  VER -->|"message rendered from the transaction, unverified instructions listed"| SIGN
  SIGN -->|signed transaction| VI
  VI -->|"rebuilds and compares the built instructions"| BLD
  VI -->|reads| REG
  VI -->|"writes the guards, which end_intent checks"| REG
```

**Fail closed.** A dependency that fails, lies, or goes stale stops the transaction. The service
cannot make a signer approve what the message does not say, so the worst case of an outage is
denial of service.

| Dependency | Fails or disappears | Lies or goes stale | Recovery |
| :-- | :-- | :-- | :-- |
| Intent service | No plans | `begin_intent` or the assertions refuse a false plan | The Rust client plans over any RPC |
| The service's RPC | No plans | A false or stale account builds a transaction that fails onchain | Another RPC |
| Remote endpoint | That implementation cannot plan | Tier 2: the assertions refuse anything outside the postconditions. It can change accounts of unknown kinds (4.16). Tier 3: only the simulation checks it. | Another implementation |
| Builder | That implementation cannot plan | Instructions within the postconditions, and a false output | Another implementation |
| Builder or target program upgrade | The builder cannot plan or run | A pinned builder slot mismatch stops execution before the builder runs. An unpinned builder or another target can change behavior within the postconditions. | Pause or unapprove the old implementation. Publish a new version and explicitly approve its reviewed deployment. |
| Registry program | No plans | A `begin_intent` or `end_intent` bug can pass a transaction that breaks a guarantee | An audit, and a multisig upgrade authority |
| Registry admin | No new organizations | A stolen admin can create organizations for free names, or open creation, and cannot change an existing one | A multisig admin, or a program upgrade |
| Flow builder or endpoint (4.19) | The flow stops at a stopping point | It can pick steps that waste time. Each step still verifies. | `POST /v1/intents/recover` |
| Jito block engine (4.19) | A bundle does not land, expires, and plans again | It can land part of a bundle. Each stopping point is recoverable. | `landing: inOrder` |
| The caller's wallet or custody (4.17) | No shielded step plans | It can build another statement. The pool limit and the assertions bound it, and its signer refuses a statement that the intent does not require. | Another wallet of the owner |
| The prover, the host's or the service's (4.17) | No spend is proved | A false proof fails the host's check against the pool's verifying key. The service's prover sees the spend. | The other prover |
| Privacy Rings: the pool, its circuits, and its proving keys (4.17) | No shielded step lands | A changed key set fails the circuit pin. A forged setup can mint, which is trust in Helius's setup and upgrade authority. | None. Public intents still run. |
| The caller's `progress` value | The caller cannot continue | A changed value stalls or repeats the caller's flow | `POST /v1/intents/recover`, after `pendingUntil` |
| The signer's RPC | The signer cannot verify, so it does not sign | A non-Bunker verifier compares cluster and verification account data from two providers. A mismatch stops signing. Two providers that agree on false data can change the text. | Restore service from independent providers that agree on the chain and verification accounts. |

**Where trust remains.** The intent service alone reaches none of these.

1. The non-Bunker signer's two independent RPC providers, for the message text.
2. Each builder and the upgrade authority of each unpinned builder, within the postconditions.
   A pin binds a deployment slot. A new pin trusts the reviewed deployment at that slot.
3. The code of `begin_intent` and `end_intent`, and their guards (`sdp-intents-guards`).
4. Outputs, which trust the recipe.
5. Tier 3, and an intent with the onchain checks off, which only the simulation checks. The
   message says so.

**Builder upgrade control.** The approve authority can set one builder pin per published
implementation version. `set_builder_pin` records the reviewed loader-v3 program and its slot.
The planner includes the loader's ProgramData account in verified execution. Each builder call
checks the program, its ProgramData account, and the active deployment slot before CPI.
A missing or invalid account fails the call. A new deployment requires a new implementation
version, review, pin, and explicit approval. The existing version keeps its pin after unapproval.
Earlier signatures for that version cannot authorize the replacement deployment. Deliberate use of
an unpinned deployment requires explicit approval of a new version. ProgramData authenticates the
deployment slot. Verified-build evidence authenticates the reviewed artifact.

`sdp-intents lint` warns (`unboundedBuilder`) on each `program` recipe that states no `invokesOnly`
postcondition. A reviewer pins the builder's deployment or adds the postcondition before approving
the version. The warning blocks neither `lint` nor a publish, because a pin is registry state that
`lint` cannot read.

**Keys.** The service holds no signing key. Explicit relay execution calls the configured Kora signer. A shielded spend comes from the caller's
own wallet or custody, which signs only a pool instruction that it built from the intent's statement
(4.17, prototype item 6). A forged `build` gets nothing signed. The service never reads a private
balance, and sees a spend only when the caller asks it to prove one.

**Signing and settlement trust boundaries.** These controls are Critical under the Foundation SDLC.
The owner and local signer approve operations from the locally entered request.
The planner and relay supply candidate transactions. An exact transaction review binds their bytes and signers to that request.
Bunker owner text includes a versioned commitment to the registry check and its account keys.
The Bunker program derives the commitment from the execution check. The registry verifies the signed text.
A changed recipient, economic term, builder value, or execution option requires a new owner signature.

The wallet uses its configured RPC for contact data, mint precision, and confirmation.
A withheld or inconsistent response prevents confirmation. A compromised RPC can misreport account data and settlement.
The signing wallet keeps its own fee ceiling and checks the network quote for the final message.
The API proxy returns JSON with headers that prohibit document execution. The API service can still fail or withhold data.
An external quote can assist review. The signing request requires an explicit minimum output.
The wallet offers the quote as a row that the person accepts into the command.
A multisig proposal reads quotes for the transaction that its vault will execute.
For a decimal minimum whose mint is an output, the wallet resolves the pinned recipe through its configured RPC.
The wallet refuses to prepare the proposal if the registry documents or mint cannot be read and validated.
An RPC that lies about the reserve or mint can change the conversion. The signed proposal commits to the resulting base units.
The flow service requires matching transaction history before it marks a submitted attempt complete.
An expired attempt with unknown history remains unresolved. The caller must retain its progress and transaction signature.
A caller can still change its own progress. Onchain checks and local signing review constrain the resulting transactions.

Private transfer authorizations commit to the pool's proved spend. A different set of notes requires a new signature.
The pool prevents reuse of notes from the same spend. The seeded verifiers remain available only in the test build.
Private playground signing requires owner-side witnesses before it can accept private spend actions.
Private Bunker test routes require a loopback listener.
Kora requires a local owner grant for sponsored setup. It reserves a per-process budget before submission.
`--bunker-sponsor-any-owner` gives every owner one sponsored open. The service accepts it only when its RPC returns the devnet genesis hash.
New owner keys can then use all of the budget.
An ambiguous Kora response consumes the reservation. Restarting the process reloads the configured grant and budget.

**Compact bunker authorization.** This is a Critical change to onchain authorization and fund movement.
The compressed payload and its account indexes are untrusted. Expansion checks the format and bounds before registry validation.
Version IDs come from registry-owned version accounts with the expected discriminators. Existing registry constraints validate the restored documents.
The owner's signature covers the rendered text, and that text names exactly one expanded registry check (4.5).
The check includes document IDs, typed inputs, builder choices, conditions, and CPI instruction bytes and roles.
The relay fee moves between associated token accounts. The suffix names the amount, mint, and recipient.
A Whirlpool deposit's text prints the plan price and `slippageBps`. The builder derives the deposit's price bounds from them alone.
Changing a recipient, economic limit, or price quote invalidates the signature.
The relay gateway compares the fee terms with its configured quote.
The bunker verifies the signed message before execution. An intent can state which onchain guarantees it requires.
The bunker runs a `BegunIntent` only after its signature check of the text that the registry rendered succeeds.
The bunker reads the text only from the scratch account that it passed to `begin_inner_intent`.
A begin call refuses a scratch account that a begin call of the same slot wrote, and closes an older one before it writes. So no text that another instruction wrote passes.
Malformed compression, stale approvals, changed labels, and incorrect signatures stop execution and roll back the relay payment.
The bunker's signature check uses the existing exact `brine-ed25519` version, through `sdp-intents-owner-schemes`. It requires no external service or freshness source.
A verification failure stops execution. A verification defect can compromise authorization and requires security review before production.

**Audit remediation.** The signing and account guard changes are Critical. They affect owner
signatures, delegated token spending, and the balances that a program-derived address can move.

The December 7 internal reviews are **Intents audit findings** and **Intents pre-release security
review**. The second review records F01–F08, B01, A01 and A02 as addressed in its follow-up revision.
The release review must verify those statuses at the release commit and record a disposition for
D01–D10, H1–H6, M1–M5, and P1–P4 in the internal audit register. These groups include test-only findings
and design findings. The release reviewer must identify any findings that still affect production.

The registry checks the serialized CPI roles before execution. The invoker grants each declared
signer role only to the executing PDA or a fresh transaction signer. Within one instruction,
Solana combines the privileges of duplicate account addresses. Guards account for that effective
role. A different instruction receives its own declared roles. Final account state must retain
the identity and authority covered by its balance guard. A private-earn call also preserves
lamports in each existing buffer token account and preserves its extension bytes.

The planner, remote endpoint, and browser service responses cross untrusted boundaries. A service
can withhold a plan or supply one that the signer refuses. Browser signing uses the configured RPC
and registry state to reconstruct the operation. Missing or incompatible account data stops
signing. An RPC that supplies false state can mislead the review. Onchain checks still apply to
registry state, account identities, nonces, and expiry. A compromised signer can disclose or use
its keys. The local wallet has a separate development route that requires an explicit process
option and a loopback RPC.

The runtime enforces account ownership and token programs define the account formats. A changed
format of a known kind can prevent execution. A remote build does not check an account of an
unknown kind (4.16). A compromised token program or registry upgrade can invalidate these
guarantees. A pool that stops responding prevents private-earn execution. An incorrect float or signer check can expose the funds controlled by that signer.
The deployment authority must verify the program artifact and the verifier provenance. Seeded
verifiers serve local tests only.

**Canonical message layout.** This Critical change modifies the bytes that authorize Bunker execution.
The implementation ID starts the message. Its immutable definition binds its interface.
The registry-owned organization account supplies the publisher name. The text does not need the interface publisher account.
The registry, planner, and verifier use the same renderer. Only the renderer inserts line breaks.
Templates, labels, and input values retain their single-line restrictions. They cannot inject another field.
A signature for the old layout does not authorize the new layout. Clients and programs must update together.
A changed implementation, check description, rent cap, relay amount, network, or validity field fails signature verification.
Network names retain the same cluster identity. The layout capitalizes known network names for display.
Ordinary transaction fees include signature fees and priority fees. Computing this field requires no additional RPC request.
Transaction signatures bind these fees. A Bunker relay signature binds the separate vault reimbursement.
Message size limits remain unchanged. Nested outcomes retain their existing rendering.
The layout adds no dependency. Existing RPC and registry failure behavior remains unchanged.
Removing the interface publisher can remove one account read when the publishers differ.
The implementation line alone does not provide an interface or organization allowlist.

**Nested implementation ids.** This Critical change modifies the bytes that authorize a multisig
proposal, approval or execution. Two approved implementations can render one sentence, so a text that
names only the outer implementation lets one signature cover either inner one. Each nested block now
starts with its implementation id. The registry takes the name and version from the version account
that the intent's ids derive, and the organization name from the registry account at that
document's publisher. A caller cannot supply either. The `Checked:` line of a witness comes from the
intent output that the registry compares, not from a builder's text. The planner passes the stated
intent's publishers to a check that renders a text, and `begin_intent` skips that text. A signature
for the old layout does not authorize the new one. The change adds no dependency.

**New accounts that sign.** This Critical change adds a signer that is neither a payer nor the PDA
(4.5). The interface, not the built instructions, chooses which accounts sign. A malicious service can
only name another new account, which the owner's text shows and the client's key cannot sign for.
A malicious relay cannot sign for the new account, and Kora refuses a co-signer. A malicious proposer
cannot name an account that Squads does not sign for, because the builder requires the ephemeral
signer and the registry checks the build. A defect in the role marking fails at the CPI as a
privilege escalation. It cannot grant a signature, because only a key holder or Squads' seeds sign.

**Flows.** A flow adds no trust to a step. It adds two risks: a stop between steps can leave funds
with SDP's ring program, and a step planned twice can land twice. 4.19 rules 1 and 2 control them.

**Configurable expiry.** This Critical change replaces public bunker slot freshness with a signed time window.
Only the controlling owner's signature changes the policy. Every compact execution reads the policy from its canonical account.
A client-provided maximum cannot weaken it. A missing lookup permits only the fixed five-minute default.
Policy changes consume the nonce, so increasing the limit cannot revive earlier signed messages.
The current policy also bounds configuration signatures. Configuration cannot authorize transfers or other instructions.
Clock is the time authority. An unavailable or invalid Clock stops execution. False chain time affects authorization timing.
The signed start and deadline remain public. They do not attest the actual time of signing or prevent future-dated pre-signing.
The wallet displays both times. Public execution no longer depends on a recent hash challenge.
No production dependency is added. Tests use the existing exact `solana-clock` 4.0.0 version for time boundary checks.

**Service request boundary.** The controller refactor is Critical because it moves request parsing around wallet authorization.
Serde parses HTTP fields before service operations run. The compiler still checks registry inputs and unknown plan fields.
Wallet resolution still reads the canonical lookup and bunker state. Continuations resolve the wallet again from the chain.
Progress cannot deserialize an internal signer. Client fields cannot select a signing authority or waive signature verification.
The refactor adds no dependency. Existing dependency failure behavior and onchain authorization checks remain the same.
An incorrect request type can reject a valid request. A missed authority check can permit an unauthorized relay submission.

**Package boundaries.** The package refactor is Critical because it changes code around signing and transaction verification.
The [source guide](../../README.md) describes each package boundary and its verification commands.
Public Rust paths, TypeScript imports, transaction encodings, and canonical message text remain the same.
The local wallet and test provider parse HTTP requests with Serde contracts. Malformed field types return structured `400` errors.
The TypeScript verifier parses RPC and WebAssembly responses before it returns typed values. Malformed responses fail with `VerifyError`.
The local wallet still verifies each transaction and compares each private spend with its recorded statement before signing.
The relay still checks signatures, payments, and unchanged message bytes. Client data cannot waive these checks.
A compromised wallet process can sign with its local keys. A valid but false RPC response retains the existing RPC trust risk.
Dependency failure behavior remains the same. The refactor adds no external service, and RPC request counts remain the same.
Serde 1.0.229 and bs58 0.5.1 become direct dependencies where typed request parsing uses them. Both versions already exist in the workspace.
Node types 26.6.5 support the TypeScript tests. They add no runtime code. The lockfiles pin these versions.
The wallet-policy size assertions cover 32-bit WebAssembly and 64-bit native targets without changing its account format.

| STRIDE | Where | Control |
| :-- | :-- | :-- |
| Spoofing | A false builder, version, or name, or a squatted organization name | Organizations created only by the admin at launch, approvals, and immutable versions |
| Tampering | Builder, remote, or RPC output, and instructions outside every span | `begin_intent`, the assertions, and the signer's verifier |
| Repudiation | Which code built a transaction | Exact versions and the builder in the plan |
| Information disclosure | Inputs to a remote endpoint, private balances, and a spend that the service proves | Only inputs and payers go out. The service holds no viewing key and keeps no witness, and the caller can prove in its own host. |
| Denial of service | Slow simulation, RPC, or endpoint, and a request that names many ids, accounts, or a busy history | Round and compute limits, an RPC budget for each request, a concurrency limit and a timeout, and caches of fixed capacity (4.4) |
| Elevation of privilege | A payer or signer input in a built instruction | The builder account rule (4.2) and rule 5 (4.5) |

## 6. Data classification

_SDLC §13 · §15_

| Data | Class | Where |
| :-- | :-- | :-- |
| Definitions, builder source, fixtures | Public | Repository |
| Bunker label books, including names paired with counterparty addresses | Public | Registry accounts and transaction history onchain |
| Playground inputs, local test keypairs | Internal, with no value on any cluster | Developer machine, process memory |
| The `progress` value of a private flow (4.19) | Internal: it names the amounts and the vault that the ring hides | The caller's store |
| The witness of a spend that the service proves (4.17) | Restricted: it holds the spent notes and the owner's nullifier secret | Service memory for one request. Never logged or stored. |

Encryption at rest (§13), hardware-backed access (§13), rotation (§6.4), a credential inventory
(§6.5), and separate credentials per environment (§12) do not apply: the prototype holds no
credentials, and a witness lives only in the memory of one request. Before production, the service's
prover needs an attested enclave (4.17). The named owner (§4) is Noah Prince.

The prototype is not a production system, so it is not in the systems inventory (§15).

The label intent tells the owner that the name is public onchain. Removal changes the current
label book. Prior transactions can retain the original value. When publishing the warning, approve
`chewing.glass/sdp.labels.add@1.1.3` and explicitly unapprove `1.1.2` on each deployed registry.

## 7. Monitoring

_SDLC §8.1_

`GET /metrics` counts requests by outcome, RPC calls by method, and cache reads. Production alerts
on `verify` failures, payer rule failures, builder upgrades, refusal rates, and simulation latency.

M3 requires three Bunker monitors. Run each first on devnet and record an alert receipt before the
mainnet launch. The [devnet monitor](../../devnet/README.md#bunker-monitoring) reads finalized Bunker
transactions and checks a known history response against independent ledger evidence.

| Monitor | Alert |
| :-- | :-- |
| Bunker flows | A vault's net SOL or token debit exceeds its reviewed per-asset limit, or the monitor loses finalized history. Track delegated assets and other transactions outside Bunker execution through the production indexer. |
| Bunker owners | A proposal, acceptance, cancellation, or config authority change has no matching operating record. |
| Known-answer canaries | The finalized debit, known intent text, or expected authorization outcome differs from the fixture. The authorization canary must exercise the live planner and a valid and invalid execution in simulation. |

The scheduled deployment must persist the finalized cursor, alert on missing runs, and route
alerts to the on-call team. An RPC outage or incomplete history stops cursor advancement.
A stale RPC or missing canary creates a monitoring failure. A dishonest RPC can hide events, so the
production indexer must corroborate finalized evidence. The monitor has no signing key.
The on-call team checks suspicious outflows, owner changes, and unplanned upgrades against the ledger.
The pause multisig pauses the affected definition or Bunker execution when the runbook requires it.

### Kora fee payer

Kora holds the only hot key of the relay. The key pays fees and rent, and it cannot move vault funds.
A stolen key or an abused gateway can only drain the fee payer's own balance, so the configuration
bounds that balance and the monitors watch it. The mainnet configuration is in the repository, and
each change gets the same review as a program change.

| Setting | Mainnet value |
| :-- | :-- |
| Signer | A key service, such as a cloud KMS or an HSM, signs for Kora. The key is never in an environment variable or a file. |
| Balance | The fee payer holds at most one day of expected spend. A scheduled job tops it up from a Foundation multisig, never past that ceiling. |
| Listener | Kora listens on loopback only, and only the intents service calls it, with an API key from the secret store. |
| Methods | `sign_transaction` only. `sign_and_send_transaction` is off. |
| Validation | `require_one_of_programs` names the bunker program. `max_allowed_lamports` stays at the largest relayed shape that `squads::relay_outflow` pins. `max_priority_fee_lamports` is 0, `max_signatures` is 2, and durable transactions are off. |
| Sponsorship | A sponsored open or key registration needs a grant for that owner. `--bunker-sponsor-any-owner` stays off, and the service refuses it on any cluster but devnet. The sponsorship budget is a daily cap in a persistent store, so a restart does not reset it. |
| Rate limits | The service limits relay and sponsorship requests for each client before they reach Kora. |
| Metrics | Kora's `[metrics]` is on, and the monitors below read it. |

Each of these alerts pages the on-call owner:

| Monitor | Alert |
| :-- | :-- |
| Balance | The fee payer's balance is above its ceiling or below its minimum, or a top-up did not run. |
| Spend | The fee payer's net spend in a window, after the relay fees that bunkers paid it, exceeds the expected spend. |
| Sponsorship | Sponsored opens or key registrations in a window exceed their threshold, or the daily cap is reached. |
| Key use | A finalized transaction that the fee payer signed does not call the bunker program, or has no entry in Kora's signing log. |
| Availability | Kora's health check fails, or its refusal rate rises above its threshold. |
| Configuration | The running Kora configuration differs from the reviewed configuration in the repository. |

## 8. Platform controls

| Area | State |
| :-- | :-- |
| Toolchain (§3.2.3, §3.2.4) | `rust-toolchain.toml`, a `justfile`, and committed lockfiles in each workspace |
| Rust (§3.2.8) | `rustfmt.toml`, Clippy with `-D warnings`, and workspace lints. No `unwrap`, `expect`, `panic!`, or `unsafe`. |
| Programs (§3.2.1) | Checked arithmetic, and owner, PDA, and discriminator checks on every account read |
| New dependencies (§3.2.2) | Anchor v2 (`otter-sec/anchor`, by git revision), the Squads v4 client, `wincode`, `bytemuck`, `spl-token-2022`, `spl-tlv-account-resolution`, `kvault-interface`, `klend-interface`, `brine-ed25519` (the bunker verifies signatures without the precompile's 5,000-lamport fee), `litesvm` (with `precompiles` in tests), `axum`, `vite`, and `react`. All pinned exactly. |
| Deployment (§3.5) | Local Surfpool and a public devnet prototype |

| Authority | Devnet | Production requirement |
| :-- | :-- | :-- |
| Bunker and registry program upgrade | Devnet deployer listed in the [devnet runbook](../../devnet/README.md) | Reviewed 4-of-7 upgrade multisig with a 24-hour timelock |
| Foundation-published builders, including Kamino, Squads, Token-2022, program and stake builders | Devnet deployer for the programs in `devnet/programs.json` | Record the upgrade authority for each builder. Apply the same multisig and timelock to Foundation-controlled upgrades. |
| Registry admin, and the organization, update and approve authorities of `solana.org` and `bunker` | Devnet deployer | 4-of-7 multisig with a 24-hour timelock. Each authority moves in one step, so the timelock gives the signers and the alerts time to catch a wrong move. The Bunker organization belongs to the Bunker program upgrade authority. |
| Registry definition pause | Devnet deployer | Separate pause multisig with no timelock, because it can only stop a definition |
| Bunker emergency pause | Current devnet pause account | Separate emergency pause multisig. Only the Bunker upgrade authority rotates it. |

**Mainnet release path.** No laptop deploys to mainnet. A GitHub Actions workflow on the protected
branch runs every test and the Kani proofs, builds the verified build, proposes the upgrade to the
Squads v4 upgrade multisig, and prints the program hash. A release engineer builds the same commit
on a laptop and compares its hash with the hash that the workflow printed. Each approver checks the
program hash in the proposal text before approving. The devnet scripts (`scripts/ship`,
`scripts/host`) deploy from a laptop and do not apply to mainnet. The release workflow is not built.

## 9. Gates before production

Production is a separate project with its own design document.

1. Critical tier (§2), internal security review, and external audit (§3.4.3) of the service, the
   registry with `begin_intent`, the bunker program, and every builder. The bunker's audit covers
   the crates that it runs: `sdp-intents-inner-intent`, `sdp-intents-bunker-text`,
   `sdp-intents-render`, and `sdp-intents-owner-schemes` with the signature verifiers that it pins
   (`brine-ed25519`, `solana-ml-dsa`, `fips204`). The audit covers the commit of the verified build
   that deploys.
2. Deploy builders and the registry per §3.5.1 through the mainnet release path (section 8), with
   verified builds, IDLs, multisig upgrade authorities, and a multisig registry admin. Pin reviewed
   builder deployments where the implementation must stop on upgrade. Record the owner and residual
   trust of each unpinned builder.
3. A threat model for the service and the registry (§3.1).
4. M3 monitoring as in section 7 (§8.1). Record the devnet flow, owner-change and canary alert
   receipts before mainnet. Production runs under version-controlled monitoring configuration.
5. An audit of the guards and their evaluator (`sdp-intents-guards`, `end_intent`).
6. An audited Anchor v2 release, or a builder audit that covers it.
7. M3 non-Bunker signers use locally configured independent RPC providers for verification account
   reads. Exercise disagreement and provider failure on the mainnet configuration before launch.
8. Use a Foundation-owned source repository for production verified builds. Protect `main` and
   release branches with an active ruleset, signed commits, passing CI and two independent approvals.
   Require Code Owner review for `programs/`, `crates/`, `definitions/`, signer packages and release
   workflows. Protect `.github/CODEOWNERS` itself. Verify the rule with a test PR before the first
   mainnet upgrade proposal. Record the protected commit and its review evidence in the proposal.
9. Keep organization creation gated until production governance approves a change and reviews the
   resulting trust for existing open bunkers.

## 10. Status

| Built | Measured |
| :-- | :-- |
| The registry, the service, the CLI, the playground, and the builders of 4.14 | Every flow of 4.14 lands on a mainnet fork |
| `begin_intent` with static, program, and remote recipes | About 32,600 compute units for an SPL transfer (4.6) |
| The warm cache and the first-fetch prefetch | One `getMultipleAccounts` for a cold SPL transfer |
| Every transaction version | v0 with lookup tables and v1 land through the CLI, and legacy through the provider. A guarded SPL transfer is 1,018 bytes as v1. |
| Flows: static flows, the loop, `progress`, the in-flight rule, the worst step tier, the guarantee check, step binding, the flow part of the message, and stopping with a recovery | `privacyRings.token.transfer.shieldFirst` runs to done in the e2e and the playground |
| The shielded statement, circuit documents, and proofs | Shield, transfer, and unshield of SOL and USDC land with both onchain checks on |
| The implementation-first message, its expiry, decimal amounts, and deprecation | `begin_intent` refuses an expired intent |
| SDP's ring program with share notes and a float, `begin_inner_intent`, `end_intent`, and projected state | Private Kamino and Jupiter Lend positions enter and exit on a mainnet fork (4.17). The float refuses a lower balance, a new buffer token account above its bound, a closed one, and a new delegate (`programs/private-earn/src/buffer.rs`). |
| The bunker and `begin_inner_intent` | A USDC and a SOL transfer land from a text signature. Other text, a replay, and another key fail (`e2e/bunker.mjs`). |
| Squads v4 propose, approve, and execute, for a keypair member and a bunker | Each lands in LiteSVM with the mainnet Squads v4 program. A witness, a stated intent, a stored transaction, or a bunker text that differs fails (`programs/registry/tests/registry/squads`). |
| The stored check of 4.7.1 with its guards (stage 2), the proposer's expiry and rent cap, and lookup tables | A direct Squads execution runs it. A changed instruction, a check that reads another transaction, a moved check, changed roles, an expired check, and a stored intent that moves more than its outflow fail, and a remote recipe is refused (`squads/checked.rs`). A checked message that loads keys from a table executes (`squads/lookup.rs`). A Kamino Lend deposit and withdrawal execute after the reserve changes (`squads/kamino.rs`). A Token-2022 send executes after someone creates the recipient's account, and fails after its hook's meta list changes (`squads/token2022.rs`). |
| Program upgrades and IDLs as intents | Both land in LiteSVM with their hashes in the message. The builder refuses an IDL buffer that another key controls (`programs/registry/tests/registry/upgrade.rs`). |
| Funder slots and account kinds in the implementation (4.5) | In LiteSVM a declared slot funds a new label book, and an undeclared one fails with `PayerOutsideFunderSlot`. `end_intent` refuses a declared authority that changes (`verify_remote.rs`). On devnet a keypair member proposes through Squads while another key pays the rent from the declared slots. |
| Witness sources, `intent` read outputs, and stated signers (4.21) | On devnet the wallet proposes, approves, and executes a vault send with an expiry and a member's addition and removal through the service, which fills each vote's witness from `multisig.storedIntent` and each new account from the stated signers. A stored transaction whose transfer changed after the proposal fails onchain with `WrongInstruction`, and the service refuses its vote. `apply --multisig` publishes a document and sets its head through a two-member multisig. LiteSVM: `squads/checked.rs`, `squads/lookup.rs`, and `squads-builder/tests/read.rs`. |
| What a read's `intent` output builds (4.20) | On devnet `multisig.storedIntent` 2.0.0 answers `matches: false` for proposal 7 of the "team" multisig, whose stored transfer of 0.003 SOL states 0.002 SOL, and `matches: true` for proposal 6. The wallet names a proposal by its intent only on a match. LiteSVM: `squads/checked.rs` reads a stored transfer of 2 SOL under a stated 1 SOL. |
| Every registry authority as an intent (4.10) | On devnet the two-member "team.test" multisig moved the registry admin from its vault back to the deploy key with `set-registry-admin --multisig`, and moved the update authority of `team.test/note.balance` with `apply --multisig`. LiteSVM: `configuration.rs` creates an organization, gates, moves the admin, and changes a labels list. `squads/administration.rs` moves the admin through Squads. |
| The registry's administration as intents (4.10) | Each change lands in LiteSVM and on a mainnet fork, and on devnet through a multisig proposal. A buffer that changes after the plan fails (`programs/registry/tests/registry/administration.rs`). |
| Reads (4.20) | On a mainnet fork, `token.balance` takes 2 RPC calls, and `kamino.vault.position` 6. On devnet the wallet reads its token names, positions, stake accounts, and multisigs only through `POST /v1/reads`. A cold load of the test vault sends 2 to 4 batches, which take 5 to 9 `getMultipleAccounts` in all. |
| Packing a static flow's steps, `bpf.program.release` | One transaction upgrades a program and sets its IDL, with a `begin_intent` for each step (`e2e/squads.mjs`) |
| A stated flow and a witnessed flow in Squads v4, and `begin_inner_intent` | A keypair member proposes, approves, and executes `bpf.program.release` in LiteSVM, and a bunker proposes it four programs deep (4.7) |
| Bunker scope (4.7.2) | In LiteSVM, a scoped bunker sends, proposes and approves only in-scope intents. An out-of-scope send, stored intent or flow step fails with `OutOfScope`, a raw proposal with `UncheckedOutput`, and every forbidden mode change with `ScopeLocked` (`programs/bunker/tests/scope.rs`, `squads/scope.rs`). |
| A bunker's private spends, with the playground's browser prover | On a mainnet fork, an owner registers, shields USDC, pays another owner, and enters Kamino. A proof of other text, or a text that names another amount, fails (`tests/bunker.rs`). In LiteSVM, a replayed registration, a private text with a book, and the buffer or the vault as a payer fail (`programs/private-earn/tests`, `programs/bunker/tests`). |
| New accounts that sign (4.5, 4.7.1) | In LiteSVM, a bunker creates an account with a key that its caller generated, and a member proposes, approves, and executes one at ephemeral signer 1. A new account that existed, and an address other than the ephemeral signer, fail (`squads/new_account.rs`). |
| Labels (4.5): books, lists, `labels.add`, hints, and suggestions | In LiteSVM, a transfer prints a label that `labels.add` set, and a bunker's Squads vote reads its stored transaction in the vault's labels and lands. Another book, or a label changed after signing, fails (`programs/registry/tests/registry/labels.rs`, `squads/labels.rs`). |
| Landed outputs and event layouts, and named outcomes with their event conditions (4.1, 4.19) | In LiteSVM with mainnet kvault, a Kamino deposit's outputs equal its balance changes, and a withdrawal across two reserves sums two events. On a mainnet fork, `hastra.wylds.vault.redeem` ends `fulfilled` with `assetsPaid` when RedeemCompleted lands, and `cancelled` on RedemptionCancelled. |

The prototype also serves `POST /v1/prepare`, which returns the plan of a one-step request without
`progress`. The service runs the loop. The Rust client does not run it.

Not built:

1. The multisig wallet and the static flows of 4.7, and a ceremony for the bunker's circuits (4.17).
   Of multisig members: spending limits, batches, and decimal amounts in a nested intent.
2. A real Plume implementation, which needs a wallet that Plume approves, and WisdomTree implementations.
3. Parity fixtures from SDP's builders, golden fixtures, and a compatibility corpus in CI.
4. A LiteSVM feature set that matches the cluster.
5. Of private intents (4.17):
   - an implementation whose spend deposits and also consumes notes. The wallet builds and proves
     one, and none lands.
   - policy rings, `bind`, and a shielded implementation whose spend runs in SDP's ring program.
   - a circuit's `module` and a WebAssembly prover, an app circuit's verifying key, and ZK apps.
   - the anonymous rail, and the browser verifier's check of a shielded statement.
   - a check at `publish` that a recipe's circuit exists.
6. The postconditions and clusters that SDP's other modules need (4.18).
7. Of flows (4.19):
   - program and remote flows.
   - `POST /v1/intents/recover`, which finds an owner's stopping points with no `progress`.
   - step inputs from earlier steps' outputs, a step's `ready` wait, and the `data` and `balance`
     conditions, which a request and its claim need.
   - an event in the same transaction as the landed step that bounds its search. The search reads
     only later transactions.
   - the recoverable check, Jito bundles, and `execute_step`.
8. A limit on the spends that the local wallet records and never signs. It is a development wallet,
   and it keeps them in memory until it restarts.
9. Of the service's bounds (4.4):
   - an integrity check on `progress`. The service reads each step's slot from the cluster, but a
     caller can claim another successful signature as its step. That changes only its own flow.
   - a limit for each caller. The bounds hold for each request and for the service as a whole.
10. Of the guarantees:
    - a check at `publish` that a remote recipe's endpoint is https at a host name. The service's
      transport checks it at each call.
    - one evaluator of the postconditions. `begin_intent`, `begin_inner_intent`, and `end_intent`
      share `sdp-intents-guards`, and the planner builds the same guards. Its simulation check
      evaluates rule 3's guards with the same evaluator, and sums a key's SOL with the same
      account kinds, but its amount checks are its own code.
    - a strict guard for an account of a program that the code does not know. Rule 3 keeps an
      authority only where a native kind or a declared kind places it.
    - the Token-2022 extension state of the float's token accounts.
    - a derivation message in SDP's own domain. The private bunker signs Privacy Rings' message, so
      its signature also derives the owner's Privacy Rings keys.

## 11. Cost

About 37 engineering days for one engineer. No infrastructure or vendors: everything runs locally.

## 12. Out of scope

1. Changes to SDP routes or production code.
2. Custody and signing: adapters, routing, and provider calls. The registry and the service never
   know which custodian holds a key.
3. Deploying beyond local surfpool.
4. A definition marketplace.
