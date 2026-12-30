# Intents

Status: draft, working prototype. Owner: Noah Prince. Approvers: to be named.

Template: Foundation "Design Document Template", with SDLC §2, §3.1, §11, §13, and §15. Section 9
lists the gates for production.

## 1. Summary

Intents fix a set of security and convenience problems, in the platform and across Solana.

1. **A transaction proves its message.** A signer reads one message for each transaction, such as
   `transfer 100 <mint> from A to B`. The registry's `execute` builds and runs the instructions of
   that message (4.6).
2. **A protocol ABI change does not break the platform.** The instruction logic is in a builder
   onchain, ideally in the target program (4.2).
3. **Interfaces cover many protocols.** An interface such as `vault.deposit` names inputs, outputs,
   and postconditions. Each protocol ships its own implementation (4.1).
4. **The registry operator is not a kingmaker.** Anyone can publish an implementation. Each
   interface's approve authority keeps the vetted list that UIs show (4.10).
5. **No SDK for each protocol.** One planner builds every implementation from registry data,
   which AI agents can search with no `getProgramAccounts` (4.4, 4.10).
6. **A compromised service cannot return a malicious transaction.** By default, the chain rebuilds
   the instructions and asserts each postcondition (4.6).
7. **One request for any operation.** The caller sends an intent, keeps one `progress` value, and
   follows `next`, for one transaction, several, or a privacy ring (4.19).

**How it works.** An interface declares an operation. An implementation says how one protocol does
it, with one recipe. An intent names both, with inputs. `prepare` returns transactions whose
messages the signer verifies from the transaction and the registry.

## 2. Problem

1. Each platform module builds transactions its own way. Each Earn provider repeats the checks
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
| R9 | A wallet program can run static and program recipes. | 4.7 |
| R10 | Each document has one canonical zero-copy binary form, within fixed limits. | 4.9 |
| R11 | The spec has one version, and a reader refuses any other. A later version adds a gate only when a deployed reader must read the new document. Published documents and messages stay valid within the version. | 4.8 |
| R12 | A registry program holds the documents, their versions, and approvals. | 4.10 |
| R13 | By default, each transaction proves onchain what the implementation builds. | 4.6 |
| R14 | `prepare` returns `{ progress, next }`, with a v1 transaction or the instructions alone. | 4.1, 4.19 |
| R15 | The definitions live in this repository as JSON. A CLI lints and applies them. | 4.13 |
| R16 | A playground explores the registry and plans intents. | 4.14 |
| R17 | The last `progress` continues a request. A request with several intents is several independent intents. | 4.19 |

## 4. Design

### 4.1 Model

The examples are one chain for a PYUSD transfer. "…" shortens addresses and bytes.

**Intent.**

```json
{
  "spec": "intents@1",
  "kind": "intent",
  "interface": "solana.org/token.transfer@^1",
  "implementation": "solana.org/token2022.transfer@^1",
  "inputs": { "from": "7xKX…", "to": "9aBc…", "mint": "2b1kV6…", "amount": "100000000", "memo": null }
}
```

An intent states the operation only. It always pins its implementation, because a public transfer
can promise the recipient's balance and a private one cannot. A plan request's `options` can hold
`"delivery": "builtOnly"`, which plans the built instructions with no registry call, so nothing
onchain checks them. The default is `registry`. No option waives approval (4.10):
the service writes the intent, so a waiver in it would let the service choose to skip the check.

**Plan request.**

```json
{
  "spec": "intents@1",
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
4. `landing` is `inOrder`: the caller sends each transaction after the one before it lands (4.19).

**Amount from an earlier intent.** An amount can read what an earlier intent of the same plan adds. A
swap whose SOL the next intent sends:

```json
"intents": [
  {
    "interface": "solana.org/token.swap@^2",
    "implementation": "chewing.glass/orca.whirlpools.swap.toSol@^2",
    "inputs": { "owner": "7xKX…", "sell": "EPjF…", "buy": "1111…", "amount": "100000000", "minOut": "500000000", "pool": "Czfq…" }
  },
  {
    "interface": "solana.org/token.transfer@^1",
    "implementation": "solana.org/system.token.transfer@^1",
    "inputs": {
      "from": "7xKX…",
      "to": "9aBc…",
      "mint": "1111…",
      "amount": { "from": { "intent": 0, "output": "received" } }
    }
  }
]
```

1. `intent` is the position of an earlier intent. `output` is a measured output of its interface, by
   its declared name.
2. The compiler refuses an unknown name, the same or a later intent, an output that is no increase
   and no field, and a recipe that `execute` does not build. An increase goes to a required `u64`
   that an outflow limits, and the compiler refuses a second read of it. A field goes to any
   required input of exactly its type, and any number of inputs read it. Each refusal names the
   intent and the field.
3. The intent states zero for the input, and `execute` fills in the value that it measures (4.7).
4. The planner simulates the earlier intents and takes what they add as an **estimate**. The estimate
   sizes the quote, the accounts, and the compute budget of the later intent. It enters no signed
   byte and no signed text.
5. The answer gives each estimate next to its reference, so a client can label it as an estimate.
   `POST /v1/vector-wallets/prepare` gives one list for each intent:

```json
"chained": [
  [],
  [
    {
      "input": "amount",
      "from": { "intent": 0, "output": "received" },
      "measurement": "increase",
      "spends": true,
      "estimate": { "amount": "519000000", "mint": "1111…" }
    }
  ]
]
```

   `measurement` is `increase` or `field`. `spends` is set when a postcondition of the later intent
   limits an outflow or a delegation by the input. The `mint` of a field is the mint of its
   `amount` display, or `null` without one. The wallet shows an input that spends as `You spend`
   and any other as `Uses`, with the reference and the estimate.
6. The planner refuses the plan before a signature when the estimate is below a minimum that the
   later intent has for the input. A stake of at least 1 SOL that reads an estimate of 0.89 SOL is
   such a plan.
7. The caller states the later intent's own `minOut`. The wallet quotes it for the `minOut` of the
   earlier intent and not for the estimate, so the smallest accepted swap still satisfies it.
8. A plan that renders can still fail when it runs. The amount can land below a minimum of the later
   intent. The outputs of the later intent can also depend on the amount, and `execute` refuses an
   output that differs from the signed one. The transaction then reverts, and the earlier intent
   with it.

**Interface.**

```json
{
  "spec": "intents@1",
  "kind": "interface",
  "id": "solana.org/token.transfer",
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
holds them: `{ "amount": { "decimals": "{inputs.decimals}" } }` (`solana.org/token.create`,
`chewing.glass/token.launch`). A measured output's display names a mint.

An interface's `display` reads as an active command: a verb, then its inputs, joined by short
words. An example is `Deposit {inputs.amount} {inputs.asset} into {inputs.vault}`. A wallet builds
its typed command line from the display. The leading words are the verb, and the words between
inputs are fillers that the wallet inserts. An input that the wallet fills itself, such as the
signer or a computed bound, leaves the command with the words that introduce it. A display that
does not read this way still signs correctly, but a wallet cannot offer it as a typed command.

**Guarantees.** The spec words each postcondition from its kind and its arguments, so a document
cannot state more than its check covers. A postcondition holds no message of its own. One renderer in
`intents-render` writes each sentence for the planner, the service, the CLI, the bunker, and the
WebAssembly verifier. A sentence states only what the registry's guards check:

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
intents registry by name, and any other program by its label or its address.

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
   program fixes it, such as a bunker's vault or a multisig's vault 0. A read signs nothing, so it
   does not need it. `"affects": false` marks an input that changes no value, such as
   `multisig.propose`'s `lookupTables`. It is input flag `4`, and a minor version can add it. The
   compiler checks this rule (`intents_spec::values::message_coverage`). `publish` checks it again
   against the interface version that the implementation's range starts at, so an approval policy
   never approves a version that breaks it.
3. **Unambiguous message** (`ambiguousTemplate`). Each value ends where a reader can see it end
   (`intents_spec::template::unambiguous`). The text after a value starts with a space or punctuation,
   never with a letter, a digit, `.`, `_`, `/`, `@` or `-`. No value follows another, except a
   nested block. A comma never follows a list, and ` (` never follows an address. Each `[...]`
   segment starts with words that the text after it does not start with. An optional list needs
   its own segment. A nested intent ends the template, outside any optional segment.
   The compiler checks these boundaries for each implementation, and `publish` checks them again.
4. **Round trip** (`notInjective`). The CLI's lint renders 48 sample intents of each
   implementation and reads each value back from the text (`intents_render::parse`). The
   samples hold book labels and strings with separators, quotes and template words, empty values,
   and the bounds of each integer type. Kani proves that an amount of up to 3 digits with up to 4
   decimals, and a string of up to 4 bytes, read back from their printed forms
   (`crates/core/render/src/proofs.rs`).

**Implementation, builder.**

```json
{
  "spec": "intents@1",
  "kind": "implementation",
  "id": "solana.org/token2022.transfer",
  "version": "1.0.0",
  "cluster": "mainnet",
  "implements": "solana.org/token.transfer@^1",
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
5. `"outputs": { "shareMint": "shareMint" }` says that an output is the address of an account. A
   static recipe takes the value from that account. For a program or a remote recipe, the registry
   checks the value that the builder or the endpoint returns. The service then knows the output
   before the build.

**Measured outputs.** An interface can declare `measuredOutputs`: values that the registry or a
client measures after the transaction of an intent lands, such as the shares that a deposit minted.
The implementation gives the measurement of each measured output in `measured`.

```json
"measured": {
  "sharesBurned": {
    "delta": {
      "owner": "{inputs.owner}",
      "mint": "{outputs.shareMint}",
      "direction": "decrease"
    }
  },
  "assetsPaid": {
    "delta": {
      "owner": "{inputs.owner}",
      "mint": "{inputs.asset}"
    }
  }
}
```

1. A measurement is how much the owner's balance of the mint grew, or shrank with `decrease`, from the
   transaction's token balances. The value is an unsigned integer.
2. A balance change reads the whole transaction, so it is absent when the transaction holds other
   intents.
3. No signer sees a measured output. Lint refuses it in a postcondition, an `applies` hint, or a
   plan's message. A later intent that reads the output prints its name and no value (4.7). An
   output without a value is absent with a reason (`unbound`, `noBalance`, `opposite`, `shared`,
   `noAccountData`), never zero.
4. A `field` measurement is the unsigned integer at `offset` of an account of the recipe after
   the step: `{ "field": { "account": "{accounts.obligation}", "owner": "<program>", "offset":
   "1208" } }`. The account's owner must be `owner`. The type of the measured output gives the
   width, from `u8` to `u128`. A program file can name the field by its IDL path, as a `read` does.
   `publish` refuses a field in a recipe that the registry does not build again, because the
   endpoint of a remote recipe would choose what the field holds. Transaction metadata holds no
   account data, so a field is absent with `noAccountData` after the transaction lands. A later
   step reads a field in `execute` (4.7).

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

`steps` gives the request's one step and its state: `done`, `current`, or `pending`. A `sign` whose `then`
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
    "message": "solana.org/token2022.transfer@1.0.0\n\ntransfer 100 2b1kV6… from 7xKX… to 9aBc…\n\nRent: up to 0.00203928 SOL from KoRa…\n\nFee: 0.000015 SOL from KoRa…\nNetwork: Mainnet",
    "intents": [{ "display": "Send 100 PYUSD to 9aBc…", "versions": { "interface": "…", "implementation": "…" }, "digests": { "…": "…" }, "builder": { "program": "2gMF…" }, "verify": 0, "span": { "start": 0, "end": 1 } }],
    "signers": [{ "address": "KoRa…", "role": "payer:fee" }, { "address": "7xKX…", "role": "input:from" }],
    "priorityFeeLamports": "5000",
    "instructions": [{ "programAddress": "…", "accounts": [{ "address": "…", "role": 1 }], "data": "…" }],
    "computeBudget": { "unitLimit": "61000", "loadedAccountsDataSizeLimit": "131072", "heapSize": "32768", "largerHeap": false },
    "transaction": { "version": 1, "messageBytes": "gQIA…", "lastValidBlockHeight": "289104452", "presigned": [] },
    "simulation": { "unitsConsumed": "62646", "unitsByInstruction": ["28851", "…"] }
  }]
}
```

1. `message` is what the signer reads and the transaction proves. Blank lines separate sections.
   The first line names the implementation and exact version, without a field prefix.
   Each implementation belongs to one interface, so the text omits the interface.
   The registry takes only the interface version that the implementation's range resolves to
   under the head, so the implementation line also fixes the interface version.
   The line is the implementation's id text. `publish` checks that it is the publishing organization's
   name, the document's name and its version, so a text reads no organization account. The outcome
   follows the implementation line.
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
   line, and no field of the transaction that the signer sends. Two implementations can render one outcome, so the id line tells them apart.

   Template text and input values cannot contain line breaks. Only the canonical renderer adds them.
2. `execute` enforces the expiry of its transaction.
   The planner reads Clock and adds `validForSeconds`, which defaults to 60.
   A Bunker text defaults to 120, within its scope's window.
   Ordinary transaction messages omit a separate text authorization window.
   Bunker messages name their end, `Valid: until <time> UTC`, because the owner signs reusable text.
   The date shows only when the window crosses a day. The start is 30 seconds before Clock, so the
   text omits it. The registry still refuses a text before its start.
   A fully checked intent states no `Checked:` line. A weaker check, such as guarantees only or a
   remote builder, states one. A nested intent always states one, because its instructions run in a
   later transaction, and only a stored `execute` runs its checks there. `Checked: none` says that
   nothing checks them. The signer is an address like any other: the text prints its
   address, or the label of its own book when the book has one.
3. An id, `organization/name@version`, names one document (4.10, rule 6), so the message holds no
   digest and no guarantees.
4. A registry check returns the registry part of a Vector text as its return data, which holds 1,024
   bytes (`MAX_CHECKED_TEXT_LEN`). So `prepare` refuses a longer registry part, and the registry
   refuses one with `TextTooLong`. The network and nonce lines add at most 70 bytes, so the whole
   text stays under the 1,212 bytes of an off-chain message that a Ledger signs. A v0 message of
   format 0 or 1 holds at most 1,232 bytes with its preamble, so the longest text fits with one or
   two signers. Long implementation IDs and outcome text count toward the limit. A keypair signs the
   transaction, not the text, so its message has no limit.
5. `instructions` is the `EarnVaultInstruction` shape: base58 addresses, numeric `AccountRole`
   values, and base64 data. `transaction.messageBytes` is Solana's wire form.
6. `verify` is the position of the `execute` that holds the intent's step, and `span` covers that
   instruction. A built-only plan has no `verify`, and `span` covers the built instructions (4.6).
7. `prepare` compiles a v1 transaction (SIMD-0385), with the compute unit limit and the loaded data
   size from the simulation. A provider's transaction keeps its own version.
   Each simulation runs in the default heap frame of 32 KiB. A transaction in that frame requests
   no heap, and `heapSize` states 32768. When a simulation runs out of heap, the planner runs it
   again in 64, 128, then 256 KiB, and the plan requests the first frame in which every simulation
   ran. `largerHeap` is then true. A run out of heap is a `ProgramFailedToComplete` with an access
   past the frame in the heap region, or with truncated logs.
8. A `digest` step holds `digest` in place of `transaction`, and a `message` step holds neither.
   `land` is `inOrder`, or `bundle` with `tipLamports`.

### 4.2 Recipes and the builder ABI

| Kind | Form | Use |
| :-- | :-- | :-- |
| `program` | A builder instruction, simulated | The preferred kind |
| `static` | Accounts and instructions as data | A program with no builder, for an operation unlikely to change |
| `remote` | An HTTP endpoint (4.16) | Offchain search, such as a swap route, or a provider that must sign |
| `shielded` | The statement of a spend in a named privacy protocol (4.17) | A private transfer |
| `read` | Each output computed from the bytes of accounts (4.20) | A point read, such as a token balance |

The intents builders and static implementations stand in until a protocol ships its own builder,
and the registry operator then deprecates them (4.10).

**Selection.** A UI picks the implementation for an intent with `applies`: at most 4 hints, which
all must hold. An owner hint names an input or an account of the recipe, such as
`{accounts.positionAccount}`, a PDA of the input. `prepare` and `execute` enforce each hint.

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
string is a literal, and `{{` and `}}` are literal braces. A template holds no literal brace.

**Optional segments.** In a template, `[` and `]` enclose a segment that prints only when a value
that it names is present, such as `[; memo {inputs.memo}]`. A segment holds at least one reference
and no other segment. A template holds no literal bracket. Put a value in a segment only when its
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

**Builder instruction.** The ABI is the `no_std` crate `intents-spec`. `intents-builder`,
over pinocchio, writes the results. The intents builders use Anchor v2, which reads arguments as
borsh.

1. Accounts: the implementation's accounts, then those of earlier `MoreAccounts` rounds, then
   each account that signs the intent (a present signer input or the rent payer), once. The first
   byte of `{builder.bumps}` counts the signing accounts. The library gives each entry of a signing
   address the signer role. `execute` runs each call with the roles of the build. A builder reads the
   earlier accounts with `Build::earlier_accounts`, never by position in the remaining accounts.
   `MoreAccounts` is only for data that the static language cannot read, such as a TLV extension.
2. Every account is readonly, and none is a payer. A built instruction names the rent payer with
   `PAYER_RENT_PLACEHOLDER`, at any account. No instruction names the fee payer. The last
   account is the scratch account in staged mode and the rent payer in executed mode, and the result
   names the placeholder by that position.
3. Data: the implementation's segments. `{builder.bumps}` passes the stated bytes as a borsh `Vec<u8>`:
   the count of the signing accounts, then the choices that the builder recorded with `stated`.

| Mode | When | Result |
| :-- | :-- | :-- |
| Staged | Stack height 1: only a simulation sends it | The full result in a scratch account, with a `ResultPointerV1` in return data |
| Executed | Under CPI from the registry | A `BuiltV1` in return data, or in the result account that the implementation declares, with a `ResultPointerV1` in return data |

The simulation first creates the scratch account, 10,240 bytes that the builder owns, with no
rent. The scratch account signs the builder call. A builder signs for its own PDA only inside a CPI,
so no caller can aim the result at another account of the builder.

**Builder library.** One handler serves both modes:

```rust
pub fn build_transfer_v1(ctx: &mut Context<BuildTransferV1>, amount: u64, memo: Option<String>, bumps: &[u8]) -> Result<()> {
    let mut build = Build::from_context(ctx, bumps)?;
    let Some(hook_accounts) = build.require_accounts(&hook_addresses)? else {
        return Ok(build.finish()?);
    };
    let destination = build.create_associated_token_account_idempotent(to, mint, &TOKEN_2022)?;
    build.transfer_checked(&TransferChecked { destination: &destination, /* … */ })?;
    Ok(build.finish()?)
}
```

1. `require_accounts` returns `None` when the caller did not pass the accounts, and `finish` then
   writes `MoreAccounts`. In executed mode a missing account is an error.
2. `refuse(code, message)` writes `Refused` in staged mode and fails in executed mode.
   `refuse_running_first` also names an action that the person runs first, such as a stake pool's
   epoch update before a deposit. The planner returns it as `RunFirst`, and a wallet offers it.
3. `program_address` and `associated_token_address` search for the canonical bump in both modes.
4. `stated(chosen)` records a choice that the build makes from live state, and returns the planner's
   bytes in executed mode, so the executed build makes the same choice. A missing or left-over byte
   fails the builder.
   The planner states the bytes, so a builder checks them against live state and uses them only for
   a choice that another program checks. The Orca builder states the tick array that holds the price
   when the plan is made. It names five arrays around it, and refuses once the price is more than one
   array away (`priceLeftTickWindow`). Whirlpool checks that each array is the pool's.
5. The library's creates (`create_account_funded_by_payer`, `allocate_with_seed_funded_by_payer`, and
   the ATA creates) name the rent payer. A builder names it in another program's instruction with
   `Meta::rent_payer()`, at any account. The guards measure the rent payer (4.5, rule 5), so its
   place needs no declaration. A System create funds the rent-exempt minimum of its space, from the
   rent sysvar.
6. `account::is_uninitialized` tells whether a program created an account. `token::token_slot` reads a
   token account as `Uninitialized`, `Initialized`, or `Foreign`. An account that the System program
   owns with no data is `Uninitialized`, whatever its lamports: anyone can send lamports to an
   address, and an ATA, Anchor, or steel create allocates and assigns over them. A builder never asks
   an account's lamports whether it exists. A System create still refuses an address that holds
   lamports.
7. Code that more than one builder needs is in the library, each part behind a feature, so the
   other builders build to the same bytes. `stated` builds an intent that a builder takes as input
   (`stated-intent`). `token2022` builds Token-2022 transfers and resolves their hooks
   (`token2022`). `refusal::common` holds the refusal codes that several builders return.

**Result layout.** Every type is alignment-1 pod, read in place.

```rust
pub const RESULT_READY: u8 = 1;
pub const RESULT_MORE_ACCOUNTS: u8 = 2;
pub const RESULT_REFUSED: u8 = 3;
pub const PAYER_RENT_PLACEHOLDER: [u8; 32] = *b"intents/payer/rent\0\0\0\0\0\0\0\0\0\0\0\0\0\0";

#[repr(C)] pub struct ResultPointerV1 { pub kind: u8, pub account_index: u8, pub offset: PodU32, pub len: PodU32 }
#[repr(C)] pub struct ReadyHeaderV1 { pub num_instructions: u8, pub num_signers: u8, pub outputs_len: PodU16, pub num_stated: u8 }
#[repr(C)] pub struct InstructionHeaderV1 { pub program: [u8; 32], pub num_accounts: u8, pub data_len: PodU16 }
#[repr(C)] pub struct AccountMetaV1 { pub address: [u8; 32], pub role: u8 }
#[repr(C)] pub struct BuiltHeaderV1 { pub kind: u8, pub outputs_len: PodU16, pub stated_len: PodU16, pub inline_count: u8 }
```

| Result | Bytes |
| :-- | :-- |
| `Ready` | Header, the outputs in borsh, 32 bytes for each signer, the stated bytes, then the instruction section: for each instruction, its header, its `AccountMetaV1` entries, and its data |
| `MoreAccounts` | A count, then 32 bytes for each address. At most 4 rounds and 64 accounts. |
| `Refused` | Code length, message length, the code, and the message. A run-first action can follow: `RunFirstHeaderV1`, the interface id, then for each input a `RunFirstInputV1`, its name, and 32 bytes of an address or 8 bytes of a `u64` |

Return data holds 1,024 bytes. A builder whose `BuiltV1` can be longer needs a result account. A changed
call is a new instruction, such as `build_deposit_v2`.

### 4.3 Trust

| Recipe | Trusted as |
| :-- | :-- |
| Static | Data in the registry |
| Program | Code, with its upgrade authority |
| Remote | An operator (4.16) |
| Shielded | The spender's client, which builds and proves the spend, within the pool and the assertions (4.17) |
| Read | As its kind (4.20) |

The postconditions and the payer rules (4.5) bound the instructions of every recipe. Outputs and
refusals trust the recipe, except an output that the implementation binds to an account. The
planner and `execute` refuse a build that returns another address for it. The message comes
from the implementation, and the display from the interface.

**No pins.** Trust in an implementation includes its builder's upgrade authority, and a pin would
stop `prepare` at each upgrade. A customer that requires fixed code accepts only builders with no
upgrade authority. The plan records each builder.

### 4.4 Simulation and RPC

The planner runs `prepare` with no IO, and returns each fetch, simulation, and remote call for its
caller to answer. The client answers over RPC. The service answers from an account cache, and
simulates in LiteSVM over it, or with `simulateTransaction` under `--simulate-on-rpc`. LiteSVM runs
every feature, so a feature that the cluster has not activated can change a result.

**Plans.** The planner plans each intent of a request in order, as one segment. Each simulation runs the earlier segments first. A segment simulates with a
placeholder rent cap, and the planner then writes the measured cap, the only byte that differs from
the landed transaction. The last simulation sets the budget.

**Chained inputs.** The planner reads the balance increase of the earlier segment from its simulation
and plans the later segment at that estimate (4.1). It writes zero in that input of the `execute`
that the caller signs.

**Projected state.** A ring spend can run in one program instruction with the intents after it. Its
proof binds them, so it cannot run first in a simulation (4.17). The planner then starts each
simulation from the state that the spend's public legs leave: each withdrawal adds its amount to the
leg account's token account or lamports, and each deposit subtracts it. The planner derives nothing
from the intents that follow. Only the service's simulator can set that state. The program
that runs the intents checks each one against the real state, so a wrong projection fails the
transaction.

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

| Operation | `getMultipleAccounts` | Simulations |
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
| History | An event search reads 2 pages and 20 transactions. A search for a stored `execute` reads 2 pages. |
| Remote answers | 2 MiB (4.16). |
| Private bunker (4.17) | 2 chain reads at once, each at most 10 pages and 200 new transactions of a history that the service keeps, and 4 circuit files streamed at once. |

### 4.5 Signers, payers, and verification

| Signer | Declared in |
| :-- | :-- |
| `input:<name>` | An interface input with `"signer": true` |
| `payer:fee`, `payer:rent` | The plan request |
| `provider` | A provider's signed transaction (4.16) |

The service holds no key, so it signs for no role. A program that signs for its PDA by seeds, such
as a bunker or a Squads vault, refuses a `provider` signer. A new account that signs is always a signer
input that the interface declares `new`, also when a builder creates it.

`verify` simulates the final transaction and checks:

1. Each postcondition of the interface and the implementation.
2. `noOtherOutflows`: no balance of a signer input goes down except as a postcondition allows. A
   key's SOL includes the SOL of each account whose lamports only that key can move (rule 3).
3. No owner, delegate, or close authority of a signer input's token accounts changes, with no
   postcondition needed. `delegates` and `noDelegate` (4.15) are the only exceptions. No
   authority of a mint, a Token-2022 mint extension, a stake account, a nonce account, a
   program's data account, a buffer, a lookup table, a vote account, or an account kind that the
   implementation declares changes either. The span cannot use a signer input's authority to create a token account that escapes
   it, or to mint past the stated inflows (**New accounts and mints**).
4. The fee payer loses at most the fee, a bundle's tip, the rent cap, and the SOL that an outflow
   postcondition lets it send.
5. A payer that is no signer input has the guards of a signer input under `noOtherOutflows`. No
   token balance of its accounts goes down. It keeps each authority that rule 3 keeps, and a mint
   that it controls grows by at most the stated inflows. When it signs in the span, it keeps the
   System program as its owner and keeps its data length. Its SOL goes down by at most the rent cap
   when it pays the rent, and by nothing in the span when it pays only the fee. No instruction names
   a fee payer that is neither a signer input nor the rent payer.

Rules 4 and 5 and `invokesOnly` replace Kora's sponsorship checks and Earn's `sponsoredPrograms`.
An implementation's cluster replaces `assertPlanTargetsCluster`.

**Payers.** A payer can stand at any account of an instruction. The guards measure each payer that
is no signer input, so a builder or an endpoint declares nothing about where the payer stands. The
planner counts as rent every lamport that lands in an account that an instruction naming the rent
payer creates or grows, and the top-up of a result account. The rent cap that the signer reads
bounds that sum onchain. Whirlpool funds a position of 216 bytes as an account of 440 bytes, and the
cap holds those lamports too. An account that another instruction creates credits no payer.

**Account kinds.** An implementation declares the accounts of other programs that hold authorities
in `accountKinds`:

```json
"accountKinds": [{ "name": "Squads multisig", "owner": "SQDS4ep65T869zMMBKyuUq6aD6EgTu8psMjkvj52pCf",
                   "discriminator": "e07479ba44a14fec", "authorities": [{ "offset": "40" }] }]
```

A kind matches an account of `owner` whose data starts with `discriminator`, and is `dataLength`
bytes long when the kind states it. Each authority is a 32-byte key at `offset`. A `tag` in hex
sits before the key, and the key is set only when the tag is there. Rule 3 keeps the tag and the key
of each authority that names a signer input, and rule 5 keeps each one that names a payer.

**Threats.** A payer that is no signer input lends its signature to the programs of the step. The
guards bound the balances of its accounts and the authorities that rule 3 reads. A use of the
signature that moves none of those balances and changes none of those authorities has only two
bounds: the approval of the implementation and `invokesOnly`. So such a payer must hold only SOL,
and it must not be an authority of an account. A direct op (4.7) runs no guards, so its rent payer
has only the bounds of the build that the registry compares. That payer signs the transaction
itself. A missing or wrong kind loses only defense in depth.
`execute` still builds the recipe itself, which is the primary check, and the other postconditions
still hold.

**Bunker texts.** A bunker text holds no hash that its owner cannot review, so the text alone names
one operation:

1. A string or a label that is not a plain token prints in quotes (**Rendering**). The compiler
   refuses a message whose values can run together, and one that leaves out an input that can change
   the transaction. The lint reads sample texts of each implementation back (4.1, rules 2 to 4).
2. The fee payer and the rent payer show when they are not the signer (4.1, note 1).
3. The interface version follows from the implementation line, the interface's head, and the
   interface versions that are not removed (4.10).
4. A builder value that shapes the instructions is rebuilt from the chain, or the text prints it,
   such as a Whirlpool deposit's plan price. The text prints that price in token B for one whole
   token A, rounded down to a base unit. The builder computes it from the price that sets the
   execution bounds, and refuses a price that rounds to zero.
5. The relay fee is one SOL transfer from the vault to the fee payer that the text names.
6. The order of the accounts changes nothing that the registry compares.

**CLI signing assurance.** A provider simulation can become stale before settlement.
The signer supplies the original request independently of the plan and opts into simulation-only signing with a local flag.
The RPC can fail or provide false simulation results. A failed simulation blocks signing. A false result can conceal the provider's proposed effects.
An address book can appear only for the reviewer selected locally from the transaction's signers.

**New accounts that sign.** Some operations create an account whose address must sign, such as
Pump.fun's `create_v2` mint and Metaplex Core's `CreateV2` asset. The interface names the account as
a signer input with `"new": true` (4.21), such as `token.launch`'s `mint`. Only that declaration makes
a signer input a new account. A balance does not, because a sponsored wallet, or a wallet that an
earlier step emptied, also holds no lamports. Every other signer input is an authority. Under a wallet
whose PDA signs by seeds, the PDA is the only authority:

1. The planner records each signer input of the interface, by name, with what the interface declares
   it to be. It refuses a declared new account that holds data, that another program owns, or that
   is a payer. Anyone can send lamports to an address that a proposal publishes, so lamports do not
   count, and each create of a new account funds, allocates and assigns it. `CheckCall` marks exactly the declared
   new accounts as signers of the outer call, never the PDA, and never from the built instructions'
   flags. It refuses an authority other than the PDA.
2. A bunker's caller generates the key, puts its address in the input, and co-signs the final
   transaction. The signed step lists `signers`: the fee payer as `payer:fee`, and each new account as
   `input:<name>`. The list is information only. A client signs only with keys that it generated for
   the request, for signers that the message requires, and only a transaction with the reviewed
   commitment and the owner's signature (`approveVectorRelay`, `sign_new_accounts`).
   `VectorCall::from_plan` lists these keys in `new_signers`, and refuses a new signer that does not
   sign the `Passthrough`.
3. A relay signs only as the fee payer. The service does not submit a relayed text with a new
   signer. It answers `coSigners` and the message, and the caller signs as the new key and sends it
   to `POST /v1/vector-wallets/relay` with `signatures`. The gateway checks each signature before
   Kora signs (4.7).
4. A Squads proposal names Squads' ephemeral signers (4.7.1).
5. Onchain, `execute` lets a key sign a built instruction only when it is a signer input or a payer. A
   payer that is no signer input has the guards of rule 5 (4.5), and its SOL goes down by at most the
   rent cap (F33). A declared new
   account has no lamports and no data when its step runs, and System owns it. It is not the declared
   principal, not a payer, and not a second signer input of the step (`NotNewAccount`). It has no
   scope, and no guard keeps it a System account. Every other signer input has both.

A malicious service can name another address as a new account. The owner's text shows the address,
and the client's key cannot sign for it. A key that the client generated signs only a transaction
that runs the owner's approved text, and nothing else. So the service cannot use the key to create
the account for someone else.

**Authority over SOL.** A key can move the lamports of an account that it can withdraw, close or
lock: a nonce account's authority, a stake account's withdrawer and its lockup custodian, a token
account's owner, its close authority and the delegate of a wrapped SOL account, a program's data
account's or a buffer's upgrade authority, a lookup table's authority, a vote account's withdrawer,
and a mint's authority and its Token-2022 close authority. A declared kind does not say which of its
keys can, so each of its set keys counts. An account is in a key's SOL only when that key is every
key that can move its lamports. Otherwise another key could take SOL that the span moves there,
after the span. An outflow bound,
`noOtherOutflows` and a payer's bound limit the change of the key's lamports and the SOL of those
guarded accounts together, less the amount of a native token account, which the token guards
bound. So the span cannot move a signer's SOL out through a nonce withdrawal, a stake withdrawal,
or a close to another key. An inflow bound limits the key's own lamports, because SOL that moves
between its own accounts arrives nowhere. A token account that a `closes` names is in no sum: its
own guard requires no lamports, and its owner's bound rises by them.

**New accounts and mints.** The guards come from the accounts that the span can write, not from
what the instructions claim to do:

1. A guarded account that holds nothing before the span can end as a token account: one with no
   lamports, a System account with no data, or a blank token account. If it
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

**Assertions.** The registry checks the postconditions onchain. `intents-guards` builds the
guards and evaluates them, so the planner and `execute` share one evaluator.

1. The guarded accounts are those that a built instruction names writable. `execute` gives each
   call the roles of its build. The runtime refuses a change to an account that a call names
   readonly or does not name, also in a nested call. So a step writes no other account, and the fee
   payer is guarded only where an instruction names it writable.
2. `execute` builds the guards of a step before the step's calls and keeps them in memory. Each
   guard holds its value before the span:
   a lamport floor of one account or of a key's SOL, a token amount floor, a supply ceiling, the
   rules of a new account, or the bytes of a field that must keep its value. The fields are a
   token account's owner, delegate, and close authority, the authority fields of a mint and its
   Token-2022 extensions, a stake account, a nonce account, a program's data account, a buffer, a
   lookup table, or a vote account whose authority is a signer input, and the tag and key of a
   declared authority that a signer input holds, at any offset (rule 3).
3. `execute` evaluates the guards of a step right after the step's calls. It fails unless each value
   moved within its bound. A new ATA holds at least its
   inflow, its owner, and no delegate or close authority. A System account that signs
   in the span keeps its owner and its data length at any balance, so the span cannot assign it to
   another program or allocate it with the key's signature. A declared new account has no such guard.
4. The rent cap is every lamport that lands in an account that an instruction naming the rent payer
   creates or grows in the simulation, and no more than the rent payer loses in the simulation, less
   its fee. Another signer, such as an
   owner that a program charges, can fund a new account. The cap is the step's `rent_cap` in
   the data of `execute` and in the message.
5. A built-only plan has no guards, so its postconditions hold only in the simulation.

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
5. The registry and the planner read any token account that the span closed (no lamports, or
   no data) as a zero balance, for every token guard. A closed account meets an outflow bound when
   ending at zero does, and never meets an inflow above zero. Its authority guards do not apply,
   because the account has no fields left.

`execute` reads a `read` segment, such as the balance at byte 64 that `token.close` burns, when the
transaction runs. So the instruction carries the balance of that time. A built-only transaction
carries the planned amount, so it burns or sends that amount or fails.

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

A book and a list are the registry's `LabelsV2` account, at `"labels"`, the owner, and the SHA-256 of
the name. A user's book has the empty name. A book holds each address once and each label once, in
any case, so `BNKR` and `bnkr` are one label. The entries are sorted by address, so a reader finds an
address by binary search. A list of the earlier `LabelsV1` kept them unsorted, so it has another
discriminator and does not load. A list holds at most `MAX_LABELS` (4,096) entries, and an add past them
fails with `LabelBookFull`. An add checks every label for one that it takes: at 4,096 entries an
add costs about 145,000 CU, and a remove about 5,000 CU. The wallet refuses such an add before the
owner signs it. A label is at most 30 printable ASCII characters
without `|`, `{`, or `}`, so it is shorter than any address. A kind is lowercase letters, digits, and
`.`.

**A book label stands alone.** A label of the signer's book prints in place of its address, such as
`transfer 1 BNKR from "my vault" to solflare-main`. Any other label prints beside its address. Three
rules make a book label name exactly one address:

1. Labels come only from the book of the signer who reads the text. The registry's text checks
   accept only the own book of the call's principal. A Vector verifier accepts only its vault's book.
   The CLI refuses a transaction that names a book other than the own book of the reviewer that it
   selects from the signers.
2. A book holds each label once, in any case. The registry refuses an add of a label that another
   address holds. The add is the only write of a label, so no reader checks the book again.
3. `check_label_for_address` refuses a reserved label: `none`, `your vault`, `SOL` for any mint
   other than native SOL, and an own label for any address other than the book's owner. An own
   label is `Vault <n>` or `my vault`. A label is shorter than an address, so it cannot read as one.

**`my vault` names the signer.** The registry's writes, its builder and the CLI's lint refuse `my
vault`, in any case, for any address other than the owner of the book or list. The renderer prints
such an entry of an older book as its address, and never prints an implementation's `my vault`. So
`my vault` in a signed text names the signer: for a bunker, its vault.

**Own labels.** A bundle's text prints the principal as `my vault` and the principal's own scope as
`my scope`, when the book holds no label for them. The own scope is the scope at `own_scope_seeds`
of the principal under the registry. These names need no book entry, no write and no rent, and they
cannot go stale. Each one stands alone, as a book label does. The registry builds them from the
`OwnScope` witness (`OwnAccounts::of_own_scope`), which takes only a scope of kind `Own`, so it
derives no address again. A client derives the scope from the principal (`OwnAccounts::of`). An
offchain review prints the own labels only when the reviewer holds the principal (`Reviewer`).

A plan request names the account that the person signs as in `reviewer`. The planner prints the
own labels only when the principal is that account, and a request with no `reviewer` plans with
none. A Vector wallet names its system wallet, because the registry prints its own labels. Each
verifier takes the reviewer from the signer's own software: the CLI's `--reviewer`, the
`reviewer` of `verifyMessage`, the local request of a registry review, the wallet whose history it
is. A verifier with no reviewer prints no own label, so it reads the text of a request with no
`reviewer`. The service reads `reviewer` from the request, so it is untrusted input there. It only
selects which text the planner renders. The signer's verifier renders the text again with its own
reviewer and refuses another text. `check_label` refuses `my scope` for every address, so no new book entry
imitates it. An older book can hold one. The registry treats `my scope`, and an own label of an
address other than the owner, as no label (`imitates_own_label`), so both sides print that address
and the owner can remove the entry. The compare costs about 40 CU for each book label that a text
prints. A scope that is not the principal's own, such as a followed scope or a scope that the principal
is the authority of, prints its book label or its address. A text with no principal has no own
labels.

A message refuses a string input that reads as an own label (`reads_as_own_label`: `my vault`,
`Vault <n>` or `my scope`, in any case), such as a memo or a new label, with `OwnLabelText`. It
would print the same bytes as an own label. So no text adds an own label to a book. A text names the
signer's own accounts without one. The compare costs a few CU for each printed string input.

So an attacker can make a text name the attacker's address by a trusted label only with a
`labels.add` that the signer signed. That text prints each address that the book does not hold in
full. An implementation's name prints beside its address, so it never reads as a book label. A
relabel after a signature cannot move the signature to another address: the registry renders the text
with the book as it is when the text runs, and a transaction signature commits to its instructions.

`solana.org/labels.add` writes a book. Its inputs are the owner and three arrays of one length: the
addresses, the labels, and the kinds. Its message prints each address that the book does not hold in
full: `label EPjF…Dt1v (in full), … as "USDC", …`. Copying a list into a book is a snapshot, so the
list's later edits never reach the book.

A plan request names the signer's book in `labels`. Without one, the planner names the declared
principal's own book when the principal's scope limits an input to it. The planner decides the book
once for the plan. The `execute` names it, and the planned text renders with it. A signer's verifier
and the history read the book from the `execute`, so no text renders with another book than the one
that the registry prints. The planner and a signer's verifier render with every entry of the book,
and an entry whose address the text never prints changes nothing. Every
step of a flow renders with the book as it is before the first step, because `check_render_v1`
checks the text before any step runs. `check_render_v1` and `check_direct_v1` take the book and look
up each printed address in it by binary search, so they render the same text. A call that names
the book prints its labels, also when it names the book only for an `in label book` limit. The book
costs its address twice, as an account and in the data. A label of 4 characters in place of an
address saves about 40 bytes of the text.

### 4.6 Verification in the transaction

Each intent is one step of the registry's `execute`. The registry builds the instructions of the
step, runs them by CPI, and checks the postconditions. No other instruction of the transaction can
change what a step runs.

- Fixed accounts: the fee payer, the rent payer, and the System program. The remaining accounts hold
  each address once. The `accounts` of a step are positions in them: the two indexes, the two
  versions, the implementation's accounts, a builder's extra accounts, and the program data accounts
  of a pinned builder.
- Step: the intent, the outputs, the bytes stated to the builder, the rent cap, the positions,
  and the supplied instructions of a remote or shielded recipe.
- Call: the steps, the expiry and the start of the window, the principal, the relay fee, the guard
  accounts, and the label book. Only `check_render_v1` and `check_direct_v1` read the start of the
  window and print the labels of the book (4.7).

`execute` refuses a call after the expiry. For each step, in order, it checks:

1. The registry owns both indexes and both version accounts, and they name the intent's documents.
   The version is approved, and neither definition is paused. The `applies` hints hold.
2. Each account of the implementation resolves to the account at its place.
3. Static recipe: it builds the instructions from the document.
4. Program recipe: it calls the builder in executed mode with the rent payer, and takes the
   instructions that the builder returns. Each output that the implementation binds must be the
   address of its account.
5. Remote or shielded recipe: it takes the instructions that the step supplies. No other recipe can
   supply instructions.
6. The outputs equal the outputs that the step states.
7. An instruction calls only a program that every `invokesOnly` of the implementation lists. A
   static or program recipe with no `invokesOnly` calls only a program of its address table, System,
   Token, Token-2022, or the associated token account program. A remote or shielded recipe must state
   `invokesOnly` (4.16). Only a trusted build emits an administration
   instruction of the registry (4.10), and no build emits one that checks or runs intents. No
   instruction names the PDA that signs for a guard hook or the builder's result account.
8. A signer of an instruction is a signer input that signs the transaction, or a payer. A payer that
   is no signer input has the guards of rule 5 (4.5). No instruction names a fee payer that is
   neither a signer input nor the rent payer (`FeePayerNamed`). No other signer of the transaction
   signs an instruction, because no guard keeps its accounts.

It then reads the guarded accounts, runs the instructions, and evaluates the guards (4.5). The guards
of a step stay in memory. A step reads the accounts as the step before it left them.

A principal is the wallet that the call acts for. When its scope is enforced, each step must be in
scope, and the scope's guards run before the first step and after the last step (4.7.5). The relay fee
is a transfer from the principal to the fee payer after those hooks.

A state change between `prepare` and landing can fail the transaction.

**Bumps.** Only the canonical bump is supported, and no plan states one. The registry searches for
the bump of each PDA and ATA, with one SHA-256 and one curve check for each bump that it tries, about
two on average. Both are syscalls that cost far less than the 1,500 compute units of the runtime's
address syscall.

**Signer.** A signer renders the message from the transaction and the
registry, never from the service. The planner's `verify_transaction` does it with no IO,
`Client::verify_message` over RPC for any transaction version, and `@intents/verifier` in
WebAssembly against the signer's own RPC. A legacy or v0 fee is the unit price times the limit,
rounded up. Each instruction outside `execute` shows as unverified.

**Limits.**

1. A built-only plan (`"delivery": "builtOnly"`) has no `execute` and no guards. The signer trusts the
   service for the instructions, and the postconditions hold only in the simulation.
2. Outputs trust the builder.

### 4.7 Onchain execution

A multisig wallet with a PDA vault can run static and program recipes. Its signers
approve the message once, in place of a transaction. The multisig stores one `execute` (4.7.1).
`execute` builds the instructions, runs them with the vault's signature, and checks the postconditions. A compromised intents service can then propose,
and cannot move more than the postconditions allow. clear-msig
(`github.com/ChewingGlass/clear-msig`) is prior art.

A proposal cannot store an intent with a remote recipe. A builder upgrade between approval and
execution changes what runs, within the postconditions. The wallet must not enable CPI Guard,
because a PDA signs only by CPI.

**Checks for a verifier.** A program that authorizes text calls one of two registry instructions by CPI.
Each one renders the text, returns it as its return data, and checks the scope and the age of the
text. Neither one writes an account or checks a signature. The verifier reads the return data of the
registry and checks the owner's signature over that text, so the transaction holds no text.

| Instruction | The calls that the text covers | Checks |
| :-- | :-- | :-- |
| `check_render_v1` | One `execute` | The documents, the signer inputs, the scope and the text. Under `TextChecks::Everything` it also checks the accounts and the builds. Under `WithItsExecute` the caller runs that `execute` in the same transaction, and the `execute` checks them. `execute` checks the postconditions when it runs. |
| `check_direct_v1` | The calls of a direct op, which run outside `execute` | Builds the instructions and compares each one with the call at its place: program, data, accounts and roles |

The calls of a direct op enter a program that an `execute` would have on the stack, such as Vector or
Squads. The runtime refuses such a call, so a direct op runs outside `execute`. It has a static recipe or a
pinned builder, and no guard hook runs. When the builder outputs a stored `execute`, the check binds
the stated intent to it and applies the principal's scope to it. A guarded scope refuses a direct op
that writes an account that the principal or the authority controls. It also refuses the relay fee of a
direct op, because the fee moves the authority's SOL and no hook counts it. The owner's own payer then
pays the network fee, and `prepare` says so. A role can differ from the build
only at the authority, which can gain a flag and never drops one.

**Bunker.** A bunker is a Vector account whose owner signs text in place of transactions. A
browser wallet shows the text as it signs. Blueshift's Vector program
(`github.com/blueshift-gg/vector`) holds the account. A text verifier checks the owner's signature
over the text that the registry renders. The plan, the measurements, the threat tables and the
devnet records are in [Text verifiers on Vector](research/vector-text-verifiers.md).

| Component | Owner | Does |
| :-- | :-- | :-- |
| Vector | Blueshift | The account, its main nonce and nonce accounts, `Migrate`, `Passthrough` |
| `text-ed25519`, `text-mldsa44` | Intents | One Anchor v2 program for each signature scheme: `Verify`, `Expand` and the pause. Each reads its accounts, calls the registry and checks its scheme's signature. `text-mldsa44` also holds the signature buffer. |
| `intents-vector-text` | Intents | The parsing and the text that both verifiers share: the transaction shape, the calls of the `Passthrough`, the network and nonce lines, and the cancel text. It reads bytes and calls no program. |
| Registry | Intents | Builds and runs intents, renders and compares the text, holds the scopes and calls a scope's guard (4.7.2) |
| `scope-guard` | Intents | Delay, cooldown and circuit breaker of a scope (4.7.5) |

The registry holds no Vector code.

**Identity.** A verifier's identity is `key || scope || index`. The scope is 33 bytes: tag 0 is
`Own` with 32 zero bytes, and tag 1 is `Shared(address)` with a nonzero registry scope address. The
index is a little-endian `u16`. The parser refuses every other form. One key opens separate wallets
at distinct indexes of one scope. The first identity and verifier fix the Vector address. `Migrate`
writes a new key, scope, index or verifier at the same address, if the current scope permits it.

The system PDA of the Vector address is the vault, also called the system wallet. It holds the
funds, signs `execute`, owns the label book and pays rent. A direct op of `Migrate`, `Withdraw`,
`Close` or `CloseNonce` signs as the Vector address. Each `Passthrough` has one signing address, and
one that mixes the two fails. A flow is one `execute` with several steps.

**Transaction.**

```text
[compute budget] [verifier.Verify] [vector.Advance]
[vector.Passthrough: one registry.execute, or the calls of a direct op]
```

1. `Verify` holds the optional off-chain envelope, the arguments of a direct op, and the
   signature. It requires one `Advance` immediately after it, which lists only this Vector account
   and its optional nonce account. It refuses any other `Passthrough` that names the wallet.
2. The verifier reads the calls of the `Passthrough` from the instructions sysvar. It passes one
   `execute` to `check_render_v1` under `WithItsExecute`, because the `Passthrough` runs it. Other
   calls that start with a registry call go to `check_render_v1` under `Everything`, which refuses
   them. Any other calls go to `check_direct_v1`.
3. The registry finds the wallet's governing scope from the principal, and fails when the scope
   account is missing. It renders the intents, `Rent:`, `Relay:` and `Valid:`, and returns them as its
   return data. The verifier adds `Network:` and `Nonce:`, and checks the owner's signature
   over the whole text.
4. Vector hashes the transaction and the current nonce into the next nonce, so a text runs once.
   `Advance` sets `valid_until` to `u64::MAX`, and the registry enforces the text's UTC window.
5. `Passthrough` runs `execute` as the system wallet, which pays the relay fee after the last step. A
   direct op pays it with a final System transfer from the signing address.

A failure rolls back the transaction and its nonce advance. Vector caps each `Passthrough` at 64
accounts, and the planner caps the transaction at 64 distinct accounts.

**Text.** The lines come in this order:

| Line | Rendered by |
| :-- | :-- |
| The intent, or the ordered flow steps | Registry |
| `Rent: up to <amount> SOL` | Registry. Only the system wallet pays a rent that the line states, so the line names no payer. The line is absent when the rent cap is 0 or when another account pays the rent. |
| `Relay: <amount> SOL to <fee payer>` | Registry, from the relay fee |
| `Network: <cluster>` | Verifier, from the build's cluster feature |
| `Nonce: <base58>` | Verifier: the main nonce, or `SHA-256(lane nonce \|\| main nonce)` |
| `Valid: until [<date>] <time> UTC` | Registry, from expiry. The date shows only when the window crosses a day. |

```text
solana.org/system.token.transfer@1.0.3

transfer 1 SOL from "my vault" to A83uKesNqG6aqDmWtL33HBByxSQAvaghS5yasK3sryYS

Relay: 0.001 SOL to 25dqU2BT7tC3xVFTC6P69phkMyuJoYXSsFT26xuYnexA
Network: localnet
Nonce: 9e64c1QxCB4EWSb3ngecuANYQayEP2bfEzgW3CuQorQe
Valid: until 04:28:40 UTC
```

A bundle of two or more intents prints as numbered steps. Each step starts with its number and its
implementation, also when the step before it has the same implementation. Every other line of the
step starts with three spaces, from step 10 on too. So only a step heading starts at column 0, and
the text of a step cannot print a heading. The `Rent:` line of a step is one of its lines:

```text
1. chewing.glass/orca.whirlpools.swap.toSol@2.2.0
   swap 100 of <USDC mint> from "my vault" for at least 0.52 SOL in Orca pool <pool>
2. solana.org/splStakePool.liquid@2.1.0
   deposit {step 1 received} SOL from "my vault" into stake pool <pool> for at least 0.4 ...
   Rent: up to 0.002 SOL
```

The registry returns at most 1,024 bytes of text, so a flow holds at most 7 SOL sends, with or
without a relay fee. The wallet prints as its book label, such as `"Bunker 0"`, or as `"my vault"`,
and never as its address. The scheme of the owner does not change these counts
(`measure_the_most_sol_sends_in_one_flow`).

An input that reads an output of an earlier step prints a reference in the place of its amount. The
reference names the step and the output. The braces are characters of the text.
A template, a label and an output's name cannot hold a brace, and a string that holds one prints in
quotes, so no other text looks like a reference. The registry refuses a chain when the message does
not print the input. A guarantee whose bound is that input names the output and no number:
`At most the SOL of {step 1 received} leaves <owner>`.

The intent states zero for such an input, and the registry refuses any other amount, because the text
does not print it. `execute` measures what the earlier step added and writes that amount over the
zero before it builds the later step. It refuses a measured amount of zero. The postconditions of the
earlier step enforce that step's minimum.

**Chained fields.** An input can also read a `field` measurement (4.1). The input has exactly the
type of the output, and is required. No postcondition of the later step has to name it, and any
number of inputs read one field. The intent states zero, and the text prints only `{step 1 debt}`.
`execute` reads the field right after the guards of the earlier step hold. The account must be one
that the earlier step's instructions write, its owner must be the named program, and its data must
hold the whole field. Otherwise the step fails with `ChainSourceUnmeasured`. The value is the field
after the step, not a change, so a write before the step does not count. A field can be zero.

Nothing bounds a field. The owner signs its name and no number, because a guarantee sentence is not
in the signed text, so a number there would protect nothing. The residual risk:

- A field is whatever the approved implementation's account, owner and offset, and the program's
  write, produce.
- Where a field is the maximum of an outflow or of a delegation, that step can spend up to the
  balance of the holding.
- Where a field is the minimum of an inflow, the minimum can be zero.
- The other printed guarantees of each step still hold.

An interface author who wants a signed bound adds a separate maximum input, which the owner states.

| Threat | Control |
| :-- | :-- |
| An endpoint writes the field it is read from | `publish` refuses a field in a recipe that the registry does not build again. |
| The field is read from an account that the step does not write | `execute` reads it only from the accounts that the built instructions write. |
| Another program writes an account at that address | The account's owner must be the program that the implementation names. |
| The data ends before the field | The step fails. No byte is filled in. |
| A wider value goes into a narrower input | The input must have exactly the type of the output. |
| An instruction before `execute` sets the field | The value is the field after the step, so the step's own write decides it. A step that does not write the field passes the earlier value on. Accepted. |
| A field that bounds a spend is larger than the owner expects | Accepted. The wallet shows the planner's estimate apart from the text. An interface that needs a signed bound adds a maximum input. |
| A field that is an inflow minimum is zero | Accepted. The step's other guarantees still hold. |

A chain does not protect an amount above the minimum. Each `minOut` is fixed when the owner signs. A
sandwich can take the part of a swap's output above that step's `minOut`. The minimum of a later step
also stays fixed when the measured input is larger, so a sandwich can take the output of the excess.
The owner still receives each stated minimum. The amount includes what another holder deposits into
the same holding during the source step.

A minimum that the later step has for the input, such as an `applies` check, has no amount to read at
the render. The render skips that check only, and `execute` runs every check with the measured
amount. So a chain can render and then fail at `execute`.

The nonce identifies the wallet, so the text has no account line. The first main nonce hashes the
Vector seed and a slot hash, and `Migrate` resets it with a new slot hash. A value that the owner
does not see may make a text fail. It must never select between operations.

**Lanes and cancel.** A Vector nonce account is a lane. Texts on different lanes land in any order.
A main nonce advance changes every lane's effective nonce. A text that writes the vault's own label
book requires the main nonce, so a label change stops every unsent text.

A cancel is `[compute budget] [verifier.Verify] [vector.Advance]` and runs nothing as the wallet. Its
text has no `Valid:` line, and every intent text has one, so no intent text equals a cancel text:

```text
cancel every unsent text[ in lane <nonce account>]
[Relay: <amount> SOL to <fee payer>]
Network: <cluster>
Nonce: <nonce>
```

| Cancel | Who pays | Refused when |
| :-- | :-- | :-- |
| Unpaid | The owner's payer pays the network fee | Never. It reads no pause and no scope. |
| Relayed | Kora pays the network fee. The vault pays the relay fee through an `execute` with no steps, in one `Passthrough` after `Advance`. | The verifier is paused, or the scope's guard refuses the fee |

A relayed cancel runs under a frozen or a shared scope, because no lock and no entry limits the relay
fee. During a pause, an owner can stop signed texts with an unpaid cancel.
`POST /v1/vector-wallets/cancel` builds both kinds. The wallet's "Cancel unsent texts" sends an
unpaid cancel when the service refuses the relay.

**Rent and message age.** The system wallet pays rent, up to the cap that `Rent:` states. The relayer
never pays rent. The fee payer is external, and neither the Vector account nor the system wallet can
be it. The guards measure the system wallet as the rent payer (4.5, rule 5). `prepare` refuses a plan that
needs more SOL for rent and the relay fee than the system wallet holds. The scope stores the maximum
message age, and the registry refuses a longer window. The scope defaults store five minutes. The
window does not prove when the owner signed.

**Opening.** A bunker opens with one create transaction and one signed text:

1. The create sends Vector `Initialize` and the registry's `create_own_scope` in one transaction
   with one payer. `Initialize` is permissionless, so the create needs no owner signature. An
   optional `fundLamports` funds the system wallet in the same transaction. A creator can name an
   existing shared scope, which the service checks is a registry scope.
2. The owner signs one flow text: `solana.org/bunker.open`, which writes the wallet's name
   (`Bunker <index>` or a typed name) to its own label book, then `scope.widen` and `scope.narrow`
   when the owner chose custom entries. `openBunkerPlan` builds the plan. The open text reads
   `open bunker "my vault" as "Bunker 0", where the name is public on-chain`. Later texts print the
   stored name in place of the system wallet, and `my scope` in place of the own scope, which needs
   no stored label.

The create never writes custom entries, because the own scope address commits only to its owner.
The client refuses a custom set that removes every entry that permits `scope.widen`. A shared scope
that permits no `bunker.open` gets no open step, and the wallet keeps the label of its index. The
default scope holds only `org:solana.org`, which publishes `bunker.open` and the scope interfaces, so
a new bunker opens and edits its scope under the defaults (4.23).

**ML-DSA-44.** An ML-DSA-44 key is 1,312 bytes. Create returns three v1 messages: the key write of
1,577 bytes, then two `Expand` messages, which land in order. `Expand` prepares one polynomial for
each call, so that registration fits the compute budget. Discovery derives the address from the
whole key. The 2,420-byte signature goes in one of two places:

| Place | When | Transactions |
| :-- | :-- | --: |
| Inline at the end of `Verify` | The signed transaction fits in 4,096 bytes | 1 |
| A signature buffer after the nonce slot | It does not fit | 3: write, send, close |

The verifier reads a buffer only when it owns the account and the account holds 2,420 bytes. Only
the writer changes or closes its buffer. An ML-DSA-44 owner signs only raw text.

**Envelopes.** An Ed25519 owner signs the raw text, or a Solana off-chain message v0 or v1 whose
content is the text, as a Ledger does. `Verify` holds the message header, never the text. The
verifier rebuilds the message around the text that it renders, and requires that the signers name
the owner. The service and the ML-DSA-44 verifier refuse an envelope of an ML-DSA-44 owner.

**Relay.** Kora relays sends and cancels. The page's own payer pays the create. A relayed text pays the fee from the vault inside
the signed text, and `check-call::relay_payer` admits a flow that pays it once, in its last step.
Kora pays the network for each signature, so the fee is the configured price times the count of
signers. `prepare` counts Kora and each new account of the intents before it renders the text.
Kora at revision `938b9b2` signs v1 transactions. `RELAY_BUDGET` sets the largest loaded accounts
data limit, and the gateway refuses every other value. The relay compute limit is 1,400,000 CU,
the runtime maximum. A relay pays no priority fee. Measured relays on the hosted devnet service:

| Relayed text | CU | Message bytes |
| :-- | --: | --: |
| Flow of six ML-DSA-44 SOL sends, signature buffer | 1,050,709 | 2,112 |
| Token-2022 mint with metadata, ML-DSA-44 signature inline | 479,948 | |
| Token-2022 mint with a long metadata URI, signature buffer | 525,251 | |

A text that creates an account with a key that the page generated, or an ML-DSA-44 text that needs
the buffer, has a co-signer. `submit` then answers `coSigners` and the message, and sends nothing.
`POST /v1/vector-wallets/relay` takes `{messageBytes, signatures, signatureWriter}`. Kora signs
first, and the new key adds its own signature. Kora signs a message of at most two signers, so
`prepare` refuses a relayed text that creates more than one account with a new key.

1. The page checks that the co-signers are the new keys and no other key.
2. A new key signs only a transaction with the reviewed commitment and the owner's signature
   (`approveVectorRelay`, `sign_new_accounts`). A co-signed transaction pays no priority fee.
3. For a buffer, the page is `signatureWriter`. It writes and funds the buffer, Kora sends the
   `Verify` that reads it, and the page closes it. The gateway admits a buffer of
   `signatureWriter` only, never of Kora.

These sends go direct, with the owner's payer:

| Send | Reason |
| :-- | :-- |
| `Migrate` | The relay does not admit it. A `Migrate` cannot create an account with a new key. |
| The cancel of a shared, locked or guarded scope | The relay refuses it |
| A direct op under a guarded scope | The registry refuses its relay fee. The page plans it again for the owner's own payer. |
| A text above 1,400,000 CU | No transaction can hold it, and Kora's simulation fails it. The wallet does not send it again without the relay. |

**Page-side reviews.** The wallet reviews each transaction in `@intents/verifier` before the owner
signs or funds it. Each review derives the addresses from the owner key, the scope, the index and the
program ids that it knows. It refuses another signer, a priority fee, a budget above the bounds and
any other difference.

| Review | Checks |
| :-- | :-- |
| Text (`reviewVectorText`) | Compiles the plan, compares it with the unsigned transaction from `prepare`, renders the text as `intents-vector-text` does and compares the bytes. It reads the owner key, the nonce, the scope and the clock from the signer's own RPC. |
| Create | Each v1 message holds, in order: the own scope creation or the guard registration, the funding transfer, Vector `Initialize`, and the `Expand` steps of an ML-DSA-44 key |
| Setup | Each message holds, in order: the scope creation, the guard configuration, the guard registration, the guard attachment, the scope authority and Vector `Initialize` |
| Cancel (`reviewVectorCancel`) | Renders the cancel text from the nonce that its RPC reads, and refuses a payment other than the stated relay fee |

The service chooses the validity window and the relay fee, and the review shows them as such. On
mainnet the review reads from two independent RPC providers. On devnet it reads from one provider,
which must report the devnet genesis hash.

**Discovery.** `POST /v1/vector-wallets/discover` takes `{owner, scheme, through, scopes, wallets}`
and lists only the wallets that the owner can account for:

1. It derives indexes 0 to `through` for `Own` and for each shared scope in `scopes`, and loads them
   with `getMultipleAccounts`, at most 100 addresses for each call.
2. It adds the addresses in `wallets`, which the client recorded, and each `Migrate` that the wallet
   signed. `submit` records a `Migrate` as a claim that expires after one hour.
3. It lists a wallet only when its current verifier and key are the owner's, and its scope is `Own`
   or one of `scopes`.

Discovery uses no `getProgramAccounts`. Anyone can create a wallet for any key under a scope that
they control, and a scan would list that wallet as the owner's. The index of `Migrate` drops a new key
past 1,024 keys, and a new wallet past 16 for each key. No request fails when the index is full. The
client then finds the wallet only by its address in `wallets`.

**Service.** The routes are `POST /v1/vector-wallets/{create, setup, discover, prepare, submit,
cancel, relay}`. `create`, `discover`, `prepare` and `submit` take an optional `scheme`, `ed25519`
by default or `mlDsa44`. `setup` creates a shared scope and its first wallet, for Ed25519 owners
only. The service holds at most 4,096 previews for 180 seconds each, and a full store drops the
oldest. The limit is not for each wallet, because any caller can prepare for any wallet and would drop
the owner's preview. The service compiles every Vector transaction as v1 (SIMD-0385). A direct
`submit` that names a lookup table compiles v0, because a v1 message has no lookup tables.

**`Verify` data.** A 3-byte head states the kind and the length of the envelope
(`intents_vector_text::args`). The arguments of a direct op follow the envelope, and the signature
ends the data. The kinds are an `execute`, a direct op, a cancel and a relayed cancel.

**Pause.** Each verifier has a pause PDA `["pause"]`. The upgrade authority creates it once,
unpaused. A finalized program has no upgrade authority, so `InitializePause` must run before a
verifier is finalized. Without the PDA, every intent `Verify` fails. The pause authority only
pauses. The pause admin pauses, resumes, and sets a new pause authority.
Every verifier has the same pause authority and pause admin, so the runbook pauses all of them at
once.

| While paused | Result |
| :-- | :-- |
| An intent `Verify`, including a scope change or a `Migrate` | Refused |
| A relayed cancel | Refused. It moves the relay fee. |
| An unpaid cancel | Runs. It moves no funds. |
| `Initialize`, `Expand`, or a `Migrate` into the paused verifier | Runs. The account cannot act until the pause ends. |

After the pause ends, an unexpired text can run. The maximum message age bounds that time.

A pause ends by itself 14 days after it starts, and a new pause starts only 3 days after the last one
ended. So a lost or stolen admin key holds the wallets of an immutable verifier for 14 days at most.
The verifier counts both bounds in the Clock's unix seconds (`MAX_PAUSE_SECONDS`,
`MIN_RUNNING_SECONDS`), and `PauseV1::paused_until` is a unix time. A change of the slot time does
not change the bounds.

**Costs.** LiteSVM, signed v1 transactions:

| Path | CU | Bytes |
| :-- | --: | --: |
| Ed25519 SOL send | 99,111 | 1,352 |
| Ed25519 USDC send | 134,626 | 1,567 |
| ML-DSA-44 SOL send, signature buffer | 354,701 | 1,321 |
| Ed25519 SOL send with a relay fee, main nonce | 110,990 | 1,425 |
| Ed25519 SOL send with a relay fee, nonce account | 112,707 | 1,458 |
| Guarded Ed25519 USDC send | 159,549 | 1,742 |
| ML-DSA-44 relayed SOL send, signature inline | 358,027 | 3,784 |

The derivation of the own scope costs about 3,100 CU for Ed25519 and 5,000 CU for ML-DSA-44. The
paths are above the 1,232 bytes of a legacy transaction with every address inline, so each one needs
a v1 transaction or a lookup table.

Plans whose second intent reads the first one, with an Ed25519 fee payer and no Vector text. The CU
and the bytes are of the transaction that `e2e/run.mjs` lands on a local fork of mainnet:

| Chain | CU | Bytes |
| :-- | --: | --: |
| Orca swap of USDC to SOL, then a send of the SOL received | 156,879 | 1,995 |
| Orca swap of USDC to SOL, then a Jito stake of the SOL received | 233,534 | 2,346 |
| Kamino vault withdrawal, then a deposit of the USDC paid | 528,202 | 2,353 |

**Multisig members.** A proposal states the transaction as an `intent` input. Its value is the
address of the inner intent's interface version, the address of its implementation version, then
the inner intent's document (`intents_spec::Versioned`). An intent does not name its documents, and a
version account sits at the address of its document's id, so the two addresses name the versions. The planner writes the `registry.execute` that runs this intent with the
multisig's vault as both payers. The step of the proposal carries that call as its nested call
(`intents_spec::invocation::nested_call`), and the builder reads it as `{builder.nestedCall}`. The
multisig's builder stores it as the one instruction of the vault transaction (4.7.1).

The registry checks the nested call, not what the builder stores. The call's step must hold the
stated intent of the input, and its document accounts must be the stated versions. The documents are
approved, not paused and in the scope. A nested call that states the accounts of a new message must
name those version accounts at its step's version positions (`NestedCallDiffers`). The registry
does not know how a multisig stores a message, so it trusts the builder to store the nested call and
nothing else. A pin on the approved builder keeps the reviewed build (5).

The message shows the inner implementation's message with the outputs that the stored step states,
such as an upgrade's executable hash. The stored `execute` builds the intent when it runs, and it fails when an output differs. The runtime refuses a call of the
multisig's program by the stored `execute`, because that program runs it, so the planner refuses a
proposal whose intent acts in another multisig. It reads that program from `statedSigners`.

`bpf.program.release` is one program recipe: its builder emits the loader upgrade and the program
metadata `SetData`, so one stated intent covers both:

```
propose tx 2 of <multisig> as <bunker system wallet>
  solana.org/bpf.program.release@2.1.0
  upgrade program <program> to executable with SHA-256 <hash> from buffer <buffer>; its upgrade authority's verify record names <repository> at commit <commit>; set its IDL to json/utf8/uncompressed bytes with SHA-256 <hash> from buffer <idl buffer>; pay at most 0.1 SOL of rent; spare rent goes to <vault>
```

An approval names a stored transaction. Its `intent` output holds one hash of what the transaction
stores (`intents_engine::StoredCall`):

- a stored `execute`: `SHA-256(2 ‖ the data of the execute ‖ interface version ‖ implementation
  version)`. The data does not name the step's documents, so the addresses of the two version
  accounts that the stored step names follow it. The builder reads them from the stored message, and
  the registry from the document accounts that it renders the nested call with;
- a message of another form: `SHA-256(0 ‖ the message)`.

Tag 1 was an `execute` whose intent named its documents. No value uses it again.

The step of the vote carries the stored `execute` as its nested call. The registry accepts it only
when it hashes to the output, and renders its intent where the message names the output. So the text
of a vote always shows the arguments that run. A step that carries no nested call for the output
renders the hash of the message and `Checked: none`. A text that an owner signs refuses such an
output.

A step holds a list of nested calls, one after the other. An `intent[]` output holds one hash for each
stored transaction, in order, and the message shows one text for each. The calls must match the
hashes in the same order. A proposal holds exactly one call.

The service takes the stored `execute` from the read that the interface names for the output (4.21).
A member, or a bunker's owner, reads what the vote is for:

```
solana.org/squads.v4.approve@1.3.1

approve tx 1 of <multisig> as "Vault 0"
  solana.org/system.token.transfer@1.0.2
  transfer 1 SOL from <vault 0> ("multisig vault 0") to <recipient>
  Checked: guarantees, instructions

Vault: 0
Network: Mainnet
Nonce: 0-<nonce>
Valid: until <time> UTC
```

A config transaction changes the multisig itself. `multisig.proposeAddMember`,
`proposeRemoveMember`, `proposeThreshold`, and `proposeTimeLock` are static recipes.
`multisig.approveConfig` and `executeConfig` output the change in words. The builder refuses a
spending limit, because its execution needs the limit's accounts. Squads takes the payer of
`config_transaction_execute` only for an action that adds a member, and grows the multisig from it
only when the members do not fit. The builder names the rent payer only for that growth, the member
when the members fit, and no payer for other changes.

`multisig.propose`, `approve`, and `execute` name no multisig. Squads v4 implements each with
`squads-builder`. Another multisig version is another builder, with no change to the verifiers or the
registry.

1. A stored transaction holds one `registry.execute` (4.7.1). A nested message states its
   implementation, its outcome, and what checks it when it runs.
2. A stated intent has a static or a program recipe that runs in `execute`. It holds no intent, and
   its message names no account and no payer.
3. A stored transaction that loads keys from lookup tables takes a `MoreAccounts` round for the
   tables. Its account indexes run over every table's writable keys, then every table's readonly
   keys. `vault_transaction_execute` takes the loaded accounts table by table, writable then
   readonly. `ResolvedKeys` (`intents-engine`) owns both orders. A proposal loads keys from the
   proposer's tables (4.7.1). The builder refuses a proposal that does not fit one Squads
   transaction. A batch holds more than one transaction (4.7.1).
4. An approval of a stored SOL transfer is 1,400 bytes, so it needs a v1 transaction.
5. A proposal of `bpf.program.release` is 2,752 bytes, 3,821 under a Vector account, and its
   execution uses 107,481 compute units. Each fits a v1 transaction's 4,096 bytes. The
   tests refuse to send a larger transaction, because LiteSVM runs one of any size.

**Program administration.** `program.upgrade` runs the upgradeable loader's `Upgrade` from a buffer
(`bpf.program.upgrade`). `program.setIdl` runs the program metadata program's `SetData` on the canonical
account of the seed `idl` (`pmp.program.setIdl`). Both builders read the buffer, so the message
names what lands: the SHA-256 of the executable with its trailing zeros trimmed, as `solana-verify
get-program-hash` computes it, or of the IDL's stored bytes, with their format. An upgrade's message
also names the repository and commit of the verify record (`otter_verify`) of the authority, which
the builder requires to be the program's upgrade authority. The record is the authority's claim,
which a verified build service checks by a rebuild. A stored `execute` builds the intent when it runs and
compares each output, so a changed buffer or record stops the execution. Hashing a large executable
costs about one compute unit for every two bytes. The loader sends the buffer's lamports to `spill`.
The implementation passes the authority as `spill`, and an address constraint of the builder refuses
another key.

`SetData` resizes the metadata account to the new IDL and adds no lamports. So for a larger IDL,
the builder first moves the missing rent from the rent payer to the account. The lamports that the
account holds above its old rent count toward it. The input `maxRent` caps that transfer, and the
builder refuses a larger one (`rentAboveCap`). `execute` builds again, so the transfer is the rent
that the account lacks when it runs, and never more than `maxRent`. The guards also bound the rent
payer by the `Rent:` line.
The runtime lets every call under one top-level instruction grow an account by 10,240 bytes in
total, so an `Extend` in the same `execute` cannot raise the limit. The builder refuses a larger
growth (`idlGrowsTooMuch`). The owner then extends the account with Program Metadata's `extend`
first. When the account holds more than the rent of the new IDL, `Trim` returns the rest to the
authority. The buffer keeps its rent until its authority closes it. An empty buffer is refused
(`emptyIdl`), because `SetData` refuses it with `InvalidDataLength`.

#### 4.7.1 The execute that a Squads transaction stores

Status: built. The change is Critical under SDLC §2, because it changes authorization and onchain
logic, and needs a security review before production.

A Squads proposal stores exactly one instruction, `registry.execute` with the arguments of one
intent:

```
vault transaction message
  registry.execute   one step: the intent, its outputs, stated bytes, rent cap and accounts
                     expires_at
```

Squads calls the registry when it executes the transaction, from any client. The registry builds the
intent, makes its calls with the vault's signature, and evaluates its guards. The registry stays the
only verifier, and it knows nothing about Squads.

**Form.** `StoredExecute::parse` (`intents_spec::invocation::nested_call`) is the one reader of a
stored call. It accepts one step with no nested call and no supplied instructions. It refuses a
principal, a relay fee, guards and labels, because the text that the members sign would not state
them. The registry and `squads-builder` both use it.

**Proposal.** Two programs check a proposal:

- The registry checks that the nested call is one `execute` of the stated intent (4.7).
- `squads-builder` stores that call as the one instruction of the message, and checks what only
  Squads defines. The first two accounts of the stored `execute` are the vault. The expiry and the rent cap equal the inputs (`otherExecute`). Each new account is
  an ephemeral signer of the transaction (`notEphemeralSigner`).

Neither checks the other accounts of the stored instruction. A wrong account makes the `execute`
fail when it runs.

**Vote.** `squads-builder` reads the stored message. A message with one `registry.execute` that
`StoredExecute` accepts, with the vault as both payers, is checked. A message of any other form, such
as one from the Squads app, is unchecked. The optional `expiresAt` and `rentCap` outputs state the
bounds of a stored `execute`. The text prints each in an optional segment. The builder refuses a vote
and an execution of a stored `execute` after its expiry.

`multisig.approve` and `multisig.execute` name the `execute` output of the `multisig.storedIntent` read (4.21), which
`squads.v4.storedIntent` serves, so the service fills the nested call. The read's `execute` and each
of `multisig.batch.part`'s `executes` hold the addresses of the stored step's two version accounts,
then the instruction data. Its `intent` holds the same addresses, then the stored intent. The read refuses an unchecked
transaction with the code `unchecked`.

**Execution.** `multisig.execute` is a direct op whose builder is pinned. The builder returns the same
outputs as for an approval. So the text states the stored intent, and a member reads what runs:

```
execute tx 2 of <multisig> as <member>
  solana.org/system.token.transfer@1.0.2
  transfer 1 SOL from <vault 0> ("multisig vault 0") to <recipient>
  Checked: guarantees, instructions
```

`multisig.executeBatch` starts with `execute tx 2 of batch 2 of <multisig> as <member>` and states the one
transaction that it runs. It reads that transaction from `multisig.batch.part`.

Squads runs a stored message with each signature of the transaction that executes it. So a stored
message can move the SOL of the member or of the fee payer. `squads-builder` refuses an execution
when a signer of the stored message is not the vault or an ephemeral signer of the transaction
(`foreignSigner`). For a Vector member the registry runs this builder onchain. For a keypair member
the check runs when the plan is made, and a client that skips the plan has no such check. A stored
message does not change after the plan.

A keypair member can execute an approved message of another form, and the text states it as unchecked.
A Vector member cannot, because the registry refuses an unchecked output in a text. Another member then
executes it.

The call depth is `Passthrough`, Squads, the registry, then the program of the step. The builder of
the step runs at the depth of that program. The runtime refuses a call back into a program that is on
the stack, so a stored step cannot call Squads.

**Batch.** A Squads batch holds several transactions under one proposal, and each stores one
`registry.execute`. The registry has no code for a batch. The interfaces are:

| Interface | Does |
| :-- | :-- |
| `multisig.createBatch` | Creates the batch and its draft proposal |
| `multisig.addToBatch` | Stores one intent as the stated transaction number, with the checks of a proposal |
| `multisig.activateBatch` | Opens the proposal for votes. Squads then takes no more transactions. |
| `multisig.approveBatch` | Records that the member read the stated transactions. The part with the last transaction casts the vote. |
| `multisig.closeReview` | Closes the member's review and returns its rent to the member |
| `multisig.executeBatch` | Executes the stated transaction, which must be the next one |
| `multisig.batch` | Reads the numbers of the next addition, the next execution and the member's next review |
| `multisig.batch.part` | Reads the stored `execute` of each stated transaction |

`multisig.reject` and `multisig.cancel` take a batch index as they take a transaction index.

- **An approval in parts.** A part states its first and its last transaction. The builder returns the
  size of the batch and one hash for each transaction of the part, in order. The registry requires one
  nested call for each hash, in the same order. An omitted transaction and another order both fail.
- **The review.** Each part writes the last transaction that the member read to the PDA
  `["review", proposal, member]` of the builder. A part must start at the next transaction, so the member
  cannot skip, repeat or overlap one. The part that ends at the size of the batch also casts the vote and
  closes the review. A missing review counts as zero, so a closed one only makes the member read again.
- **Trust in the review.** The count is an input of the vote. The upgrade authority of the builder can
  forge it, and so can a program that a keypair member signs for. A forged count hides transactions from
  the member. It adds no power, because the member's signature can always vote through Squads.
- **The rent of the review.** The last part sends it to the rent payer of that part. After a rejection or
  a cancel, `multisig.closeReview` sends it to the member.
- **Bounds.** A part states the earliest expiry and the sum of the rent caps of its stored executes. It
  states neither when a transaction is unchecked. A Vector member cannot approve such a part.
- **Capacity.** A part of a relayed Vector member carries up to three unlabeled token transfers. The first
  of several parts carries two, because its text also states the rent. `prepareNextPart` of
  `@intents/client` reads the next transaction, prepares the longest part that fits, and
  the caller repeats it until a part casts the vote.
- **New accounts.** Squads derives the ephemeral signers from the batch and not from the transaction.
  So one transaction of a batch can create accounts, and the builder refuses a second one.

**Proposer's options.** `multisig.propose` takes three optional inputs:

- `expiresAt`: the Unix time after which the stored `execute` fails. The builder refuses a time that
  has passed. The proposal states the Unix time, and each vote states it in UTC.
- `lookupTables`: tables that the stored message loads keys from. A key that is no signer and no
  program loads from the first table that holds it. The builder refuses a table that loads no key,
  and a deactivated table, because its program closes it and the transaction then cannot run.
- `rentCap`: the lamports that the vault may lose beyond what the intent states, zero when it is
  absent. The guards of the step bound every lamport that the vault loses beyond the stated outflows,
  rent or not. The proposal states it in lamports, because an amount display names a mint or a
  decimals input, and the interface has neither. Each vote states it in SOL when it is above zero. A
  cap of zero fails any transaction that creates an account, so the wallet states a measured cap when
  the command states none. `POST /v1/proposals/rent` plans the transaction with the vault as its fee
  and rent payer and answers the rent cap of its step. The cap goes into the wallet's own request, so
  the member's review matches the plan, and the proposal's text states it.

A proposal leaves out an option that it does not set.

**New accounts.** Squads signs for a vault transaction's ephemeral signers by seeds, and only while
it executes that transaction. The signer inputs of the stated intent other than the vault are new
accounts, once each, in the interface's order, and take signers 0, 1, and so on. The propose builder
creates the transaction with that many ephemeral signers. `squads.v4.propose` declares these addresses
as its stated signers (4.21), so a client sets each new account that the request leaves out, and the
person never names one (`intents_client::set_stated_signers`).

Anyone who knows the next index can send lamports to an ephemeral signer. The account is
then not new, so the `execute` fails with `NotNewAccount`. The members
propose the transaction again. The vault loses nothing.

**Builds that change.** A proposal stores the outputs and the accounts of its intent, and not its
instructions. The `execute` fails when an output or an account changed. The members then reject the
proposal and propose again. So a builder does not name accounts that depend on state that anyone can
change. The registry refuses a stated intent with a remote, shielded or read recipe, or one that does
not run in `execute`.

The vault funds a new account that a stored intent creates, such as a first deposit's collateral
account. The guards count that rent against the proposal's `rentCap`, so such a proposal needs a
rent cap that covers it, or its execution fails.

**Cost.** In LiteSVM, for a stored transfer of 1 SOL (`squads/measure.rs`):

| Action | Compute units | Bytes |
| :-- | --: | --: |
| Propose | 113,262 | 2,081 |
| Approve | 53,885 | 1,400 |
| Execute | 50,539 | 566 |
| Execute with a lookup table | 51,531 | 599 |

A proposal carries the stated intent twice, once as its input and once in the stored `execute`.

A Vector member's execution carries the stated intent and every account of the stored `execute`.
The registry returns the text, so the transaction does not carry it. For a relayed Ed25519 member
that pays a relay fee, measured when `Verify` still held the text:

| Stored intent executed | Compute units | Bytes of 4,096 | Addresses of 64 | Signed text bytes |
| :-- | --: | --: | --: | --: |
| A SOL send | 220,811 | 2,444 | 29 | 572 |
| A token send | 270,445 | 2,665 | 34 | 612 |
| An Orca swap | 412,659 | 3,228 | 46 | 695 |
| A Kamino deposit | 464,592 | 3,062 | 41 | 714 |
| `bpf.program.release` | 354,536 | 3,410 | 39 | 968 |

For a batch of three token transfers, by a relayed Ed25519 Vector member with an open scope
(`squads/batch.rs`). ML-DSA-44 adds about 250,000 compute units:

| Action | Compute units | Bytes |
| :-- | --: | --: |
| Add one transfer | 289,186 | 3,491 |
| Activate | 115,532 | 1,459 |
| Approve the three | 344,063 | 4,019 |
| Execute one transfer | 281,703 | 2,726 |

| Dependency | Fails, lies, or disappears |
| :-- | :-- |
| A definition | Absent, changed, or unapproved: the `execute` fails. |
| A builder | A changed output or account fails the `execute`. A compromised builder keeps its existing trust. |
| `squads-builder` | Its upgrade authority can make a proposal store another transaction than its text states, or make a vote on another transaction. The registry does not read what Squads stores, so a member that trusts only the text needs a pinned builder. |
| Squads | The vault cannot execute. A compromised Squads can use the vault's authority. |
| RPC or the service | Proposal or approval can fail. The onchain checks decide authorization. |
| A lookup table | Closed: the transaction cannot run. A key at an index never changes, so a table cannot change the instructions. |

The tests (`squads/checked.rs`) execute directly through Squads, and refuse a stored `execute` after
its expiry and one that moves more than its outflow. `squads/attacks.rs` shows a stored message
with an extra instruction or another program as unchecked. It refuses a vote that names other
arguments than the stored ones, and a nested `execute` of an `execute`. `squads/batch.rs` runs a batch of three transfers.
`squads/batch_attacks.rs` refuses a vote that omits or reorders a transaction, a batch that grows after
the text is signed, and an execution out of order. `squads/stored_signer.rs` refuses an execution that
takes the signature of the member or the fee payer. A stored message that loads keys from a table
executes, and a table that loads no key is refused (`squads/lookup.rs`). A Vector member proposes,
approves and executes, guarded and unguarded (`squads/vector_member.rs`).
Kamino Lend deposits and withdrawals of USDC and SOL execute
after another deposit and 1,000 slots change the reserve, and a first deposit without a rent cap fails
when it runs (`squads/kamino.rs`). A vault sends a Token-2022 mint with token metadata, also after
someone creates the recipient's token account. A proposal of a hook mint's send fails when it runs
after the hook's meta list changes (`squads/token2022.rs`).

#### 4.7.2 Bunker scope

A scope is a registry account that limits the intents of every wallet that names it. No signer owns
it. A wallet's own scope governs it, or names the scope that does. `check_render_v1`,
`check_direct_v1` and `execute` find that scope and apply it. The members of
a multisig can name one scope whose authority is the multisig's vault, so no member widens its own
limits.

**Account.** `ScopeV1` holds the authority, the lock, the maximum message age, up to four guards,
the scope that it follows, the minimum ages of a version and of a builder deploy (4.7.7), and the entries. The authority pays the rent of the entries and receives the refund. A scope account
never closes, because a missing scope would open or strand every account that names it.

| Scope | Address | Authority | Content at creation |
| :-- | :-- | :-- | :-- |
| Own | `["scope", system wallet]` | The system wallet | The scope defaults, `editable`, no guard |
| Shared | `["scope", creator, index]` | Set by the creator | Set by the creator |

`create_own_scope` takes no arguments. Anyone can call it for any owner, and the caller chooses
nothing. It is idempotent and accepts a prefunded address, so a front run creates the scope that the
owner would create and does not fail the create transaction.

**Scope defaults.** The registry PDA `["scope defaults"]` holds `ScopeDefaultsV1`: the maximum age
and the entries. Only the registry admin writes it, with `set_scope_defaults`. A change applies to
own scopes created after it. The default of every cluster is `org:solana.org` (4.23). Ship runs
`intents set-scope-defaults` after it applies the definitions. The defaults hold at most
`MAX_NEW_SCOPE_ENTRIES` (18) entries, because `create_own_scope` creates the scope with all of
them in one instruction.

**Entries.** A rule has one canonical text:

| Rule | Permits |
| :-- | :-- |
| `org:<organization>` | Every implementation that the organization publishes |
| `interface:<organization>/<name>@^<major>` | Every implementation of the interface at that major version |
| `impl:<organization>/<name>@<major>.<minor>.<patch>` | One implementation version |

The key is the SHA-256 of `intents-bunker/scope/v1`, the kind byte, the organization's registry
account, the SHA-256 of the name, and the version rule as little-endian `u16`s
(`crates/core/vector-text/src/scope.rs`). An organization rule stops after the account. The check reads
the ids only from registry version accounts. Entries sort by effect, every allow entry first, then
by key, then by their limits, so one rule can have several entries. Each entry is 536 bytes. The rule field holds 216 bytes, the
longest rule: `impl:`, an organization of 64 bytes, a name of 128 bytes and `65535.65535.65535`.
Thirteen reserved bytes keep the size a multiple of 8. A narrowing names an entry by its key and the
SHA-256 of the whole entry, so a stale edit cannot select another entry. The registry finds the
entries of the key by binary search and hashes only those. It resolves every name against the
stored order before it changes anything, so each name must name a stored entry, and each stored
entry at most once.

`update_scope` edits the scope account in place. An added entry goes in at its sorted place, a
removed entry moves the later entries down, and a replacement takes the place of its old entry.
The heap holds only the entries that the update adds or replaces.

A scope holds at most `MAX_SCOPE_ENTRIES` (1,024) entries, and a widening past them fails with
`TooManyScopeEntries`. One widening adds at most `MAX_ADDED_SCOPE_ENTRIES` (19) entries, because one
instruction grows an account by at most 10,240 bytes. A larger one fails with
`TooManyAddedScopeEntries` before any delay, and the builder and the wallet refuse it first. A narrowing through the registry's builder reads every entry, at about 190
CU each, so it reaches the 1.4 million CU of a transaction near 7,000 entries. At 1,023 entries a
`scope.narrow` of one rule costs about 242,000 CU, a `scope.widen` by one about 102,000 CU, and a
send of a wallet that follows the scope about 48,600 CU against 44,200 CU at 48 entries. A new
scope, from `scope_create` or the defaults, holds at most `MAX_NEW_SCOPE_ENTRIES` (18), because one
instruction grows a new account by at most 10,240 bytes.

**Limits.** An `interface:` or `impl:` entry holds up to four limits on the intent's inputs, such as
`amount <= 1.5 and mint == <mint>`. An `org:` entry holds none.

1. The operator is `<`, `<=`, `>`, `>=`, `==` or `in label book` (4.7.7). An ordered operator
   applies only to an integer or an amount. A string or bytes input compares by its SHA-256.
2. An ordered limit on an amount requires an `==` limit on its mint in the same entry.
3. A limit fails when the input has no value at the check, such as a private input or an input that
   a step output fills.
4. Limits apply to every intent in the tree, also to the one of a stored `execute` that a proposal or
   an approval states.
5. Limits hold for one intent at a time. Spending over time belongs to the guard (4.7.5).

**Check.** An intent passes an entry when it matches the rule and every limit holds. It passes the
scope when one entry passes. Every implementation in the tree must pass, outer and inner, or the
check fails with `OutOfScope`. The checks of a text refuse unchecked
outputs, so a vote on a Squads transaction of another form fails with
`UncheckedOutput`. The registry checks a scope when an intent runs, so a narrowed scope refuses an
unsent text that it does not permit.

**Nesting.** A proposal, an approval and an execution bind the intent of the stored `execute`. So a scope of
`{multisig.approve@^2, token.transfer@^1}` lets the vault approve only proposals whose stored intent
is a transfer. A scope of `{multisig.execute@^4, token.transfer@^1}` lets the vault execute only approved
transfers. A Squads configuration change is an interface of its own, such as
`multisig.proposeAddMember`.

**Rejection.** `multisig.reject` (`squads.v4.reject`) has no intent output, so its check reads no
stored intent. A vault whose scope holds `multisig.reject@^1` can reject any proposal, also one that
it cannot approve. The proposal's address binds it to the named multisig and index. The recipe is
static, and Squads itself checks that the proposal is active and not stale, and that the member can vote.

The text of a rejection or of a cancellation names only the proposal's number. The wallet's review
shows beside the text what the proposal does and who voted on it. It says so when it cannot: the
transaction is not one registry `execute`, the builder refuses it, the read fails, or the wallet does
not list the proposal as open.

**Changed votes.** While a proposal is active, a member's approval cancels their rejection, and a
rejection cancels their approval. An approved proposal takes no rejection. `multisig.cancel`
(`squads.v4.cancel`) stops it, also when it is stale. Its recipe is static too. Squads refuses a repeated
vote of one kind, and a cancellation that the proposal account has no room for. A cancellation needs as
many votes as an approval. `multisig.proposals` returns the members that voted for each open proposal,
against it, and to cancel it.

**Locks.**

| Lock | Refuses |
| :-- | :-- |
| `editable` | Nothing |
| `narrowOnly` | `scope.widen`, a longer maximum message age, a shorter loosening delay, a lower minimum version or builder age, `scope.removeGuard` and `scope.follow`. It permits `scope.addGuard`. |
| `frozen` | Every change except `scope.setAuthority` and `scope.cancelChange` |

Under each lock, a new authority waits for the loosening delay. The owner of a frozen scope can thus
cancel a handover that they did not intend.

A cancel does not read the entries. An owner under a frozen scope with no entries can cancel its
unsent texts.

**Loosening delay.** The scope header holds a loosening delay in hours, which only the scope's
authority sets with `scope.setLoosenDelay`. A longer delay applies at once. While the delay is above
zero, a loosening of an editable scope waits: a widening, a longer maximum message age, a removed
guard, a change of the followed scope, a lower minimum version or builder age, and a shorter delay. A new authority waits under every lock,
because it could cancel the owner's pending changes. The first run of the change records its digest
and ready time in the scope's pending account, `["scope_change", scope]`. A second run of the same
change at or after the ready time applies it, and an earlier run refuses. The change stays ready for
one more delay, and at least for 30 days, the longest delay or cooldown of a guard. A second run that
waits for the guard then always lands in time. `scope.cancelChange`
clears the pending change, and a different loosening replaces it. A loosening delay that applies
also clears it, so a longer delay cannot make an expired change ready again. A tightening applies at
once. The authority pays the pending account's rent when it sets a delay, so a loosening moves no
lamports. The scope guard narrows only the config that a delayed scope's guard names. A wider config
waits for a removed guard. A new scope has no delay.

The delay of a scope covers only changes to that scope. A scope that follows another one takes the
rules of the followed scope, and only the followed scope's delay and authority control their
loosening. The followed scope governs by its own entries, guards and maximum age. The scope that it
follows in turn governs only its own principal. The followed scope governs every intent of a
follower, a `Withdraw` and a `Migrate` included. A follower trusts the authority of the scope that it
follows: an authority that removes every entry stops the follower, and the follower has no exit.

**Threat model.** This is a Critical change under SDLC §2. The full table and the tests are in the
[plan](research/vector-text-verifiers.md#threats-specific-to-scopes).

| Threat | Control |
| :-- | :-- |
| A request names a wider scope | The verifier reads the scope from the identity, never from the args |
| A member widens a shared scope | Only the scope's authority changes it |
| A member moves to a wider scope | A move is a `Migrate`, which runs only as an intent that the current scope permits |
| The followed scope's authority locks its followers | Accepted. A follower trusts that authority. A wallet shows when the scope that it follows can still change |
| A compromised authority widens every member | `narrowOnly` and `frozen` refuse a widening |
| A missing own scope opens a wallet | The verifier refuses the span |
| A third party creates a wallet's own scope first | `create_own_scope` fixes the content and is idempotent |
| The registry admin changes the scope defaults | A change applies only to scopes created later. Each wallet can narrow its scope. |
| A limit on an amount ignores the mint | An ordered amount limit requires an `==` limit on its mint |
| A guarded account drops its guard | `narrowOnly` and `frozen` refuse to remove a guard |
| One owner text loosens an editable scope | A loosening waits for the scope's delay, and the authority can cancel it |
| A scope is locked first, to give its authority away with no delay | A new authority waits for the delay under every lock |
| The followed scope loosens under a scope with a delay | Accepted. The follower's delay does not cover it. The followed scope sets its own delay. |

#### 4.7.3 Bunker admin intents

Every change to a bunker is an intent that the owner signs and that the current scope permits.

| Intent | Implementation | Signs as | Does |
| :-- | :-- | :-- | :-- |
| `bunker.open` | `solana.org/intents.bunker.open` | System wallet | Writes the wallet's name to its own label book |
| `scope.create` | `solana.org/intents.scope.create` | The creator | Creates a shared scope with an authority, a lock and entries |
| `scope.widen` | `solana.org/intents.scope.widen` | The authority | Adds entries |
| `scope.narrow` | `solana.org/intents.scope.narrow` | The authority | Removes entries, or sets stricter limits on an entry |
| `scope.story.*` | `solana.org/intents.scope.story.*` | The authority | Adds one entry that the implementation states, with up to three typed values: `allowPublisher`, `allowAction`, `allowProvider`, `sendToLabeled` and `limitSend` |
| `scope.setMaxMessageAge` | `solana.org/intents.scope.setMaxMessageAge` | The authority | The expiry of a signed message: an older text cannot run |
| `scope.addGuard` | `solana.org/intents.scope.addGuard` | The authority | Adds a guard |
| `scope.removeGuard` | `solana.org/intents.scope.removeGuard` | The authority | Removes the guard of a program |
| `scope.follow` | `solana.org/intents.scope.follow` | The authority | The scope that replaces every setting of this one |
| `scope.setLock` | `solana.org/intents.scope.setLock` | The authority | Moves the lock to a stricter value |
| `scope.setAuthority` | `solana.org/intents.scope.setAuthority` | The authority | The authority |
| `scope.setLoosenDelay` | `solana.org/intents.scope.setLoosenDelay` | The authority | The loosening delay |
| `scope.setMinimumVersionAge` | `solana.org/intents.scope.setMinimumVersionAge` | The authority | The minimum version age in seconds and the minimum builder age in slots (4.7.7) |
| `scope.cancelChange` | `solana.org/intents.scope.cancelChange` | The authority | Clears the pending loosening or new authority |
| `guard.schedule` | `solana.org/intents.guard.schedule` | System wallet | Starts the delay of the action that it states (4.7.5, Schedules) |
| `guard.cancelSchedule` | `solana.org/intents.guard.cancelSchedule` | The scope authority or the wallet | Removes the schedule of the action that it states (4.7.5, Schedules) |
| `guard.cancelByVersion` | `solana.org/intents.guard.cancelByVersion` | The scope authority or the wallet | Removes each schedule of an action of two version accounts, for an action that the registry can no longer read (4.7.5, Schedules) |
| `guard.limitOutflow`, `guard.removeOutflowLimit` | `solana.org/intents.guard.*` | The authority | Sets or removes the cap of one mint in the scope guard's config (4.7.5). A rule that it sets also turns the guard on |
| `guard.blockUnlistedTokens`, `guard.allowUnlistedTokens` | `solana.org/intents.guard.*` | The authority | Sets what a mint without a cap may lose, and turns the guard on |
| `guard.delayAction`, `guard.removeDelay` | `solana.org/intents.guard.*` | The authority | Sets or removes the delay and the cooldown of one interface. A delay that it sets also turns the guard on |
| `guard.register` | `solana.org/intents.guard.register` | Any payer | Creates the counter of a wallet under the scope's guard |
| `vector.migrate` | `vector.account.migrate`, `vector.account.migrateOwn` | Vector account | A new key, scope, index or verifier. `migrateOwn` applies when `scope` is absent. |
| `vector.close`, `vector.closeNonce` | `vector.account.close`, `vector.account.closeNonce` | Vector account | Closes the account or a nonce account |
| `system.token.transfer` | `vector.account.withdraw` | Vector account | Moves SOL that the Vector program owns |

The scope intents call the registry's `build_admin_v1`. The builder accepts each
part of an entry only in the one form that its value prints as, so the text shows the entry as the
registry stores it. A change of one value prints the value that it changes. An `Own` wallet's system
wallet is the authority of its scope, so the owner edits the scope with one text and no `Migrate`.

**Story actions.** A `scope.story.*` implementation calls `AddScopeEntry` (`AdminChangeV1` tag 24).
The implementation states the entry's text as a template with up to three blanks, and the intent
fills each blank with a typed value: a word, an address, or an amount that the builder prints at
the decimals of its mint. A word holds no space and no control character, so a value cannot add a
limit that the template does not state. The builder then runs the same `ScopeUpdate::Widen` as
`scope.widen`, so the lock, the loosening delay and the pending digest hold as for a widen. The text
prints the stored entry. A story adds one entry, so a wider entry of the scope still permits more,
and the message says so.

**Key change.** The owner changes the key with `vector.migrate`. Its text names the new verifier, the
32-byte key, the scope and the index. A full ML-DSA-44 key does not fit in a Vector `Migrate`
transaction. The wallet checks that the new key signs a test message before it builds the
`Migrate`, because `Migrate` does not require a signature from the new key. A `Migrate` to `Own`
needs the own scope. When it is missing, the service puts `create_own_scope` before the signed
instructions, and `prepare` lists it in `alsoRuns`. A `Migrate` to a shared scope refuses an account
that is not a registry scope, and registers the guard counter when the scope has a guard.

**Scope page.** The wallet's scope page shows the authority, the lock, the maximum message age, the
guard and the rules. It writes each limit from the input names and types of the rule's interface.
"Edit" sends the chosen `scope.*` intents as one flow, with the widen first and the authority change
last. The page disables the edit and names the authority when another account governs the scope.

#### 4.7.4 What is formally verified

The property: a Vector account acts only after the owner's scheme accepted a signature over the exact
text that the registry rendered.

| Property | How it is proven |
| :-- | :-- |
| The signature covers exactly the rendered part and the suffix | Kani: `signature_accepts_only_the_raw_text` (`programs/core/text-ed25519/src/scheme/proofs.rs`) |
| The owner output intent exists only after the scheme accepted the signature | Kani: `the_owner_check_needs_an_accepted_signature` |
| A call of a direct op has the built role, and only the authority can gain a flag | Kani: `direct_roles_raise_only_the_authority` (`programs/core/registry/src/verify/proofs.rs`) |
| A built instruction names only an allowed signer | Kani: `a_cpi_signer_is_an_allowed_signer` (`programs/core/registry/src/verify/proofs.rs`) |
| The `Passthrough` reader stays in bounds for any input | Kani: `call_reader_stays_in_bounds` (`crates/core/vector-text/src/passthrough/proofs.rs`) |
| Vector's program ID, the `Advance` and `Passthrough` discriminators, and the `VectorAccount` and `NonceAccount` offsets | Pinning tests against `vector.so` at the pinned Vector commit |

CI runs every harness on each pull request and each push to `main` (the `kani` job). The harnesses
stub the Ed25519 scheme with a model and cover the raw text only.

Assumed and not proven:

1. The Solana runtime and Vector: that `Advance` hashes the transaction into the next nonce, and that
   `Passthrough` signs only for the account that `Verify` checked.
2. The Ed25519 and ML-DSA-44 implementations. The ML-DSA-44 path has no harness.
3. The registry's rendering of the text, and its check that the instructions are what the
   implementation builds.
4. That the text that the owner chose to sign is what the owner meant to authorize.

#### 4.7.5 Scope guard

A scope can name a guard: a program and its config account. The entries say what a wallet may do.
The guard adds the checks that need state. `scope-guard` is the first program that implements the
guard interface.

1. `execute` calls `guard_before` ahead of the first step. The claim names the scope, the principal, each
   step's interface and implementation with their version accounts, the relay fee, and every writable
   account. It carries each step's arguments, so the guard reads the step's intent.
2. `execute` calls `guard_after` behind the last step, which counts the loss of the call. The relay fee
   moves after this hook, and the guard counts it from the claim.
3. A PDA of the registry signs both hooks, so no other program can send a claim. The registry
   derives the PDA and its bump when it adds the guard, and the scope stores them in the guard's
   `GuardTarget`, so `execute` searches no bump. A guard can only
   refuse. The registry passes every account but the counter readonly. The text does not name the
   guard, because a guard can make a text fail and never selects what it does.

| Check | Rule |
| :-- | :-- |
| Delay | An intent with a delay runs only after a `guard.schedule` intent states it and the delay has passed. The counter stores the stated action (Schedules, below). |
| Cooldown | The shortest time between two runs of one interface |
| Circuit breaker | The loss of each mint in a window that decays linearly, as an amount or basis points of the measured starting holdings. The config's `unlisted` policy sets what a mint without a cap may lose. `Refuse` permits zero loss and needs a cap for SOL, which pays the fees. `Unlimited` permits any loss. |
| Authority changes | An approved delegate counts as a loss of its allowance. An owner or close authority that moves away counts as a loss of the whole balance, and so does an `Assign` of the system wallet. |

The limit is not a hard maximum for a window. The recorded loss decays linearly to zero over one window.
A wallet can lose the full limit at the start of a window and almost the full limit again before the
window ends. So up to about twice the limit can leave within the first window, and then the limit for
each window.

The breaker measures native SOL, SPL Token and Token-2022 holdings, from the 165-byte base layout.
Wrapped SOL counts as SOL. When another key can close a wrapped SOL account, SOL that moves into the
account counts as a loss.
It counts the Vector account's lamports, rent reserve included, because `Close` takes them. Value
that moves between two accounts of the wallet is no loss. The guard refuses a writable Token-2022
account that is not a token account. The guard limits only the value that it can measure. A writable account
of a kind that it does not know, such as a DeFi or Squads account, passes, and its value is not
counted. The wallet warns when a guarded scope admits an intent that writes such
an account. It reads the programs of each admitted implementation from its `invokesOnly` and its
declared account kinds, and an implementation that states no `invokesOnly` counts as unguarded.

The config is at `["guard", scope]`, and the counter at `["breaker", scope, account]`. Both hold a
spec document after an 8-byte Anchor header: `GuardConfigDoc` and `GuardCounterDoc`
(`crates/core/spec/src/registry/guard`). The hooks read and write the documents in place, with no
allocation or table copy. The counter's scheduled actions follow its document, and only they resize
the counter.

| Account | Tables | Size |
| :-- | :-- | :-- |
| Config | Up to 32 mint caps and 32 interface timings, each sorted by key. A hook finds a rule by binary search. | 80 bytes and 48 for each cap and 40 for each timing |
| Counter | 64 holdings, 32 debts and 32 cooldowns, at fixed capacity. The held debts and the used cooldowns fill a prefix, so a scan stops at the first free slot. Then one entry for each scheduled action: a 16-byte head and the action. | 9,365 bytes with no schedule. Each schedule adds 16 bytes and its action: 225 bytes in all for a SOL send. |

Only the scope's authority changes the config, under the scope's lock. `configure` writes a whole
rule set. `set_mint_rule`, `remove_mint_rule`, `set_timing`, `remove_timing` and `set_unlisted` change
one rule against the stored set, because 32 caps and 32 timings do not fit in one transaction. A
timing names its interface by the organization's name, the interface's name and its major version.
The guard derives the organization's registry account and hashes the three to the key of the
interface's scope rule. `guard.delayAction` 3 and `guard.removeDelay` 2 take the three as inputs, and
the major has no default, because a timing at a major that no version uses binds nothing. The wallet
offers the organizations, the names of the chosen organization's interfaces by title
(`registry.interface.name`), and the published majors of the chosen interface, the head's first
(`registry.interface.major`). A named value states the slot values that it needs
(`NamedValue.requires`). A frozen scope keeps its config. A `narrowOnly` scope, and an editable scope
with a loosening delay whose guard names the config, only narrow it: no cap rises, no window
shortens, no delay or cooldown shortens, and `unlisted` does not move to `Unlimited`. Under
`Refuse`, a removed cap narrows, because the mint then loses nothing.

A step of a guarded call can change the config. The after hook charges the call against the config
as it is then. A step writes the config only through the same lock check as a transaction of its
own, so the authority could have written the same config before the call.

The guard refuses a config that could refuse the call that changes or removes it, or that limits
nothing while its text says that it limits:

| Rule | Reason |
| :-- | :-- |
| A delay and a cooldown are shorter than 30 days | A pending scope change stays ready for 30 days at least, so its second run can always meet the guard's timing |
| A SOL cap is an amount of at least 0.01 SOL | Each call pays its relay fee and its rent in SOL |
| `Refuse` needs a SOL cap | As above |
| `guard.schedule` takes no delay | A delayed intent could then never be scheduled |
| `scope.removeGuard` takes no delay and no cooldown | Each removal would wait for a schedule, so a thief with the owner's key could slow the owner's defence |
| An action that only cancels or tightens takes no delay and no cooldown | A thief with the owner's key could set a long one, then schedule a drain, and the owner could not cancel in time. The list is `DEFENCE_INTERFACE_NAMES` in `intents_spec::registry::guard`. `set_timing` refuses each name at every major, and a config refuses the keys of the current majors. `scope.narrow`, `scope.story.onlyActions` and `scope.story.onlyPublisher` are not on the list, because each can also allow more. |

A write refuses only a timing that it adds or changes, and a stored timing with a problem binds no
narrowing, so any lock but `frozen` lets a write remove it.
| No cap on the wrapped SOL mint | The guard counts wrapped SOL as SOL, so the cap would limit nothing |

**Upgrade.** This config and counter replace `ConfigV1` and `CounterV1`. Nothing migrates or closes
the old accounts, and the guard cannot load them. A bunker whose scope names an old config could not
run `scope.removeGuard`, because that text runs through the guard's hooks. Deploy this guard only to
a cluster that holds no old guard account. The ship deploy refuses while one exists.

**Schedules.** A delayed step runs once for each schedule of its action.

1. `guard.schedule` 2 states the action as an `intent` input, as a multisig proposal does. The
   registry renders the action's own text in the text that the owner signs, checks the action
   against the scope and the approvals, and requires the nested call to be the stated intent and
   nothing else (`NestedRules::Rendered`). No stored `execute` follows a schedule, so nothing checks
   the outputs of the nested call later. The text prints each output of the action as "(measured
   when it runs)", and an action whose amount or address reads an output cannot be scheduled.
2. The recipe calls the registry's `guard_schedule` with the stated value: the version accounts of
   the action's interface and implementation, then its intent. The registry calls the guard's
   `schedule` with those bytes, and the guard's executor PDA signs the call. The guard refuses a
   schedule or a cancel that the executor does not sign (item 6). The intent must parse whole. The
   guard appends an entry to the counter: a `ScheduleHeadV1` with the time and the length, then the
   value (`intents_spec::registry::guard::schedule`). The text's rent payer funds the new bytes
   after the counter's spare rent, and the `Rent:` line bounds them. The planner caps the rent at
   the whole entry, so a `release` before the schedule lands does not refuse it. A schedule of an
   action that waits already fails with `AlreadyScheduled`. A counter holds at most `MAX_SCHEDULES`
   (256) entries, and a schedule past them fails with `SchedulesFull`. The walk that finds a
   duplicate also counts the entries, so no stored counter exists.
3. The before hook compares each step with the entries: the version accounts that the claim names,
   then the intent of the step's arguments. A version account sits at the address of its document's
   id, so a new version of either document is another action. No hash of an action crosses an
   interface. A step that reads an earlier step holds a zero in place of each chained amount, so it
   matches no entry, and a delayed interface runs only as a step of its own.
4. A schedule has no end. The step can run from the delay after the schedule. Each timing rule
   holds `delay_since`, the time of the write that last raised its delay. The guard sets it from the
   clock and takes no argument for it. An entry made before it does not count, and the hook refuses
   the step with `ScheduledBeforeDelay`. So a schedule made while an interface had no delay, or a
   shorter one, cannot meet a delay that the owner adds later. The owner cancels such an entry and
   schedules the action again. A lower or an unchanged delay keeps `delay_since`. Only a step whose
   interface has a delay walks the entries in the before hook, so a long list slows no other step,
   the owner's defence included. A schedule and a cancel walk the entries, at about 60 to 94
   compute units for each entry. The cap of 256 entries keeps the walk of any cancel under about
   25,000 units. A cancel of the last of 256 entries costs 16,295 units in the guard's tests. A delayed run removes its matching entry. A run without a delay leaves any entry of
   its action. That entry runs nothing without a new text of the owner, and it does not count when
   a delay comes back. The hook moves the later entries up and shrinks the counter.
5. The scope authority or the wallet removes an entry with `guard.cancelSchedule`, which states the
   action, so its text shows what it cancels. A cancel only removes, so the registry renders its
   action with no scope, approval, pause or version age check (`NestedRules::Cancelled`). A block of
   the action therefore cannot keep a schedule that its owner cancels. When the registry can no
   longer read the action's documents, `guard.cancelByVersion` names its two version accounts and
   removes each entry of them. The cancel returns the counter's spare rent to the wallet. A run
   frees its entry inside a hook, which cannot write the wallet, so that rent stays in the counter.
   The next schedule spends it first, and anyone can return it with `release`.
6. The registry's `guard_schedule`, `guard_cancel` and `guard_cancel_by_version` need the
   executor's signature, and only `execute` signs as it. It signs one such call in a step, only in a
   step of the solana.org interface of that call, and only when the action of a schedule or a cancel
   is the step's stated action (`GuardCallDiffers`). So no step and no other transaction adds or
   removes an entry that a signed text does not show, in any counter. The static recipes of these
   calls in `programs/scopeGuard/program.json` set the executor to `"signer": false`, because the
   built instruction names it as a plain account and `execute` adds the signature after its checks.
7. The run is the action's own text. The registry checks the scope, the limits, the version age and
   the guard's caps again when it runs, because the scope or the balances can change in the wait.
   The schedule's own text runs through the caps too, and it moves no value but rent.
8. The counter holds the actions, so every device of the bunker reads the same waiting list from the
   chain. The wallet reads each action back as an intent (`statedAction` in `@intents/verifier`).
9. A direct op runs no guard hook, so a delay on it does nothing. The wallet refuses a delay on an
   action that no schedule can state.

A delay on a change that allows more meets the loosening delay `L` of the scope. The change runs
twice, and each run needs its own schedule. A pending change stays ready for `L`, and at least 30
days, and every guard timing is shorter. So the second run always lands in time.

The `solana.org/guard.*` actions configure the guard from a signed text, one rule each:
`limitOutflow`, `removeOutflowLimit`, `blockUnlistedTokens`, `allowUnlistedTokens`, `delayAction`,
`removeDelay` and `register`. A bunker's vault is the authority of its own scope, so it configures
its own guard. The first step creates the config with `unlisted` at `Unlimited`, so the first cap
limits only its own mint.

Each action that sets a rule is one step of three calls: the rule instruction, `register` for the
counter of its `wallet` input, and the registry's `scope_ensure_guard`. On a bunker with no guard,
the step creates the config and the counter and adds the scope guard to the scope. On a bunker that
has them, `register` keeps the counter and `scope_ensure_guard` changes no byte, so only the rule
changes. The authority loses no SOL other than the rent that the `Rent:` line of the text states.

`scope_ensure_guard` adds the guard as `scope.addGuard` does: a tightening that applies at once and
that a frozen scope refuses. It takes only the PDA `["guard", scope]` of the named guard program,
which that program owns and created. It refuses a scope that names the guard with another config,
and a scope that follows another scope, whose guards bind its wallet. A removal action holds no such
calls, because it needs a rule and so cannot be the first action. Because an added guard tightens a
scope, a scope that allows a guard rule action but denies `scope.addGuard` still lets that action
add the guard.

The guard then runs for every wallet that the scope governs, and each needs its own counter. The
`wallet` input defaults to the authority. The wallet app fills the vault that the scope governs: its
own vault for its own scope, the bunker whose own scope it is when the vault is only that scope's
authority, and its own vault for a shared scope. It warns that every follower of the scope needs a
counter, because no account lists the followers of a scope. Anyone may send a plain `register`.
The service and the page add one before each text of a wallet that its binding scope guards and
that lacks its counter, and before a follow. The fee payer pays its rent, the rent of a
9,365-byte account, and a relayed text that needs one is refused with that advice.

The scope keeps out the Vector definitions unless its authority adds them, so a guarded wallet
cannot migrate away from its guard.

| Open finding | Severity |
| :-- | :-- |
| The breaker reads a mint authority, an upgrade authority or a program position as zero. A guarded scope admits only interfaces whose value the breaker measures. | Medium |
| Delay and cooldown bind the outer interface. Another interface that moves the same value skips them. | Medium |
| The breaker does not measure Token-2022 mint-level powers. A permanent delegate moves a guarded balance without a span. | Medium |
| The breaker charges the net change of each counted account over the span. A step that moves value from an account that the breaker does not measure into a counted account offsets a later loss of that account. Accepted: the wallet warns about each intent that the guard does not limit. | Medium |
| A percent cap uses the starting balance of the span's accounts, not of the whole wallet | Low |
| `CloseNonce` drains a nonce account without a counted loss | Low |

#### 4.7.6 Owner signers on mainnet

The registry renders the text onchain from its documents and the live accounts, and the verifier
accepts the owner's signature only over that text. So the text that the owner reads is the text that
runs. A false text from the service or an RPC gets a signature that the verifier refuses. The signer
needs no RPC and renders nothing. It must show the owner exactly the bytes that it signs.

| Owner key | Signer on mainnet | What shows the text |
| :-- | :-- | :-- |
| Ed25519 | A hardware wallet that signs Solana off-chain messages, such as Ledger, or a wallet that signs messages | The device or the wallet. A Ledger shows an off-chain message of up to 1,212 bytes. |
| ML-DSA-44 | An ML-DSA-44 signer outside the wallet page, such as a browser extension | The signer, before it signs |

No hardware wallet signs ML-DSA-44, so the ML-DSA-44 signer is software. Its rules:

1. It holds the key outside every web page's origin, so no script in the wallet page can read the
   key or make it sign.
2. It shows the owner the complete text that it signs, byte for byte, and signs nothing else.
3. It loads no remote code. Each release is built from a reviewed commit, and its hash is
   published.
4. It asks the owner to approve each signature, with user verification such as a passkey.

On devnet, a passkey signs in the wallet's origin. That route is a demo. A mainnet build of the
wallet refuses it: `SignerOriginOf<"mainnet">` does not accept the wallet's origin as the passkey's
relying party, so a mainnet build that keeps it fails `tsc`.

#### 4.7.7 Minimum version age and known recipients

A scope can make its wallet wait before it uses a new definition version or a new builder deploy. A
package manager's minimum release age works the same way. A scope can also limit an address input,
such as a recipient, to the addresses in the principal's label book. Both are off until the scope's
authority sets them. This is a Critical change under SDLC §2.

**Fields.**

| Field | Place | Meaning |
| :-- | :-- | :-- |
| `released_at: PodU64` | `VersionEntryV1`, after `tier`. An entry is 25 bytes. | The unix time from which the version's age counts |
| `minimum_version_age_seconds: PodU64` | `ScopeHeader`, after `guards` | The minimum age of a version in seconds. Zero is no minimum. |
| `minimum_builder_age_slots: PodU64` | `ScopeHeader`, last. The header is 524 bytes, so the entries start at byte 536, a multiple of 8. `SCOPE_VERSION` is 4. | The minimum age of a builder deploy in slots. Zero is no minimum. |
| `ScopeOp::InLabelBook` | Limit operator 5 | The input's address is in the principal's own label book |

Three instructions write `released_at`, each with the Clock's unix time:

1. `publish` writes it for the new version. A version that `approve_new_versions` approves is
   approved in the slot of its publish.
2. `approve` writes it for the version that it approves. So a version that a stolen approve key
   approves is young, however old its publish is.
3. A head move writes it for each version above the old head and at most the new head, of any kind.
   These are the versions that the move releases. With no old head, every version up to the new head
   is released.

So `released_at` is the later of the publish and the release. A version is old enough when its
`released_at` is at most the Clock's unix time minus the minimum. `publish_slot` stays in the entry.
The service answers it as `publishSlot`, and no program decides anything by it.

**Units.** A version waits in seconds. The registry records each release as the Clock's unix time,
so a change of the slot time does not change the wait, and the service states each version wait
exactly. A builder deploy waits in slots, because the program data records a deploy only as a slot.
The time of a slot changes, so no client holds it as a constant. A client converts slots to time
at the cluster's measured slot time, from `getRecentPerformanceSamples`, and it shows each builder
wait in time as an estimate. The wallet sets the builder minimum to the owner's age at the measured
slot time, and shows both values. When slots become shorter, a builder deploy waits less time than
the owner asked for.

**Setting it.** A new scope and an own scope start at zero. The scope defaults hold no minimum, so
each wallet opts in itself. `update_scope` takes
`SetMinimumVersionAge(MinimumAgeArgs { version_seconds, builder_slots })`, the last variant, tag 9,
then two `u64`. The intent `scope.setMinimumVersionAge` builds it (`AdminChangeV1` tag 23), with the
inputs `seconds` and `builderSlots`, and its text names both values that it replaces. Higher
minimums tighten and apply at once. A lower minimum of either kind loosens: the update waits for the
loosening delay, and `narrowOnly` and `frozen` refuse it. Every update enforces its scope, so an unenforced scope holds
zero, and `execute` and the text checks read the same minimum. The governing scope's minimum
applies, so a follower uses the minimum of the scope that it follows.

**Checks.** The governing scope of the bundle's principal gives two cutoffs: the Clock's unix time
minus the version minimum, and the current slot minus the builder minimum. A zero minimum gives no
cutoff, and two zero minimums read no clock.

1. Every step and every nested call checks its two indexes in `check_passed_indexes`, in `execute`,
   `check_render_v1` and `check_direct_v1`. The implementation version must be released at or before
   the version cutoff, or the step fails with `VersionTooNew`.
2. The interface version must be the one that the caret range resolves to under the version cutoff.
3. In `execute`, the declared principal's minimums check every step. The enforced scope of another
   principal of a step must not have a longer minimum of either kind, or the step fails with
   `VersionTooNew`. So a wallet with a minimum signs as the declared principal.
4. A step that calls a builder reads the slot of the builder's last deploy from its program data.
   The step fails with `BuilderTooNew` when that slot is after the builder cutoff. A pinned builder's deploy
   is the pin's slot. The registry is exempt as the builder of its own
   administration, because its own code runs the check.
5. No step names a circuit, so no check reads a circuit's release time.

**Resolution.** `resolve_caret` takes the version cutoff. The range holds the live versions of its major
from its lowest version up to the head. `resolve_caret` picks the newest of them that was released
at or before the version cutoff. When the range holds no such version at all, the step fails with
`InterfaceNotResolved`. When it holds versions but none is old enough, the step fails with
`VersionTooNew`. So a wallet keeps working on the older version until the newer one is old enough.
The choice moves when the newer version becomes old enough. A text made before that time and sent
after it then fails with `InterfaceNotResolved`, as a text does after a head move. A stored Squads
`execute` resolves again when it runs, under the minimum of its own principal.

**The builder's program data.** With a nonzero builder minimum, a step that calls a builder passes
the builder's program data account. It is one of the step's `builder_program_data` accounts, as for a
step with a pin. The registry reads the address of the program data from the builder's program
account. The program comes from the approved implementation's table. So the step chooses neither
account. A missing program data account fails with `BuilderDeployment`, and so does a builder that
the upgradeable loader does not own. With a zero builder minimum, a step without a pin passes no
extra account.

**Known recipients.** A limit `<input> in label book` holds when the own label book of the step's
principal holds the address of the input. That book is `["labels", principal, SHA-256 of ""]`. It
takes an address input that is not an array, and its value is zero. Only another `in label book`
limit on the same input tightens it. An `==` limit does not, because it can admit an address that
the book does not hold.

1. The call names the book in `book`. `check_render_v1` and `check_direct_v1` print its labels in
   the text, and `execute` reads the book for this limit only.
2. The registry accepts a labels account that it owns. Its header must name the principal as the
   owner, and the hash of the empty name. `add_labels` creates a labels account only at the PDA of
   those seeds, so the check derives no address.
3. The limit does not hold when the call names no book, when the book is missing or has another owner,
   or when the book does not hold the address. The entry then does not match. The step fails with
   `OutOfScope` unless another entry matches.
4. Under a followed scope, each follower checks its own book.

**Errors.** `VersionTooNew` (6084) and `BuilderTooNew` (6085) follow `NotNewAccount`.

**Cost.** Measured in the registry's LiteSVM tests. With zero minimums and no `in label book`
limit, a step needs no extra account and costs about 50 to 110 CU more: the registry reads the two
minimums of each scope that it binds, carries the two cutoffs, compares release times, and passes
the label book to the scope check. The second minimum costs 12 CU of that for an `execute` and 23
CU for a Vector send. `publish` costs 102 CU more for its 8 more bytes and the Clock's unix time.
Minimums of 20 seconds and 500 slots cost 169 CU for a static step, which reads the Clock once, and
375 CU for a builder step, which also reads the program data. An `in label book` limit on a
transfer costs about 1,080 CU: the registry hashes the input names, finds and loads the book, and
searches its entries by binary search. A book of 4,096 entries costs about 220 CU more than a book of
one. The entries of a scope start at a multiple of 8 bytes (4.10). When they started 4
bytes past one, a check that reads one scope cost about 430 CU more.

**Threats.**

| Threat | Control |
| :-- | :-- |
| A stolen update authority publishes a bad version | The version is young from its publish, and from the head move that releases it. A wallet with a minimum does not run it until it is old enough. Meanwhile the approve authority can unapprove it, and the pause authority can pause it. A wallet with no minimum runs it once it is approved, as before. |
| A stolen approve authority approves an old publish | `approve` writes its own slot as the release slot, so the version is young. A head move writes its slot for each version that it releases. |
| A stolen owner key lowers the minimum | A lower minimum is a loosening. It waits for the loosening delay, the authority can cancel it, and `narrowOnly` and `frozen` refuse it. |
| The authority of a followed scope lowers the minimum | Accepted. The delay and the lock of the followed scope apply. A follower trusts that authority (4.7.2). |
| Clock or slot manipulation | The registry writes each release slot from the Clock sysvar, and reads the current slot from it. No argument or account of a step states a slot. Longer slots make the wait longer. |
| A fix must ship fast | The pause authority pauses a bad version at once, and the approve authority can unapprove it. The fix waits for the minimum, and the wallet stays on the older version meanwhile. An owner who needs the fix sooner lowers the minimum, which waits for the loosening delay. Accepted. |
| A builder was upgraded minutes ago | Its deploy slot is young, so a step that calls it fails with `BuilderTooNew` until the deploy is old enough. Builders stay unpinned, and a minimum of zero changes nothing. |
| A step omits the account that a check needs | The release slots are in the indexes that every step passes. A missing program data account fails with `BuilderDeployment`. A missing book makes the `in label book` limit fail. |
| A step names another account than the program data or the book | The registry takes the program data's address from the builder's program account, and accepts only the principal's own book, by its owner and its name hash. |
| A label added in the same transaction as the send | The text checks read the book before any step runs, so a label that the bundle adds does not count there. `execute` alone reads the book at each step, so a label from an earlier step counts there. Only the book's authority adds a label, and that authority signs the bundle. So it gains nothing that a transaction before the send would not give. Accepted. |

### 4.8 Versions and compatibility

Interfaces and implementations use semver, and a version is published once. An intent can name a
range, which resolves against the head (4.10). `prepare` pins the exact version.

| Change | Interface | Implementation |
| :-- | :-- | :-- |
| Major | An input or output removed, moved or retyped, a required input added, or a postcondition loosened | A higher interface major, a changed recipe (a new builder, call, or endpoint, or a changed static instruction), or a postcondition moved, changed or dropped, such as a program added to `invokesOnly` |
| Minor | An optional input added, a postcondition tightened, or input sources, output intent sources, label kinds, or `"affects": false` added or changed | A postcondition added, or the message, an `applies` check, an input, an account kind or the stated signers changed |
| Patch | Display wording | A read binding added or changed, or restrictions changed (4.22) |

An implementation binds its interface's inputs and outputs by position, so a later version in a
major keeps each input, output, measured output, and postcondition of the version below it at its
position, and adds only optional inputs, measured outputs, and postconditions.
`intents_spec::check_minor_successor` owns the rule. `publish` checks a new interface version
against the versions on each side of it in its major, which must be live (4.10), and the compiler
checks it against the catalog. The version lock keeps the layout of each head
(`intents_spec::InterfaceLayout`), so `intents compile` and `intents lint` refuse a written
interface whose new version shares the head's major when the rule refuses it.

The registry checks no level for an implementation. It refuses a version that it holds, and an
implementation that does not fit the lowest interface version of its range. `intents compile`
computes the level by the table, from the layout that the lock keeps: the recipe and each
postcondition.

**Spec version.** Each document states `"spec": "intents@1"`, and its header holds the version
byte `1`. A reader refuses any other version, so a document has one encoding. The message names no
spec version, because the ids fix it. A reader rejects an unknown key or code, because an ignored
check is a loosened check.

`parse_published` does not check the layout again, so a published document must keep the layout of
its version. A layout change bumps the version, or deploys to fresh registry state. A test pins a
hash of each document layout next to the version byte, so CI fails on a layout change without that
decision. The first release of the version byte `1` deploys to fresh registry state, because earlier
builds wrote documents with another layout under the same byte.

**Sources of a measured output.** A chained input reads a balance increase or an account field.
The `field` measurement (4.1, 4.7) reads a value that is in no balance, such as a debt or a
position's liquidity, after the step. Later sources, in this order of preference:

1. A `computed` source, which names a node of the implementation's compute nodes (4.20). It needs
   `sub`, and one new node that reads a field before the step runs.
2. The return data of the step's program.
3. A value that the builder reports in one more CPI after the step.

Token and SOL amounts stay measured increases. A field can name a whole balance, and the next step
can then spend what the owner held before (4.7).

These rules let a source arrive with no change to a published document, a stored `execute`, or a
verifier program:

- A source is a variant of `Measurement`, and a node is a variant of `ComputeNode`. A new variant
  keeps the size of its entry and never takes the tag of another variant. The spec version stays `1`.
- `ChainedInputV1` names a step and an output, and not the kind of the source. JSON does the same
  with `{ "from": { "intent", "output" } }`. So a new source changes neither.
- A measured increase needs no limit in the intent. The next step spends only what the source step
  added, so the amount that the intent states is fixed at zero. A field has no balance behind it,
  and the intent also states zero for it. A signed bound is a separate input of the interface. The
  source selects the rule, so `execute` needs no new argument.
- `publish` refuses a measurement whose kind it does not know. Otherwise a document from
  before an upgrade gets a meaning that no check saw.
- An older client refuses a document that holds a new variant, and still reads every other document.
  Upgrade the registry, the service, and the wallet first. Publish a definition that uses the new
  source after that.

**Value types.** `u8` to `u128`, `i8` to `i128`, `bool`, `address`, `mint`, `string`, `bytes`, and
arrays of them, and `intent` (4.7). An `intent` input is an intent that the signer states, at most
one for each interface. An `intent` output is one that the recipe's accounts hold. In JSON an
integer is a string, an address is base58, and an absent value is `null`.

An input whose display names a mint is an amount: base units as a string, such as `"1626367"`, or `{
"decimal": "1.626367" }`. The service converts a decimal with the mint's decimals, and refuses more
fractional digits than the mint has. The documents and `execute` see only base units.

A display can name the mint by an output, such as a vault's share mint in `vault.withdraw`. Such an
amount takes a decimal only when the implementation binds the output to an account. The service
resolves the account with the amounts at zero, then converts. Otherwise the amount takes base
units. An account address must not depend on an amount.

### 4.9 Binary form and limits

The binary form is canonical. JSON is the authoring form, and `intents-compiler` compiles it.
The registry and onchain readers use only the binary form.

1. Each table is an array of one fixed-size alignment-1 entry type, read in place as `&[T]`.
2. A variant is a tag and a 6-byte payload of indexes. A list is a `RangeV1` into another table.
3. Addresses are in one table and named by 1-byte index. Only names, templates, and literals are
   in the byte pool. There are no optional fields.
4. A view holds references only, allocates nothing, and fits the 4 KB SBF stack frame. `parse`
   checks every table, code, index, and range once. `parse_published` skips those checks for a
   document that the registry published. An accessor still fails on an index out of bounds.
   `parse` builds only off chain. `publish` calls `parse_without_hints`, or
   `Implementation::parse_for` with the implemented interface version. Both read each
   client-hint table as opaque bytes: the table lies inside the document, and its count is within
   its limit. The client hints are the input sources and reads, the output intent sources, the
   keywords, the rank rule, the suggestions and input kinds, the compute nodes and the computed
   outputs, the read bindings, the `applies` messages, and the restrictions (4.22). No program reads
   one. A document whose
   hints fail `parse` still publishes, and every client refuses it. The measured outputs and their
   measurements are not hints, because `execute` reads them. `publish` refuses a measurement whose
   kind it does not know.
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
    pub measured_outputs: TableRefV1,
    pub suggestions: InterfaceSuggestionsV1,
    pub reads: TableRefV1,
    pub read_inputs: TableRefV1,
    pub input_sources: TableRefV1,
    pub keywords: TableRefV1,
    pub output_intent_sources: TableRefV1,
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
    pub output_accounts: TableRefV1,
    pub literals: TableRefV1,
    pub names: TableRefV1,
    pub measured_outputs: TableRefV1,
    pub compute_nodes: TableRefV1,
    pub computed_outputs: TableRefV1,
    pub read_bindings: TableRefV1,
    pub account_kinds: TableRefV1,
    pub authorities: TableRefV1,
    pub stated_signers: StatedSignersV1,
    pub own_inputs: TableRefV1,
    pub own_input_kinds: TableRefV1,
    pub own_input_sources: TableRefV1,
    pub read_inputs: TableRefV1,
    pub shielded: ShieldedV1,
    pub runs: u8,
    pub id_text: PoolRefV1,
    pub read_accounts: PodU64,
    pub restrictions: RestrictionsV1,
    pub restrictions_terms_url: PoolRefV1,
    pub prohibited_countries: TableRefV1,
    pub qualified_only_countries: TableRefV1,
    pub reserved: [u8; 2],
    pub pool: PoolRefV1,
}

#[repr(C)] pub struct AppliesV1 { pub kind: u8, pub value: ValueRefV1, pub owner: u8, pub discriminator_len: u8, pub discriminator: [u8; 8] }
#[repr(C)] pub struct PostConditionV1 { pub check: u8, pub args: [ValueRefV1; 3], pub programs: RangeV1 }
#[repr(C)] pub struct AccountV1 { pub name: PoolRefV1, pub flags: u8, pub source: u8, pub payload: [u8; 6] }
#[repr(C)] pub struct SegmentV1 { pub source: u8, pub encoding: u8, pub payload: [u8; 6] }
#[repr(C)] pub struct InstructionV1 { pub program: u8, pub accounts: RangeV1, pub segments: RangeV1 }
#[repr(C)] pub struct OutputAccountV1 { pub output: u8, pub account: u8 }
#[repr(C)] pub struct LiteralV1 { pub value_type: u8, pub bytes: PoolRefV1 }
#[repr(C)] pub struct NameV1 { pub label: PoolRefV1, pub source: u8, pub payload: [u8; 6] }

#[repr(C)] pub struct InputV1 { pub name: PoolRefV1, pub value_type: u8, pub flags: u8, pub amount_mint: ValueRefV1 }
#[repr(C)] pub struct OutputV1 { pub name: PoolRefV1, pub value_type: u8 }
#[repr(C)] pub struct MeasuredOutputV1 { pub name: PoolRefV1, pub value_type: u8, pub amount_mint: ValueRefV1 }
#[repr(C)] pub struct InterfaceSuggestionsV1 { pub owner: [u8; 32], pub name: PoolRefV1, pub input_kinds: TableRefV1 }
#[repr(C)] pub struct InputKindV1 { pub input: u8, pub kind: PoolRefV1 }
#[repr(C)] pub struct InterfaceReadV1 { pub name: PoolRefV1, pub interface: DocumentRefV1, pub inputs: RangeV1 }
#[repr(C)] pub struct ReadInputV1 { pub name: PoolRefV1, pub value: ValueRefV1 }
#[repr(C)] pub struct InputSourceV1 { pub input: u8, pub kind: u8, pub payload: [u8; 6] }
#[repr(C)] pub struct OutputIntentSourceV1 { pub output: u8, pub read: u8, pub intent: PoolRefV1 }

#[repr(C)] pub struct ComputeNodeV1 { pub op: u8, pub value_type: u8, pub payload: [u8; 6] }
#[repr(C)] pub struct ReadBindingV1 { pub read: PoolRefV1, pub implementation: DocumentRefV1, pub inputs: RangeV1 }
#[repr(C)] pub struct EventV1 { pub name: PoolRefV1, pub program: ValueRefV1, pub discriminator: [u8; 8], pub fields: RangeV1 }
#[repr(C)] pub struct EventFieldV1 { pub name: PoolRefV1, pub field_type: u8 }
#[repr(C)] pub struct EventTypeV1 { pub kind: u8, pub payload: [u8; 3] }
#[repr(C)] pub struct MeasurementV1 { pub output: u8, pub kind: u8, pub payload: [u8; 6] }
#[repr(C)] pub struct AccountKindV1 { pub name: PoolRefV1, pub owner: ValueRefV1, pub discriminator: PoolRefV1, pub data_len: PodU16, pub authorities: RangeV1 }
#[repr(C)] pub struct AuthorityV1 { pub offset: PodU16, pub tag: PoolRefV1 }
#[repr(C)] pub struct StatedSignersV1 { pub program: ValueRefV1, pub seeds: RangeV1, pub first: u8 }
#[repr(C)] pub struct ShieldedV1 { pub protocol: u8, pub deposits: u8, pub withdrawals: u8, pub circuit: DocumentRefV1 }
#[repr(C)] pub struct RestrictionsV1 { pub statement: u8, pub requires_kyc: u8, pub requires_kyb: u8, pub geographically_restricted: u8, pub protocol_screens: u8, pub reviewed_at: ReviewDayV1 }
#[repr(C)] pub struct ReviewDayV1 { pub year: PodU16, pub month: u8, pub day: u8 }
#[repr(C)] pub struct CountryCodeV1 { pub code: [u8; 2] }
```

`IntentDocV1` holds the option flags and each input in borsh: the interface's inputs, then the
implementation's. It names no document. A step passes the interface version and the implementation
version as accounts, and a reader takes the ids from those documents. The header stays, because its
spec version gates which reader reads the intent, and a guard compares a scheduled action with it. Every part of a recipe is a plain field of the fixed
part. A table that the recipe does not use is empty, and the shielded part is zero unless the
recipe is shielded, so a document has one encoding. `const` assertions pin the size of each fixed
part, 167 bytes for an interface and 375 for an implementation, and its offsets.

- `output_amount_mints` holds one `ValueRefV1` for each output: the mint of its `amount` display,
  or source `0`. An `amount` display can name its mint as an address of the addresses table.
- `InterfaceSuggestionsV1` names the labels list that suggests input values (4.5). An
  `InputKindV1` names an input's label kind, or an output's when `input` has bit `0x80` set.
- `InterfaceReadV1` names a read interface at its lowest version, and a range of `ReadInputV1`, each
  bound to an input or a literal (4.21). `InputSourceV1` holds `1` from (the read's index and the
  output's name), `2` default (a `ValueRefV1`), or `3` new.
- A `OutputIntentSourceV1` names a read and its output that holds a stored `execute` (4.21).
- `applies_messages` holds no entry, or one `PoolRefV1` for each `applies` hint. A bound hint holds
  its `u64` bound in `discriminator`, and an extension hint a Token-2022 extension type as a `u16`.
- The account flag `4` marks the stated payer (4.7). The names table holds `NameV1` entries (4.5).
- `output_accounts` says that an output is the address of an account. A static recipe takes the
  value from it. For a program or a remote recipe, the registry checks the value that the builder
  or the endpoint returns.
- `measured_outputs` holds the measurement of each measured output of the interface (4.1).
- `computed_outputs` holds one compute node index for each output of the interface, and is empty
  unless the recipe is a read (4.20). It is a client hint.
- A `ReadBindingV1` names a read of the interface, the lowest version of the implementation that
  serves it, and a range of `read_inputs`, which reuse `ReadInputV1` (4.21). A read binds nothing.
- `AccountKindV1` holds its owner as a `ValueRefV1` of an address or an account. A discriminator, a
  tag, and a kind's name are in the pool (4.5).
- `own_inputs`, `own_input_kinds`, and `own_input_sources` reuse `InputV1`, `InputKindV1`, and
  `InputSourceV1`, whose `read` indexes the read bindings. Value source `11` names an
  implementation input by its place, so a reader requires `n + m` values in an intent.
- A postcondition can name a literal only as its amount, an unsigned integer such as `0`.

| Code | Values |
| :-- | :-- |
| `ValueRefV1` source | `0` none, `1` input, `2` output, `3` payer (`0` fee, `1` rent), `4` account, `5` address, `6` literal, `7` builder bumps, `10` the nested call, `11` implementation input |
| Account flag | `1` writable, `2` signer, `4` stated payer |
| Account source | `1` value, `2` static, `3` PDA, `4` ATA, `5` account bytes |
| Segment source | `1` literal, `2` reference, `3` account bytes |
| `applies` | `1` owner, `2` input present, `3` input absent, `4` input equals, `5` input not equals, `6` input at least, `7` has extension, `8` lacks extension |
| Check | `1` outflow, `2` inflow, `3` `noOtherOutflows`, `4` `invokesOnly`, `5` `delegates`, `6` `noDelegate`, `7` `closes` |
| Measurement | `1` increase, `2` decrease (owner, mint), `3` field (account, owner, offset) |
| Recipe | `1` static, `2` program, `3` remote instructions, `4` remote transaction, `5` shielded, `6` reserved, `7` read, `8` remote outputs |
| Interface flag | `1` read |
| Input flag | `1` signer, `2` optional, `4` no effect, `8` rank higher, `16` rank lower |
| Input source | `1` from, `2` default, `3` new |
| Compute node | `1` value, `2` field, `3` exists, `4` length, `5` rent, `6` add, `7` sub, `8` mulDiv, `9` equals, `10` select, `11` and, `12` or, `13` ensure, `14` lamports |
| Restrictions statement | `0` not stated, `1` stated |
| Restrictions answer | `0` unknown, `1` no, `2` yes |
| Value type | `1` to `10` integers, `11` bool, `12` address, `13` mint, `14` string, `15` bytes, `16` intent output, `17` stated intent input, `0x80` plus a code for an array, and `0x40` on an optional output |

Only a program recipe's builder call can name sources `7` and `10`. The compiler is deterministic:
a decompile and compile gives the same bytes. `intents_spec::limits` holds the limits, and the
compiler and `publish` check each document against it. The compiler's writer fails a document whose
count or offset does not fit its field, so no element of the JSON is dropped without a finding.

| Limit | Value |
| :-- | :-- |
| Document | 10,000 bytes, so a version account fits a 10,240-byte CPI allocation |
| Byte pool, template | 4,096 and 256 bytes |
| Organization name, document name | 64 and 128 bytes |
| Inputs, outputs, postconditions, literals | 32, 32, 16, 32 |
| Reads, read inputs, compute nodes, read bindings, implementation inputs | 8, 32, 64, 8, 8 |
| `applies` hints, keywords | 4, 8 |
| Account kinds, authorities | 4, 8 |
| Discriminator, tag, kind name | 8, 4, and 32 bytes |
| Addresses, accounts, seeds, instructions, segments | 32, 32, 32, 12, 48 |
| Instruction accounts, names | 128, 32 |
| `read` address depth, builder rounds | 4, 4 |
| Circuit sources | 8 |
| Prohibited countries, qualified-only countries | 249 each, the assigned ISO 3166-1 alpha-2 codes |

### 4.10 Registry

The registry is an Anchor v2 program with zero-copy accounts. A program cannot read the genesis
hash, so the build sets the one cluster that a deployment serves: mainnet by default, or devnet or
testnet by feature. `intents-spec` holds the one table of cluster names and hashes. `publish`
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
| `VersionIndexV2` | `"index"`, kind, organization, name hash | Authorities, head, versions, and approved implementations |
| `InterfaceV1`, `ImplementationV1` | Kind seed, organization, name hash, version | Publish slot and the document |
| `BufferV1` | `"buffer"`, writer, a `u32` | A document while it uploads |
| `LabelsV2` | `"labels"`, owner, SHA-256 of the name | The kinds `KindV1 { text: [u8; 31], len }`, then the entries `LabelV1 { address, label: [u8; 30], kind: u8, label_len }` (4.5) |

A stored text that a program validates, such as an organization name, a scope rule, a label or a
kind, starts at a data offset that is a multiple of 8. `core::str::from_utf8` reads 16 bytes in one
step only from such an address, and the runtime places account data at one. So the labels header
holds 3 reserved bytes, the scope defaults header 7, a scope entry 13, and the organization name
comes before its length. A field marked `#[text]` in a `#[derive(Entry)]` struct, and a table start that
`text_offset` computes, fail the build when they leave a multiple of 8.

```rust
#[repr(C)] pub struct VersionEntryV1 { pub version: SemverV1, pub publish_slot: PodU64, pub approved: PodBool, pub removed: PodBool, pub tier: u8, pub released_at: PodU64 }

#[repr(C)]
pub struct VersionIndexV2 {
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
    pub deprecated: PodBool,
    pub replaced_by: Address,
    pub end_of_life: PodU64,
}
```

1. An index ends with two unbounded lists: its sorted version entries, then the addresses of an
   interface's approved implementations, sorted, or an implementation's builder pins. The `u32` byte
   length of the lists stands before them. Discovery needs no `getProgramAccounts`. Each step finds
   its implementation in the approved list by binary search. An index of the earlier
   `VersionIndexV1` kept that list unsorted, so it has another discriminator and does not load.
2. An authority of `Address::default()` means the organization's authority.
3. A version of an implementation is approved when the interface's list holds the implementation
   and the version's `approved` is set. Only the interface's approve authority changes either. An
   `approve` that lists the implementation first clears the `approved` of every other version, so
   a listing revives no earlier approval. An unlisting reads the implementation index only as a key
   in the list, so it works on an index that no longer parses.
4. With `approve_new_versions`, `publish` approves a new version of an approved implementation,
   unless the version's trust tier (4.16) is worse than the highest approved version's. Every
   recipe kind fixes its tier. An approve authority that turns on
   `approve_new_versions` trusts the implementation's publisher to ship later versions with no new
   review. This is an accepted authority.
5. A range resolves to the highest version that is not above the head. A version above the head is
   reachable only by its exact version, so a publisher can test before it moves the head. A range
   skips a removed version. Under a minimum version age, a range also skips a version that is too
   young (4.7.7).
6. `remove` closes a version account and keeps its entry, and `publish` refuses a version that
   exists. So an id names one document forever. `publish` also refuses an interface version when
   the version below or above it in its major is removed, because no document is left to compare it
   with. Each version of a major was thus compared with its neighbours, so all versions of the major,
   live or removed, keep one layout (4.8). Implementations and the limits of scopes rely on that
   layout, and a removal stops neither. A removed version therefore also blocks a backport directly
   next to it. With 1.0.0 and 1.2.0 live and 1.1.0 removed, `publish` refuses 1.0.1 and 1.1.1. To
   replace 1.1.0, a publisher publishes 1.1.1 and then removes 1.1.0. After a removal with no later
   version in the major, the next version is a new major.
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
| `approve`, `unapprove_version`, `unlist` | Interface's approve authority | Approves or unapproves a version, lists the implementation, or takes it off the list |
| `execute` | The signers of the intents | Builds the instructions of each step, runs them, and checks the postconditions (4.6) |
| `check_render_v1` | None | Checks one `execute` call and returns its text. A verifier calls it by CPI (4.7) |
| `check_direct_v1` | None | Checks the calls of a direct op and returns their text. A verifier calls it by CPI (4.7) |
| `build_admin_v1` | None | Builds the registry's administration instructions as a builder (4.10) |
| `set_definition_paused` | Definition pause authority to pause, definition pause admin to pause or unpause | Pauses or unpauses one interface or implementation |
| `set_definition_pause_authority` | Definition pause admin | Replaces the definition pause authority |
| `set_definition_pause_admin` | Registry program upgrade authority | Replaces the definition pause admin |

**Definition pause.** A global pause authority can switch off any interface or implementation
fast, such as a malicious builder. It is separate from each interface's approve authority.

1. Each version index ends its fixed part with a `paused` flag. A published version account never
   changes, so the flag cannot sit on a version. The flag added one byte to `VersionIndexV2`.
2. The upgrade authority calls `initialize_config` once and sets both pause roles.
   The pause admin multisig replaces the pause authority. The upgrade authority replaces the pause admin.
   Both changes preserve every definition pause. A pause has no expiry.
   `set_config` only changes the registry admin and organization gating.
3. `check_indexes` refuses a paused interface or implementation with `DefinitionPaused`. Every intent
   that a check uses passes its two indexes there: its own, and the one of a stored
   `execute`. The stored `execute` checks its own indexes when Squads runs it,
   so a pause after a proposal stops its execution. The check fails closed: an index that does not
   parse refuses.
4. The registry builder builds `registry.setDefinitionPaused` for the pause authority or the pause
   admin.
   The static recipe for `registry.setDefinitionPauseAuthority` 2.0.0 names the pause admin as signer.
   If a pause intent's own document is paused, its signer calls the instruction directly.
5. While a document is paused, every other intent runs, and so does each administration
   instruction that a key signs directly. The service refuses to plan a paused document
   (`paused`), lists `paused` beside the deprecation, and leaves a paused implementation out of
   matches. The planner's simulation fails with `DefinitionPaused`.

A stolen pause authority can pause any definition. It cannot unpause one, so only the pause admin
ends a pause. A stolen pause admin can unpause, and can appoint its own pause authority. If either
role is lost, its replacement can act. Only the upgrade authority can replace a lost pause admin.
Missing or invalid ProgramData prevents pause admin changes.

**Administration as intents.** The `registry.*` interfaces of `solana.org` make each change that an
authority signs an intent: approve, unapprove, set the head, remove, deprecate, clear the
deprecation, set an authority, set the approval policy, and publish. A multisig whose vault holds an
authority proposes the change as a stated intent (4.7). The registry's own `build_admin_v1`
instruction builds each change. Each implementation states its change as the variant tag after the
discriminator. The changes take each document as its id, such as
`solana.org/bpf.program.upgrade@1.1.0`, and derive the accounts from the SHA-256 of that text, so the id in
the message is the document that the change touches. The outputs name what changes: the approved
versions after the change, or the head or the authority that it replaces.

1. `execute` calls these builders by CPI into the registry itself, also when Squads runs a stored
   `execute` (4.7.1).
2. Only `publish` is an intent of an upload. A writer fills the buffer with no authority check. The
   message names the document's id and SHA-256 from the buffer, so a buffer that changes after the
   plan fails `execute`. A missing index is created, with the organization authority as its
   authorities.
3. A build can hold the registry's administration instructions, but no instruction that checks or runs
   intents, such as `execute`.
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
| `token2022.transfer.withTransferFee` | Builder | A Token-2022 mint with a transfer fee config. The message adds `less transfer fee that mint withholds, with no stated minimum received`. |

An extension hint picks the Token-2022 implementation, and `execute` checks it again. A mint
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
| `TransferFeeConfig` | Uses `transferChecked`. The text says that the mint withholds a fee and that it states no minimum received. |
| `NonTransferable`, paused `Pausable`, `InterestBearingConfig`, `ScaledUiAmountConfig` | Refuses |
| `PermanentDelegate` | Transfers as usual. No text names the delegate, which can move or burn the tokens at any time. |

`token.transfer` and `token.transferAll` state no rate and no minimum credit for a mint with a
transfer fee. The fee authority can raise the fee to the whole amount. A caller that needs a
minimum uses `token.netPayment` or `token.paymentAll`, whose guards hold the stated one.

Static recipes, swaps and vault deposits also take a mint with a permanent delegate, interest or a
scaled display amount, and their texts do not say so. A text shows the raw amount with the mint's
decimals. For an interest-bearing or scaled mint, a wallet can show another number.

The service sends from the owner's largest token account. The implementations use the owner's ATA,
because a recipe cannot search accounts by owner.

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

The definitions live in `definitions/<organization>/` as JSON. A person edits the sources,
`organization.json`, `circuits/`, `labels/` and `retired.json` (4.23). A tool writes `compiled/`,
`idls/` and `versions.lock.json`, and the checks refuse a hand edit there. The README of each
organization folder lists the folders and the command that writes each one. Each organization
folder has its own lock, and a program file can read an IDL of another folder by a relative path.
A dot in a name is a folder, and a part of a name is camelCase. An implementation's name is its
protocol, then its product when it has one, then the interface that it implements, such as
`kamino.vault.withdraw` and `jupiter.lend.vault.withdraw`. A protocol that serves one interface
family leaves the family out, such as `squads.v4.propose` and `splToken.transfer`.

The sources are the program files, `programs/<program>/program.json`, and one interface group file
per theme, `interfaces/<theme>.json`, keyed by name. A program file names the IDLs of its programs
in `idls`, a map from a name that the author picks to an Anchor IDL or a Codama v2 tree. A file can
name the IDLs of several programs. `programName` is the first part of the id of each document of
the file. Every reference to an IDL item starts with the name of its IDL, such as
`"instruction": "token.transferChecked"`, `"builder": "orcaBuilder.build_swap_v1"`,
`"accountType": "klend.Reserve"` and `"field": "klend.Reserve.liquidity.mint_pubkey"`. An entry of
the `implementations` map then states only what the IDL does not know: the message, `applies`,
postconditions, and the binding of a shared interface's inputs to the instruction's slots. An entry
with no `implements` compiles to a generated interface, and an entry with a `recipe` is explicit.
The module doc of the compiler's `program` module has the format.

`scripts/refresh-idls.mjs` writes each IDL from outside this repository to
`idls/fetched/<idl>/`, and copies the IDL of each program of this repository to
`idls/built/<idl>/`. Beside each IDL, `source.json` records its origin and the SHA-256 of each file.

Each document has a snapshot at the place of its id below `compiled`, such as
`compiled/implementations/kamino/vault/withdraw.json`.
`intents compile` writes the snapshots and `versions.lock.json`, and the other commands and
programs read the snapshots. A document that states no version takes a computed one: the locked
version while its bytes do not change, and otherwise the next major, minor or patch (design 3.8). The
`index` key holds the registry settings: the authorities, the approval policy, the approvals, and
the deprecation. The compiler skips `index`. The catalog keeps every version, and a range resolves to
the highest version that it covers, in semver order. An organization's labels lists are
`<organization>/labels/<name>.json` (4.5). The registry follows the repository.

| Command | Effect |
| :-- | :-- |
| `intents compile [--check]` | Resolves every program file and interface group file, and writes the snapshots and `versions.lock.json`. `--check` writes nothing and fails on a snapshot that is not current. |
| `intents init <idl> [--name <idl name>]` | Writes a program file that names the IDL in `idls`, with an entry per instruction, or adds the IDL and an entry for each instruction that has none. An instruction with no display text gets a `TODO:` message, which `lint` warns on and `plan` refuses. |
| `intents drift [--rpc <url>]` | Lowers each program file against the current onchain IDL of each IDL that it names, and warns about each document that it changes. It reads only an IDL whose `source.json` fetches from an account or from our build. An IDL from a published file has no onchain origin. |
| `intents landing --from <lock>... [--multisig <address> --member <address> --index <n>] [--program <address> --program-buffer <address> --idl-buffer <address>]` | Prints the staged landing of the documents that changed since the deployed locks. Each `--from` lock names one organization, and the landing plans only the documents of those organizations. With `--multisig`, it reads the registry over `--rpc` and prints the buffer writes and the Squads vault transactions. The stage splits where a vault transaction would go over a v1 limit, and each part turns the approval policies off first. The flip is one vault transaction: it refuses the old heads, upgrades the program, writes its IDL with `SetData`, moves every changed head, and approves. The registry moves a head only to a published version, so the flip fails until the stage has executed. |
| `intents explain <program file> [instruction]` | Prints each resolved document with the origin of each value. |
| `intents lint` | Checks the schema, the round trip, references, encodings, `implements`, version bumps, and approvals. The tree must deploy to an empty registry: the lower bound of each `implements` range and of each read binding is the version that the tree holds. |
| `intents plan` | Prints the steps that make the registry hold the definitions. It refuses a tree that `lint` refuses, a published version whose bytes differ, a version whose implementation index links another interface, and a stale `versions.lock.json`. An approval of a version that `compile` bumped approves the bumped version. Each approval step names the organization that approves, and each retired document that the registry holds gets a deprecation (4.23). |
| `intents apply [--multisig <multisig>]` | Sends those steps. With `--multisig`, each step that needs the authority is a registry intent (4.10) nested in `multisig.propose`, and `--execute` approves and executes it with the keypair. A publish then creates its index, and an approval lists its implementation. A gated organization's creation, an authority move, a deprecation, and a labels change are registry intents too. Only a buffer write needs the writer's key. |
| `intents multisig-create [--member <address>] [--threshold <n>]` | Creates a multisig through `multisig.create` |
| `intents init-registry --admin <key> --pause-authority <key> --pause-admin <address>` | Creates the config, signed by the upgrade authority, once |
| `intents set-organizations-gated on\|off`, `set-registry-admin <key>` `[--multisig <multisig>]` | Changes the config as the admin, or proposes `registry.setOrganizationsGated` or `registry.setAdmin` to the admin vault's multisig |
| `intents prepare <request> --rpc <url>` | Plans a one-step request over RPC, with no service |
| `intents verify <plan>`, `send <plan>` | Renders the plan's message as the signer does, and lists unverified instructions. `send` signs and sends a plan that verifies, compiled as `--version legacy\|0\|1` and `--lookup-table` say. |
| `intents start <request>`, `continue <progress>` (design only) | Runs the loop with no service (4.19) |

An action of the CLI names an interface, such as `multisig.propose`, and the one implementation that
the tree's index approves. Each input that the interface fills from a read takes the read's output,
so the CLI names no protocol. A GitHub workflow will run `lint` and `plan` on each pull request, and
`apply --multisig` on merge. `just e2e` publishes the definitions to a surfpool mainnet fork, then
plans, verifies, and sends every scenario of 4.14 with both the service and the CLI.

### 4.14 Prototype

The repository root holds two Cargo workspaces: `crates/`, the libraries and tools on Agave 4.3,
and `programs/`, with its own `Cargo.lock`, so Anchor v2 never unifies with the service. `spec` and
`engine` are `no_std`, and `planner` and `message` do no IO.

| Crate | Holds |
| :-- | :-- |
| `spec` | The binary documents, views, limits, builder ABI, and cluster table. `no_std`, `bytemuck` only. |
| `compiler`, `engine` | JSON to binary and the lint checks. Binding, account resolution, and instruction building, `no_std` with no heap. |
| `guards`, `planner`, `message` | The guards and their evaluator, `prepare` and the signer's verifier, and transaction messages, with no IO |
| `client`, `verifier-wasm` | The planner and verifier over RPC, and the verifier as WebAssembly for `packages/intents-verifier` |
| `chain`, `service` | The account cache, its subscriptions, LiteSVM, and RPC counters, and the JSON API over them |
| `cli`, `registry-client` | The CLI, and the registry's instructions and views without Anchor |

**Scenarios.** Each lands in the e2e with every onchain check that its tier allows.

| Interface | Implementations | Recipe |
| :-- | :-- | :-- |
| `token.transfer` | `system.token.transfer`, `splToken.transfer`, `token2022.transfer` | static, builder |
| `vault.deposit`, `vault.withdraw` | `kamino-*` | builder |
| `vault.deposit`, `vault.withdraw` | `ondo.usdy.vault.*`, through an adapter of Jupiter swaps (4.16) | remote, tier 2 |
| `vault.deposit`, `vault.withdraw` | `jupiter-lend-*` | static |
| `vault.deposit`, `vault.withdraw`, `vault.requestWithdrawal`, `vault.cancelRequest` | `hastra-*` | static |
| `vault.requestDeposit` | `testProvider.vault.requestDeposit`, as legacy, v0 with a lookup table, and v1 | remote, tier 3 |
| `token.transfer`, `private.shield`, `private.unshield` | `privacyRings.token.transfer`, `privacyRings.private.shield`, `privacyRings.private.unshield` | shielded, tier 2 |
| `token.balance`, `vault.position`, `vault.list` | `splToken.balance`, `token2022.balance`, `kamino.vault.position`, `kamino.lend.vault.position`, `kamino.vault.list` | read: static, builder, remote (4.20) |
| `stake.liquid.value`, `stake.list`, `multisig.state`, `multisig.proposals` | `marinade.liquid.value`, `splStakePool.liquid.value`, `stakeProgram.list`, `squads.v4.state`, `squads.v4.proposals` | read: static, builder (4.20) |

**Service.** `intents-service --rpc <url>` serves each registry document as definition JSON
decompiled from its bytes. A list reads the registry listing that the service keeps (4.4), and one
index or version reads only its derived addresses. With `--allow-tamper`, it honors the playground's tamper
switch. The playground's keys are in `intents-local-wallet`, which only the page and the e2e
call. It builds, proves, records, checks, signs, and sends Privacy Rings spends.

The service separates HTTP controllers, Serde request contracts, shared HTTP middleware, and service operations.
`tooling/service/README.md` describes the source layout. Each controller declares its routes and their fixed RPC budgets.
Shared middleware records metrics and enforces those budgets. Response serialization reads the current request's RPC counters.
Progress version 3 stores one attempt per step and exact document versions for each step and recovery. The service reads confirmed transaction history before it returns settled outputs.
Malformed HTTP field types return `400 invalidRequest`. Compiler diagnostics retain `422 invalidIntent` and JSON pointers.
Registry-defined inputs remain JSON. Metrics include deserialization failures and use fixed route names without request data.

| Route | Body | Returns |
| :-- | :-- | :-- |
| `GET /v1/registry` | | The scope defaults, and every organization, interface, and implementation. Each implementation holds its `programName` and its `restrictions`. |
| `GET /v1/organizations`, `/v1/interfaces`, `/v1/implementations`, `/v1/circuits` | | Every one of that kind |
| `GET /v1/organizations/{name}` | | What one organization publishes, whether the scope defaults allow it, and its profile (4.23) |
| `GET /v1/{interfaces\|implementations\|circuits}/{organization}/{name}` | | One index: its head, versions, authorities, and deprecation |
| `GET /v1/{interfaces\|implementations\|circuits}/{organization}/{name}/versions/{version}` | | One version, with its document |
| `GET /v1/interfaces/{organization}/{name}/implementations` | | The interface's implementations, each with its approval |
| `POST /v1/interfaces/{organization}/{name}/versions/{version}/matches` | `{ inputs, payers, all }` | Each implementation, with its status and deprecation, and for one that applies the inputs with each amount in base units |
| `POST /v1/intents`, `POST /v1/intents/continue` | A plan request, or `{ progress, signatures?, built? }` | `{ progress, steps, next, pendingUntil }` and the RPC calls (4.19). The first answer adds `warnings`. |
| `POST /v1/verify` | A message or a transaction of any version, and the plan's message | What the transaction proves |
| `POST /v1/read` | `{ interface, implementation, inputs, allowUnapproved?, funder? }` | A read's outputs, rendered and in borsh, and the RPC calls (4.20) |
| `POST /v1/reads` | `{ reads: [{ interface, implementation?, inputs, allowUnapproved? }], funder? }`, at most 100 reads | Each read's answer as `POST /v1/read` gives it, or `{ error }`, in order, and the RPC calls of the batch (4.20) |
| `POST /v1/landed` | `{ signature, plan }` | Each intent's measured outputs, or `notFoundYet` (4.1) |
| `GET /v1/labels/{organization}/{name}`, `GET /v1/labels/book/{owner}` | | A list's or a book's entries (4.5) |
| `GET /v1/wallets/{address}/history` | `?before, limit, lists` | The wallet's landed transactions, each intent with its signed text and its display. A vote's display renders its stored intent's display. |
| `/v1/intents/prover/*` | The Privacy Rings prover's API | The service's prover's answer (4.17) |
| `GET /metrics` | | Requests, RPC calls, and cache reads |

**Playground.** `apps/intents-playground` explores the registry against a local surfnet, and is
never deployed. It verifies each plan with `@intents/verifier` in the browser before it sends.
Two switches show the checks: a malicious remote endpoint, which the assertions refuse, and a
tampered plan, which the registry refuses onchain.

A plan can hold several intents. An amount field then lists the outputs of the earlier intents that
it can read (`packages/intents-command/src/chain.ts`). The wallet does the same with a next step:
`send received usdc to bob` after a swap. Both show the reference as the amount, and the estimate
apart from it with the label "Estimate".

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

1. A request bounds only what leaves the owner, and never promises an inflow that settles later. Its
   message says who settles, by when, and how to cancel.
2. `delegates { from, mint, to, max }` lets `to` take at most `max` from the owner's accounts of
   the mint, the one authority change that rule 3 of 4.5 allows. `noDelegate { from, mint }` states
   that no delegate remains. The registry checks both.
3. An implementation pins where the money goes, such as WisdomTree's standing wallet for each fund
   and currency. A new wallet is a new version, which the approve authority approves.
4. A claim that waits for the settlement is a separate intent. The wallet offers
   `vault.cancelRequest` while a request is open (4.19).

Hastra's implementations are static, at tier 1. Its operator pays a redemption with no deadline, and
the owner can cancel until then. A par redemption is one plan of two intents: an unstake from PRIME
to wYLDS, then a `vault.requestWithdrawal` of that wYLDS. Hastra's program makes the owner pay the
request account's rent, so those plans name the owner as the rent payer.

### 4.16 Remote recipes and trust tiers

A remote implementation names an endpoint. The request is `{ spec: "intents-remote@1",
interface, implementation, inputs, payers, priorityFeeLamports }`. The answer is one of two forms:

```json
{ "kind": "instructions", "instructions": [ … ], "outputs": { … } }
{ "kind": "transaction", "transaction": "<base64 wire transaction>" }
```

An adapter wraps a provider that does not implement the protocol, and holds the provider's
credentials. The service and the signer check what it returns.

**Instructions** get the registry's guards, and `execute` checks each program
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

1. It is the step's only intent, with no `execute` and no assertions.
2. It is legacy, v0, or v1. The verifier reads a v0 transaction's lookup tables.
3. The provider signs only for an account that the implementation lists, or a new account, and
   never for a payer or a signer input.
4. The fee payer is the request's. The priority fee is at most the request's.
5. The provider picks the blockhash, so a slow signer can miss it.
6. The signer's verifier plans the request again, with the provider's transaction as the answer,
   and checks every postcondition and payer rule in a new simulation.

| Tier | Recipes | Proves |
| :-- | :-- | :-- |
| 1 | Static, program | `execute` builds the instructions and checks the postconditions |
| 2 | Remote instructions, shielded | `execute` checks the postconditions and limits the programs |
| 3 | Remote transaction | Only a simulation, by the service and by the signer |

`prepare` refuses a tier 3 implementation unless the request sets `"delivery": "builtOnly"`.

**Transport.** The service and the client call an endpoint through one transport. It follows no
redirect and no proxy, reads at most 2 MiB of an answer, and stops after 45 seconds. An endpoint's
error text reaches the caller cut to 256 characters. The operator's policy decides what an endpoint
may be, and a document never does:

- `public`: `https` at a host name. The transport connects only to the name's public addresses, so
  a name cannot reach loopback, private, or link-local addresses.
- `local`: public HTTPS and the loopback origins in `INTENTS_PROVIDER_ORIGINS`.

The service uses `public` unless `--endpoints local` enables configured loopback origins.
The CLI uses `INTENTS_PROVIDER_ORIGINS` to enable those origins.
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

**The rule.** A new private feature is JSON. It changes the intents ring program only when it needs
public behavior of its own. It changes the host, the client's wallet or custody, only when the
protocol changes what the owner signs, or a proof uses a new proof system. The host holds the keys,
the statement check, the signing rules, the signature, and a verifier for each proof system. A
circuit never changes in place: a new circuit is a new pin.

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
cached keys, and then it sees the spend. Either way the host signs, and the service cannot move
funds.

A service that proved a spend saw the owner's nullifier secret, one key for each owner. With it, the
service can tell when the notes that it saw, such as the change, are spent later. Notes that it
never saw stay private. Finding notes, choosing blindings, checking the proof, and the signature
never leave the host. The service's prover runs at most four proofs at once, and answers 503 with
`Retry-After` when all four run. It keeps no witness (6). An attested enclave can later hold this
trust in place of the operators of the service.

**The intents ring program.** This program is an experiment. It builds against a pinned revision of
the crates, whose registry checks instructions that a program passes by CPI. The registry of this
revision has no such instruction (`experiments/README.md`).

The program runs any registry implementation for a shielded owner, and
keeps no state for any owner. A user's position is a note of the vault's share mint. A buffer PDA
holds the program's float of each mint and runs every inner intent:

```
execute { spend, check }
```

1. The spend's withdrawal pays the asset to the buffer, and its deposit pays `minShares` from the
   float into a new note of the owner. The pool settles both legs inside `ring_transact`, so the
   float pays first.
2. The inner intent of `check`, such as a vault deposit, runs as the buffer under the registry's
   checks. Its `minShares` postcondition refills what the note took.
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
of 0.01 of its token, and the float keeps the remainder, a fee to the operator of at most one grid
step for each leg that the message shows. Notes split and merge privately, so an entry and an exit
need not match. Hiding each user's amount needs a batch with a ZK app circuit, which is not built.

**What a protocol needs.** No program code: implementations of `vault.deposit` and
`vault.withdraw`, a pool SPL interface for the share mint, and a float. The pool accepts Token and
Token-2022 mints whose extensions are only interest-bearing, metadata, group, scaled UI amount,
confidential transfer, or transfer fee. Transfer fees are not tested. A position that is not a
fungible token, such as a lending obligation, a position NFT, or a stake account, cannot be a note.
A request interface cannot refill the float in the same call.

A private deposit and its withdrawal on a mainnet fork, with every check on
(`experiments/private-bunker/private-earn-spike.md`):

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

**A bunker's private spends.** A public bunker transaction shows its intent, so a
circuit checks the owner's signature of a text that names private amounts. The circuits are in
`circuits`. The intents ring program runs them behind its `private` feature, off by default.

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
that `programs/tools/zolana-artifacts.json` pins, and the `spr-*` 0.10.0 crates. The ring program,
the circuits and the spike are in `experiments/private-bunker`, in workspaces of their own, so no
build of the repository compiles them.

1. The `shielded` recipe (kind 5) stores its notes, deposits, and withdrawals as pool
   instructions, in that order, so a static recipe's account sources and segments apply to them.
   Its `ShieldedV1` holds the protocol, the counts, and the circuit's id, which is
   `chewing.glass/privacyRings.confidential@1.0.0` for every Privacy Rings recipe.
2. `token.transfer`, `private.shield`, and `private.unshield` have Privacy Rings implementations for
   SOL and SPL tokens. A mint needs its SPL interface in the pool. Before an SPL withdrawal, the
   wallet creates the recipient's ATA idempotently, and the rent payer pays. The planner and the
   verifier accept only that instruction, once for each withdrawal, under Token or Token-2022.
3. The planner resolves the statement and returns a `build` (5, "Keys"). It places the pool
   instruction that comes back in `built` in the `supplied` field of the step, at tier 2.
   One `built` answers the plan, so a plan with a shielded intent holds no other remote or shielded
   intent.
4. The wallet proves through its own prover or the service's, checks the circuit's key set and each
   key's SHA-256, and verifies the proof.
5. A shielded intent's private inputs, which only its notes read, such as a private transfer's mint
   and amount, never go onchain. `execute` gets the intent with each one blanked, and the
   planner and the registry skip each guarantee and `applies` hint that reads one. A signer's
   verifier renders the message from the whole intent in the plan, whose blanking gives the onchain
   bytes.
6. The wallet verifies every transaction before it signs. It refuses a pool instruction outside a
   shielded intent's built instructions, and an instruction in no segment unless the caller lists
   it. It signs a pool instruction once, and only when it built that whole instruction from exactly
   the statement that the verifier reports. A browser verifier cannot check the notes.

### 4.18 Coverage of the platform modules (design only)

| Module | Interfaces and recipes | Missing |
| :-- | :-- | :-- |
| Recurring payments | `subscription.authorize` and `subscription.collect`, through a builder that resolves the transfer-hook accounts. A cron prepares each collection. | A `delegates` postcondition with no limit, for an approval of `u64::MAX`, which the message calls "unlimited" |
| Compliance | The restrictions hint of each implementation (4.22). Screening is off-chain, and a policy can refuse a `prepare`. | A wallet that gates by region |
| Issuance | `token.create`, `mint`, `burn`, `freeze`, `pause`, `seize`, `setAuthority`, and list changes, through a Token-2022 builder, with the new mint as a `builder` signer | Postconditions on mint supply, authority changes, freeze, and pause |
| Earn | The vault interfaces of 4.14 | A Veda implementation. A split swap is several independent intents (4.19). |
| DvP | `dvp.create`, `fund`, and `settle` as independent intents, with `cancel` and `reclaim` as ordinary intents. Settlement asserts both parties' balances. | A `settle` that anyone submits |
| Private Channels | Intents on L1 and on the channel chain, a cluster with its own genesis hash. The operator's release is async settlement. | The registry on the channel chain, and RPC that sends the gateway's token |
| Helius Rings | `shielded` implementations, and the intents ring program (4.17) | The private intents of section 10 |

Token-2022 confidential transfers fit as Rings do: the client checks the encrypted amounts before
it signs. Their proofs usually take several transactions, which is not designed.

The model also lacks a registry and authenticated RPC on each other cluster. Schedules and
policies stay outside the model, and call `prepare`.

### 4.19 Progress

The protocol has no flow recipe. Recipe code `6` is reserved, and a reader refuses it. An
operation of several transactions is several independent intents, and the wallet orders them. A
private send from public funds is `private.shield`, then `privacyRings.token.transfer` after the
note lands (4.17). A Hastra redemption is `vault.requestWithdrawal`, and `vault.cancelRequest`
while the request is open. Each intent is fully verified as its own transaction. A stop between
them leaves the funds in the owner's own accounts or notes.

A Vector flow is a different thing. It is several intents of one request that one text signs, and
each intent is one step of the same `execute` (4.7).

A request has one step, named `1`. The service runs it with the loop of 4.1: the caller keeps
`progress` and follows `next` until `done`.

**In flight.** `progress` keeps each planned transaction until it lands or expires, and
`continue` returns that same transaction in the meantime. So a step lands at most once, whoever
signs or sends it. After it expires, the step plans again only when the cluster's record shows
that its signature did not land. With no signature, `continue` refuses with `signatureNeeded`.
A plan of instructions alone needs the signature of the transaction that the caller compiled.

**Pinned versions.** The request pins every implementation version when it first plans. An
unapproved or removed version stops the request.

**Packing.** The planner packs a request's intents into as few transactions as fit, in order, with
each segment whole. Each transaction has one `execute` with a step for each intent. `land` is `inOrder`: the caller sends
each transaction after the one before it lands.

**`progress`.** A JSON record of what the chain cannot show about the request. Each answer replaces
it whole, and the caller never edits it. Its fields are public.

```json
{
  "v": 3,
  "request": { "spec": "intents@1", "kind": "plan", "payers": { "…": "…" }, "intents": [{ "…": "…" }] },
  "pins": {
    "request": [{ "interface": "solana.org/token.transfer@1.1.0",
                  "implementation": "chewing.glass/privacyRings.token.transfer@1.1.2" }]
  },
  "steps": {
    "1": { "attempt": { "state": "transaction", "value": {
      "step": { "…": "the sign step, as next returned it" }, "expires": { "blockHeight": 289104452 }, "signatures": ["5Kd…"] } } }
  },
  "execution": { "type": "wallet" }
}
```

| Part | Holds | For |
| :-- | :-- | :-- |
| `request` | The plan request | What the request does |
| `pins` | The exact versions of the request's documents | Pinned versions |
| `steps.*.attempt` | `empty`, `awaitingText` (a bunker text that waits for its owner's signature), or `transaction`: the step's sign step, its expiry, and the signatures that the caller sent, until it lands or expires | In flight |
| `wallet`, `execution` | The wallet that the request names, and whether the caller or a relay sends | The service resolves the signer from the chain again on each call |

It holds no key, secret, or note plaintext, and no one signs it. A changed value can stall or
repeat the caller's own request, and every step still plans from the chain and passes the signer's
verifier.

**API.** The service keeps no request state. Each `next`:

```json
{ "kind": "build", "step": "1", "spend": { "protocol": "privacy-rings", "circuit": { "…": "…" }, "spender": "…", "notes": [{ "owner": "…", "asset": "…", "amount": "250000000", "data": "" }], "deposits": [], "withdrawals": [], "pool": "…", "feePayer": "…", "rentPayer": "…" } }
{ "kind": "sign", "land": "inOrder", "steps": [{ "signs": "transaction", "message": "…", "transaction": { "…": "…" } }] }
{ "kind": "wait", "step": "1", "until": { "landed": ["5Kd…"], "expires": { "blockHeight": "289104452" } }, "message": "…", "checkAfter": "2026-11-14T20:00:00Z" }
{ "kind": "done", "message": "every step landed" }
```

A `wait`'s `until` holds the signatures of the step in flight. `pendingUntil` is the latest block
height at which a planned step can land.

**Continuity.** The last `progress` alone continues the request. Without it, the caller loses no
funds. The caller waits until `pendingUntil` before it starts the same operation again, so that an
old planned transaction cannot land beside a new one. `@intents/client` keeps `progress` in a store
that the caller chooses.

### 4.20 Reads

A read interface states inputs and outputs and builds no instructions. A caller uses one before it
writes, such as for its shares before a withdrawal. The registry holds point reads, and lists of
addresses that a builder derives, such as a multisig's last 20 proposals or an owner's stake seeds.
Any other list comes from an endpoint, because a recipe never calls `getProgramAccounts`.

```json
{ "spec": "intents@1", "kind": "interface", "id": "solana.org/token.balance", "version": "1.0.0", "read": true,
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
| Program read | A builder instruction, such as `read_position_v1`, run in staged simulations over its `MoreAccounts` rounds | `kamino.vault.position` returns the shares, their value in the asset, and both mints. `squads.v4.proposals` lists the open proposals among the last 20 and states the first index of that window. A row that it cannot read is listed as unknown. `squads.v4.proposals` does not show the transactions of a batch. `stakeProgram.list` lists stake accounts. |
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
| `{ "lamports": "{accounts.stakeAccount}" }` | The lamports of the account, or `0` when it does not exist |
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
to render its message. For each `bytes[]` output, `storedIntents` lists the intent of each stored
`execute`, and `null` for a value of another form.

**Batches.** `POST /v1/reads` runs up to 100 reads in one request. A read without an
`implementation` takes the one approved implementation whose `applies` checks hold for its inputs.
When none applies, its answer is the error `noImplementation`, and when more than one applies, the
error `ambiguousImplementation`. The batch loads its documents in three calls: the indexes that the
reads name, the approved implementation indexes, and then the versions with their organizations.
The reads then run in rounds over one account map. Each round fetches the accounts of every read,
every `applies` check, and every builder simulation together, in one `getMultipleAccounts` for each
100 addresses. So the batch fetches no account twice. A read's own error fails only that read.

**Trust.** A read proves nothing onchain, and the reader checks only that each output is a value of
its type. An endpoint's list is advisory. A write bounds what it moves with its own postconditions,
so a wrong read can make a plan fail, and cannot make it move more. `prepare` and
`execute` refuse a read interface. For the approval rule of 4.10, a static or program read is
tier 1, and an endpoint is tier 3.

Measured outputs (4.1) are advisory in the same way. They read the RPC's
transaction history, which is offchain, so they prove nothing onchain, and each step's
postconditions still bound what it moves.

**RPC.** A read takes one `getMultipleAccounts` for the version indexes. A static read then takes
one more for the accounts and the input mints, so a cold `token.balance` is 2 calls. A program read
adds the accounts of each builder round and the output mints: 6 calls for `kamino.vault.position`.
With the version indexes cached, `multisig.state`, `multisig.proposals`, `stake.list`,
`vault.position` of a Kamino Lend reserve, and `stake.liquid.value` each take 2 calls.
`multisig.storedIntent` takes 1 call with the stated intent's documents cached. Cold, the documents
and their organizations take 1 more call.

**An `intent` output of a read.** `multisig.storedIntent` returns the intent of a stored `execute`
and the instruction data of that `execute`, so a client can show the intent and state the data in a
vote. The read is advisory. The registry compares the stated data with the hash that the vote's
builder reads from the chain (4.7).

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
"reads": [{ "name": "quote", "interface": "solana.org/token.swap.quote@^1",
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
3. `new`: the client makes a fresh key for the input. Only a signer address takes it. The compiled
   interface carries it, and the registry reads it: such an input is a new account, not a wallet
   (4.5).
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
"implements": "solana.org/token.create@^3.1",
"reads": { "quote": "solana.org/token2022.create.quote@^1" }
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

**Output intent sources.** An `intent` output names where its stored `execute` comes from: a `bytes`
output of a read. An `intent[]` output takes a `bytes[]` output, with one `execute` for each position
and empty bytes for a stored message of another form. Each `execute` is the addresses of its step's
two version accounts, then its instruction data (`intents_spec::Versioned`), and so is each entry of
a request's `storedExecutes`. The implementation binds the read as it binds
any read. The service runs the read for an intent that holds no `storedExecutes`. The registry
compares each call with the output, so a wrong read fails the plan. The service takes it only from a
read of an approved implementation.

```json
{ "name": "transaction", "type": "intent", "from": "{reads.stored.outputs.execute}" }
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
  { "value": "ephemeral_signer", "encoding": "utf8" }] }, "first": "0" }
```

**Implementation inputs.** An implementation declares inputs of its own, which only it reads, such
as the pool of an Orca swap. Each one is optional, and the implementation's message prints it, so
the signed text names the value. `Implementation::parse_for` checks the message, so the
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

In a program file, an entry declares an implementation input in its `inputs` map: the value is the
declaration as an object, and its `slot` binds the input to the instruction, such as
`"pool": { "slot": "data.args.pool", "type": "address", "optional": true, "labelKind": "pool", "from": "{reads.route.outputs.pool}" }`.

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

### 4.22 Restrictions

An implementation can state region and compliance restrictions as a client hint, in the vocabulary
of the Earn API of the Solana Developer Platform. The hint is on the implementation, because a
deposit and a withdraw of one product are separate implementations and their terms can differ.
An interface states none, and the compiler refuses the key there.

```json
"restrictions": {
  "prohibited": ["US"],
  "qualifiedOnly": ["GB"],
  "requiresKyc": null,
  "requiresKyb": null,
  "geographicallyRestricted": true,
  "protocolScreens": null,
  "termsUrl": "https://example.com/terms",
  "reviewedAt": "2026-11-30"
}
```

- `prohibited` and `qualifiedOnly` are deny-lists of ISO 3166-1 alpha-2 codes in upper case. A
  code names a whole country. Terms that bar a region of a country put the whole country on the
  list. The compiler sorts each list and drops a repeated code.
- Each answer is `true`, `false` or `null`, and `null` is unknown. `protocolScreens` means that the
  protocol refuses users that are not eligible, so the lists are not the gate.
- `termsUrl` is an HTTPS URL or absent. `reviewedAt` is the day that the publisher last read the
  terms. `lint` warns when it is more than 180 days old.
- `"notStated"` in place of the object means that the publisher states nothing. It is the default
  and the zero value of the hint. It never means "no restrictions". A document with no
  restrictions states an object with `geographicallyRestricted: false` and empty lists. The
  decompiler always writes the key, so an author sees it.
- The SDP values map with no loss: `unreviewed` is `"notStated"`, `provider_terms` is an object
  with `termsUrl`, and `provider_screens` is an object with `protocolScreens: true`.

A program file can state named sets once under `restrictions`. An entry names a set, adds to one
with `{ "use": "<set>", ... }`, states its own object, or states `"notStated"`. An addition adds
countries and tightens answers, and the compiler refuses one that loosens an answer. No entry
takes a set by default. The stored document holds the resolved values.

**Trust.** The organization that publishes the document asserts the restrictions. Nothing checks
them against the terms, and the registry checks nothing in them. They are not in the text that
the owner signs. The registry treats the hint as opaque bytes, and `hints.rs` checks it off chain.

**Versions.** A change to the restrictions alone is a patch. The service returns the restrictions
of the version that it evaluates, and the restrictions of the newest published version when that
is another version. A client applies the stricter of the two: the union of the lists, and a
restrictive answer over an unknown or a permissive one. So a tightening applies at once, and a
loosening waits until the new version is approved and old enough for the wallet.

**Location.** A client compares the restrictions with what it knows of the user on the device. The
user's location never goes to the service or to the chain.

**Money out.** A client never blocks a withdraw, an exit or a cancel by these restrictions. It can
warn. A user must always be able to take funds out.

### 4.23 Organizations

An organization publishes documents under its name, and a scope allows an organization with
`org:<name>` (4.7.2). The tree holds three organizations:

| Organization | Holds | Devnet |
| :-- | :-- | :-- |
| `solana.org` | The core Solana definitions, the interfaces that several providers implement, and the definitions of the system itself | Published |
| `chewing.glass` | The implementations of protocols that have a team, and the interfaces that only one of those protocols implements | Published |
| `ore.com` | ORE | Not published |

**The split.** The rule is the owner's:

- An interface that several providers implement goes in `solana.org`, such as `vault.deposit`,
  `vault.withdraw`, `token.swap` with its quote and route, `liquidity.*` and `stake.liquid.*`.
  The core interfaces go there too: token, stake, program, multisig, bunker, scope, guard,
  labels, registry and vector.
- An interface that only one protocol implements follows that protocol, such as `token.launch`,
  `token.privatePayment`, `collectible.*` and `private.*`.
- An implementation goes in `chewing.glass` when an active protocol team exists that can publish
  it later under its own domain: Orca, Kamino, Jupiter, Ondo, Hastra, Marinade, pump.fun,
  Metaplex, Privacy Rings and the test provider. Otherwise it goes in `solana.org`: System, SPL
  Token, Token-2022, the Stake program, the SPL stake pool, the BPF loader, Program Metadata,
  Vector, the registry's own definitions and the scope guard.
- Squads is immutable, so `multisig.*` and the Squads implementations go in `solana.org`.
- A program file follows its implementations, and a labels list follows its use. `assets` is in
  `solana.org`.

**Scope defaults.** Each cluster's scope defaults are `["org:solana.org"]`
(`Cluster::scope_default_rules`). A new bunker can then send, receive, stake, manage its labels and
its scope, migrate and close. An action of `chewing.glass` needs one signed `scope.widen` that adds
`org:chewing.glass`. `GET /v1/registry` returns the defaults as `scopeDefaults`.

**Approval across organizations.** A scope allows an implementation by the organization that
publishes it, not by its interface's organization. The interface's approve authority approves it
(4.10), so `chewing.glass/kamino.vault.deposit` needs both `org:chewing.glass` in the scope and the
approval of `solana.org`. The approvals stay in the interface's `index.approvals`, keyed by the
implementation's id. `plan` names the approving organization in each approval step. A run of one
organization leaves out the approval of a version that the registry does not hold, and a later run
of the interface's organization approves it.

**Authorities on devnet.** An organization takes the authority of its `organization.json` and of
`devnet/organizations/<name>.json`, and without either file the key that runs `apply`. On devnet the
ship key owns both organizations, so one `apply` publishes both and approves across them. The
registry gates the creation of an organization to its admin (section 9, gate 9), and on devnet the
admin is the ship key, so `apply` creates `solana.org` as its first step. `ORGANIZATIONS` in
`devnet/definitions.mjs` names the organizations that devnet publishes. `ore.com` stays out until
that list names it.

**Retiring a document.** `<organization>/retired.json` names the documents that left the tree:

```json
{
  "interfaces": {
    "chewing.glass/token.transfer": { "replacedBy": "solana.org/token.transfer" }
  },
  "implementations": ["chewing.glass/splToken.transfer"]
}
```

`plan` deprecates each retired document whose index the registry holds, with the registry's
deprecation (4.10). A retired interface names its replacement once the registry holds it or the
plan publishes it. An implementation names none, because the registry takes only a replacement of
the same interface. `lint` refuses a retired id that the tree still holds, an id of another
organization, and a replacement that is not another interface of the tree. A deprecated version
stays published, so an intent that names an old id still runs until its publisher removes the
version. `chewing.glass/retired.json` names every document that moved to `solana.org`.

The registry links an implementation index to the interface index of its first version (4.10). So
an implementation that stays in `chewing.glass` cannot publish a version of a moved interface under
its old index, and `plan` refuses such a version before any transaction. On a registry that holds
the old copies, each such implementation needs a new name, or the registry needs fresh state.

**Profile.** An organization can publish
`https://<organization>/.well-known/intents-organization.json`:

```json
{
  "name": "Example",
  "description": "What the organization publishes.",
  "url": "https://example.com",
  "authority": "<the organization authority>",
  "programs": { "kamino": "Kamino" }
}
```

`GET /v1/organizations/{name}` returns the profile with what the organization publishes, its
restrictions and whether the scope defaults allow it. The profile is `confirmed` only when its
`authority` is the organization's authority onchain. `--organization-profiles` states profiles in
place of the fetch, as the devnet service does, because devnet's organizations host no file. Such
a profile has `source: "service"`. A client shows a profile as the organization's own words.

**Threat model of the profile fetch.** An organization name is not checked onchain, so the fetch
treats it as untrusted input.

| Threat | Control |
| :-- | :-- |
| A name that reaches this machine or its network, such as `localhost`, an IP literal or a private name | The service fetches only a plain public DNS name of two labels or more, with no IP literal and no local or reserved top label. The transport connects only to the public addresses of the name, so a name that resolves to a private address is refused. |
| A redirect to another host | The transport follows no redirect, and a redirect status is a failed fetch. |
| A large or slow answer | The fetch waits 3 seconds and reads at most 16 KiB. |
| A request that makes the service fetch many hosts | The service fetches only an organization that the registry holds. The cache holds 512 organizations, a profile for 10 minutes and an absent one for 2 minutes. |
| A profile that lies about its organization | `confirmed` is true only when the profile's authority is the onchain authority. A client shows any profile as the organization's own words, and never as a check of the documents. |
| Text that misleads in a page | Each text is at most 280 characters with no control character, and the URL is HTTPS. A client escapes the text. |
| The host fails, lies, goes stale or disappears | A failed fetch is no error: the profile is absent. A stale profile serves for 10 minutes at most. Nothing onchain or in a signed text reads the profile. |

## 5. Security

_SDLC §2 · §3.1 · §11_

**Tier: Critical** for production and for changes to authorization, onchain logic, or fund movement.
Builders and `execute` decide fund movements. Section 9 lists the production gates.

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
    VI[execute]
    BLD[Builders, under CPI]
  end
  CALLER[Caller] -->|intent| SVC
  REM -->|result| SVC
  SRPC --> SVC
  REG -->|documents, simulated builders| SVC
  SVC -->|"sign: the transaction and its message"| VER
  SVC -->|"build: a shielded statement, through the caller"| WAL
  WAL -->|"built spend, through the caller"| SVC
  WAL -.->|"a spend's private inputs, to prove it"| PRV
  REG -->|documents| VRPC
  VRPC --> VER
  VER -->|"message rendered from the transaction, unverified instructions listed"| SIGN
  SIGN -->|signed transaction| VI
  VI -->|"gets the instructions and runs them"| BLD
  VI -->|"reads the documents"| REG
```

**Fail closed.** A dependency that fails, lies, or goes stale stops the transaction. The service
cannot make a signer approve what the message does not say, so the worst case of an outage is
denial of service.

| Dependency | Fails or disappears | Lies or goes stale | Recovery |
| :-- | :-- | :-- | :-- |
| Intent service | No plans | `execute` refuses a false plan | The Rust client plans over any RPC |
| The service's RPC | No plans | A false or stale account builds a transaction that fails onchain | Another RPC |
| Remote endpoint | That implementation cannot plan | Tier 2: the assertions refuse anything outside the postconditions. It can change accounts of unknown kinds (4.16). Tier 3: only the simulation checks it. | Another implementation |
| Builder | That implementation cannot plan | Instructions within the postconditions, and a false output | Another implementation |
| Builder or target program upgrade | The builder cannot plan or run | A pinned builder slot mismatch stops execution before the builder runs. An unpinned builder or another target can change behavior within the postconditions. | Pause or unapprove the old implementation. Publish a new version and explicitly approve its reviewed deployment. |
| Registry program | No plans | A bug in `execute` can pass a transaction that breaks a guarantee | An audit, and a multisig upgrade authority |
| Registry admin | No new organizations | A stolen admin can create organizations for free names, or open creation, and cannot change an existing one | A multisig admin, or a program upgrade |
| The caller's wallet or custody (4.17) | No shielded step plans | It can build another statement. The pool limit and the assertions bound it, and its signer refuses a statement that the intent does not require. | Another wallet of the owner |
| The prover, the host's or the service's (4.17) | No spend is proved | A false proof fails the host's check against the pool's verifying key. The service's prover sees the spend. | The other prover |
| Privacy Rings: the pool, its circuits, and its proving keys (4.17) | No shielded step lands | A changed key set fails the circuit pin. A forged setup can mint, which is trust in Helius's setup and upgrade authority. | None. Public intents still run. |
| The caller's `progress` value | The caller cannot continue | A changed value stalls or repeats the caller's request | A new request, after `pendingUntil` |
| The signer's RPC | The signer cannot verify, so it does not sign | A non-Bunker verifier compares cluster and verification account data from two providers. A mismatch stops signing. Two providers that agree on false data can change the text. | Restore service from independent providers that agree on the chain and verification accounts. |

**Where trust remains.** The intent service alone reaches none of these.

1. The non-Bunker signer's two independent RPC providers, for the message text.
2. Each builder and the upgrade authority of each unpinned builder, within the postconditions.
   A pin binds a deployment slot. A new pin trusts the reviewed deployment at that slot.
3. The code of `execute` and its guards (`intents-guards`).
4. Outputs, which trust the recipe.
5. Tier 3, and an intent with the onchain checks off, which only the simulation checks. The
   message says so.

**Builder upgrade control.** The approve authority can set one builder pin per published
implementation version. `set_builder_pin` records the reviewed loader-v3 program and its slot.
`intents plan` lists a pin for each approved `runs: direct` version whose recipe calls a builder,
because the registry refuses such a call without one. The pin names the slot that the cluster runs,
so the reviewer of the plan compares that slot with the reviewed deployment. `intents apply` sends it
with the authority's key. No registry interface covers it, so a multisig cannot propose it yet.
The planner includes the loader's ProgramData account in verified execution. Each builder call
checks the program, its ProgramData account, and the active deployment slot before CPI.
A missing or invalid account fails the call. A new deployment requires a new implementation
version, review, pin, and explicit approval. The existing version keeps its pin after unapproval.
Earlier signatures for that version cannot authorize the replacement deployment. Deliberate use of
an unpinned deployment requires explicit approval of a new version. ProgramData authenticates the
deployment slot. Verified-build evidence authenticates the reviewed artifact.

`intents lint` warns (`unboundedBuilder`) on each `program` recipe that states no `invokesOnly`
postcondition. A reviewer pins the builder's deployment or adds the postcondition before approving
the version. The warning blocks neither `lint` nor a publish, because a pin is registry state that
`lint` cannot read.

**Builder review.** Before the approve authority approves a version whose recipe calls a builder,
a reviewer checks these items in the builder's source. The repository test
`remaining_by_position.rs` covers only the builders in this repository.

1. The builder pins its deployment or the recipe states `invokesOnly`, as above.
2. The builder reads the accounts of earlier rounds only with `Build::earlier_accounts` or
   `Build::require_accounts`. It finds any other remaining account by its address. It never reads
   the remaining accounts by position.
3. The builder uses the current call layout (4.2). The signing accounts sit between the earlier
   accounts and the last account, and the first byte of `{builder.bumps}` counts them. A builder
   that reads by position can take the user's wallet for another account. The registry then
   accepts its section, because the builder's own output defines the hash. A builder for the old
   layout reads the count as a bump and fails closed.
4. The builder never states the signer role of a signer input or the rent payer.

**Keys.** The service holds no signing key. Explicit relay execution calls the configured Kora signer. A shielded spend comes from the caller's
own wallet or custody, which signs only a pool instruction that it built from the intent's statement
(4.17, prototype item 6). A forged `build` gets nothing signed. The service never reads a private
balance, and sees a spend only when the caller asks it to prove one.

**Signing and settlement trust boundaries.** These controls are Critical under the Foundation SDLC.
The owner and local signer approve operations from the locally entered request.
The planner and relay supply candidate transactions. An exact transaction review binds their bytes and signers to that request.
A bunker text names exactly one registry check. The verifier rebuilds the span from the transaction, and the registry renders its text.
A changed recipient, economic term, builder value, or execution option requires a new owner signature.

The wallet uses its configured RPC for label book data, mint precision, and confirmation.
A withheld or inconsistent response prevents confirmation. A compromised RPC can misreport account data and settlement.
The signing wallet keeps its own fee ceiling and checks the network quote for the final message.
The API proxy returns JSON with headers that prohibit document execution. The API service can still fail or withhold data.
An external quote can assist review. The signing request requires an explicit minimum output.
The wallet offers the quote as a row that the person accepts into the command.
A multisig proposal reads quotes for the transaction that its vault will execute.
For a decimal minimum whose mint is an output, the wallet resolves the pinned recipe through its configured RPC.
The wallet refuses to prepare the proposal if the registry documents or mint cannot be read and validated.
An RPC that lies about the reserve or mint can change the conversion. The signed proposal commits to the resulting base units.
The service requires matching transaction history before it marks a submitted attempt complete.
An expired attempt with unknown history remains unresolved. The caller must retain its progress and transaction signature.
A caller can still change its own progress. Onchain checks and local signing review constrain the resulting transactions.

Private transfer authorizations commit to the pool's proved spend. A different set of notes requires a new signature.
The pool prevents reuse of notes from the same spend. The seeded verifiers remain available only in the test build.
Private playground signing requires owner-side witnesses before it can accept private spend actions.
Private Bunker test routes require a loopback listener.
Kora requires a local owner grant for sponsored setup. It reserves a per-process budget before submission.
An ambiguous Kora response consumes the reservation. Restarting the process reloads the configured grant and budget.

**Vector Bunker.** This is a Critical change to onchain authorization and fund movement (4.7). The
data of `Verify` and the calls of the `Passthrough` are untrusted. The verifier checks their format and
bounds before the registry check. Document IDs come only from registry version accounts. The owner's
signature covers the rendered text, and that text names exactly one registry check, the relay fee,
the network and the nonce. The registry returns the text that it renders, the verifier takes the
return data only from the registry, and `Passthrough` signs as the vault only after the signature
check. A service that checked the owner's signature over the previewed text reads a refused signature
over the returned text as a text that changed, and shows the returned text. A
verification defect can compromise every wallet of that verifier. Internal review and external audit
sign-off are open ([plan](research/vector-text-verifiers.md#internal-review)).

| Threat | Control |
| :-- | :-- |
| A relay changes the fee or its recipient | The registry renders the `Relay:` line from the fee and the fee payer of the call, so the signature binds both |
| A relay changes or reorders a flow step | The signature covers the ordered step text, and one `execute` runs the steps in that order. |
| A service states a false estimate for an amount that reads an earlier step | The text holds no estimate. `execute` spends only what the earlier step added, and that step's minimum is in the text. The client labels the number as an estimate. |
| A relay runs an operation with a cancel signature | A cancel requires the cancel shape, and no intent text equals a cancel text |
| A cancel bypasses a frozen scope or a pause | A cancel moves only the nonce that its `Advance` names |
| A third party creates a wallet for an owner's key | Discovery derives addresses and uses no scan, so it never lists that wallet |
| A generated key signs a changed transaction | The key signs only the reviewed commitment with the owner's signature |

| If Vector | Then | Response |
| :-- | :-- | :-- |
| is upgraded | The new core can spend from its PDAs, also while the verifiers are paused | Monitor the program data hash. Freeze the reviewed core before mainnet. |
| has a bug | Every account is exposed | Vector 2.0 is audited before mainnet |
| changes the layout of `Advance` or `Passthrough` | The verifiers refuse, and the pinned tests fail | New verifier builds |
| goes away | A deployed program stays | None |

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

**Canonical message layout.** This Critical change modifies the bytes that authorize a bunker text.
The implementation ID starts the message. Its immutable definition binds its interface.
The implementation's id text supplies the publisher name. `publish` checks it against the registry-owned
organization account, so the text reads no organization account.
The registry, planner, and verifier use the same renderer. Only the renderer inserts line breaks.
Templates, labels, and input values retain their single-line restrictions. They cannot inject another field.
A signature for the old layout does not authorize the new layout. Clients and programs must update together.
A changed implementation, check description, rent cap, relay amount, network, or validity field fails signature verification.
Network names retain the same cluster identity. The layout capitalizes known network names for display.
Ordinary transaction fees include signature fees and priority fees. Computing this field requires no additional RPC request.
Transaction signatures bind these fees. A bunker text binds the relay fee that the vault pays.
Message size limits remain unchanged. Nested outcomes retain their existing rendering.
The layout adds no dependency. Existing RPC and registry failure behavior remains unchanged.
Removing the interface publisher can remove one account read when the publishers differ.
The implementation line alone does not provide an interface or organization allowlist.

**Nested implementation ids.** This Critical change modifies the bytes that authorize a multisig
proposal, approval or execution. Two approved implementations can render one sentence, so a text that
names only the outer implementation lets one signature cover either inner one. Each nested block now
starts with its implementation id. The registry takes the id text from the version account that the
intent's ids derive, and `publish` checked it against the organization at the document's publisher. A
caller cannot supply it. The `Checked:` line of a stored
`execute` comes from the intent output that the registry compares, not from a builder's text. A signature
for the old layout does not authorize the new one. The change adds no dependency.

**New accounts that sign.** This Critical change adds a signer that is neither a payer nor the PDA
(4.5). The interface, not the built instructions, chooses which accounts sign. It also chooses which of
them is new, because an attacker can empty a wallet to make it look new. A malicious service can
only name another new account, which the owner's text shows and the client's key cannot sign for.
A malicious relay cannot sign for the new account. A malicious proposer
cannot name an account that Squads does not sign for, because the builder requires the ephemeral
signer and the registry checks the build. A defect in the role marking fails at the CPI as a
privilege escalation. It cannot grant a signature, because only a key holder or Squads' seeds sign.

**Several intents.** The protocol has no flow recipe, so no intermediate state exists under one
approval. A wallet that orders independent intents leaves the funds in the owner's own accounts or
notes when it stops between them. The in-flight rule of 4.19 stops a planned transaction from
landing twice.

**Message age.** The scope stores the maximum message age, and only its authority changes it. Clock
is the time authority. An unavailable or invalid Clock stops execution. The signed start and
deadline are public. They do not attest the time of signing or prevent a signature made in advance.

**Service request boundary.** The controller refactor is Critical because it moves request parsing around wallet authorization.
Serde parses HTTP fields before service operations run. The compiler still checks registry inputs and unknown plan fields.
The Vector routes take the owner scheme from the wallet's identity on chain, never from the request.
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
| Tampering | Builder, remote, or RPC output, and instructions outside every span | `execute`, the assertions, and the signer's verifier |
| Repudiation | Which code built a transaction | Exact versions and the builder in the plan |
| Information disclosure | Inputs to a remote endpoint, private balances, and a spend that the service proves | Only inputs and payers go out. The service holds no viewing key and keeps no output intent, and the caller can prove in its own host. |
| Denial of service | Slow simulation, RPC, or endpoint, and a request that names many ids, accounts, or a busy history | Round and compute limits, an RPC budget for each request, a concurrency limit and a timeout, and caches of fixed capacity (4.4) |
| Elevation of privilege | A payer or signer input in a built instruction | The builder account rule (4.2) and rule 5 (4.5) |

## 6. Data classification

_SDLC §13 · §15_

| Data | Class | Where |
| :-- | :-- | :-- |
| Definitions, builder source, fixtures | Public | Repository |
| Bunker label books, including names paired with counterparty addresses | Public | Registry accounts and transaction history onchain |
| Playground inputs, local test keypairs | Internal, with no value on any cluster | Developer machine, process memory |
| The `progress` value of a private request (4.19) | Internal: it names the amounts and the vault that the ring hides | The caller's store |
| The witness of a spend that the service proves (4.17) | Restricted: it holds the spent notes and the owner's nullifier secret | Service memory for one request. Never logged or stored. |

Encryption at rest (§13), hardware-backed access (§13), rotation (§6.4), a credential inventory
(§6.5), and separate credentials per environment (§12) do not apply: the prototype holds no
credentials, and a witness lives only in the memory of one request. Before production, the service's
prover needs an attested enclave (4.17). The named owner (§4) is Noah Prince.

The prototype is not a production system, so it is not in the systems inventory (§15).

The label intent tells the owner that the name is public onchain. Removal changes the current
label book. Prior transactions can retain the original value. When publishing the warning, approve
`solana.org/intents.labels.add@1.1.3` and explicitly unapprove `1.1.2` on each deployed registry.

## 7. Monitoring

_SDLC §8.1_

`GET /metrics` counts requests by outcome, RPC calls by method, and cache reads. Production alerts
on `verify` failures, payer rule failures, builder upgrades, refusal rates, and simulation latency.

### Bunker monitor

Designed, not built.

A monitor watches every finalized transaction of the text verifiers, the scope guard and the Vector
program, checks it again independently of the programs, and holds the verifiers' pause authority
(4.7). So it can pause without a person. The programs refuse an unpause from it. It holds no other
key, and cannot move funds. It alerts when the Vector program data hash changes. Its checks,
thresholds and code are in a separate private repository. Anyone who knows exactly what starts a
pause could aim at it to halt the protocol, so they are not public. Run the monitor on devnet first,
and record an alert receipt before mainnet.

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
| Validation | `require_one_of_programs` names the two text verifiers. `max_allowed_lamports` stays at the largest relayed shape that `squads::relay_outflow` pins. `max_priority_fee_lamports` is 0, `max_signatures` is 2, and durable transactions are off. |
| Co-signing | The relay admits at most two signers: Kora and one new key. It admits a signature buffer of `signatureWriter` only. |
| Rate limits | The service limits relay and sponsorship requests for each client before they reach Kora. |
| Metrics | Kora's `[metrics]` is on, and the monitors below read it. |

Each of these alerts pages the on-call owner:

| Monitor | Alert |
| :-- | :-- |
| Balance | The fee payer's balance is above its ceiling or below its minimum, or a top-up did not run. |
| Spend | The fee payer's net spend in a window, after the relay fees that vaults paid it, exceeds the expected spend. |
| Key use | A finalized transaction that the fee payer signed does not call a text verifier, or has no entry in Kora's signing log. |
| Availability | Kora's health check fails, or its refusal rate rises above its threshold. |
| Configuration | The running Kora configuration differs from the reviewed configuration in the repository. |

## 8. Platform controls

| Area | State |
| :-- | :-- |
| Toolchain (§3.2.3, §3.2.4) | `rust-toolchain.toml`, a `justfile`, and committed lockfiles in each workspace |
| Rust (§3.2.8) | `rustfmt.toml`, Clippy with `-D warnings`, and workspace lints. No `unwrap`, `expect`, `panic!`, or `unsafe`. |
| Programs (§3.2.1) | Checked arithmetic, and owner, PDA, and discriminator checks on every account read |
| New dependencies (§3.2.2) | Anchor v2 (`otter-sec/anchor`, by git revision), the Squads v4 client, `wincode`, `bytemuck`, `spl-token-2022`, `spl-tlv-account-resolution`, `kvault-interface`, `klend-interface`, `brine-ed25519` (the verifier checks signatures without the precompile's 5,000-lamport fee), Blueshift's Vector at a pinned commit, `solana-ml-dsa` at a pinned revision, `litesvm` (with `precompiles` in tests), `axum`, `vite`, and `react`. All pinned exactly. |
| Deployment (§3.5) | Local Surfpool and a public devnet prototype |

**Review: `solana-ml-dsa`.** The ML-DSA-44 verifier takes `solana-ml-dsa` from git at revision
`5a9aec2807e35b76722894cb6c93c11a219c6d3a`. No one has audited this code, and it holds `unsafe`
blocks. A git source has no crates.io checksum. Its dependency `solana-shake` is a caret requirement
(`0.1.1`), so only the lockfile pins it. Before mainnet, mirror both crates under the Foundation's
organization, audit them, and keep `--locked` in CI.

| Authority | Devnet | Production requirement |
| :-- | :-- | :-- |
| Text verifier, scope guard and registry program upgrade | Devnet deployer listed in the [devnet runbook](../../devnet/README.md) | Reviewed 4-of-7 upgrade multisig with a 24-hour timelock |
| Foundation-published builders, including Kamino, Squads, Token-2022, program and stake builders | Devnet deployer for the programs in `devnet/programs.json` | Record the upgrade authority for each builder. Apply the same multisig and timelock to Foundation-controlled upgrades. |
| Registry admin, and the organization, update and approve authorities of `solana.org` and `chewing.glass` | Devnet deployer | 4-of-7 multisig with a 24-hour timelock. Each authority moves in one step, so the timelock gives the signers and the alerts time to catch a wrong move. |
| Registry definition pause authority | Key in the registry config | The monitor key pauses definitions. It cannot unpause them. |
| Registry definition pause admin | Key in the registry config | The pause admin multisig pauses and unpauses definitions, and replaces the pause authority. The registry upgrade authority sets the pause admin. |
| Verifier pause authority | Key in each verifier's pause account | The monitor key pauses every text verifier. It cannot unpause them. |
| Verifier pause admin | Key in each verifier's pause account | The pause admin multisig pauses and unpauses, and sets a new pause authority. |
| Scope defaults | Registry admin | The registry admin multisig. A change applies only to own scopes created later. |
| Vector program upgrade | Blueshift. Devnet uses a separate instance under the development upgrade authority. | A frozen core, or a pinned fixed version, after the Vector 2.0 audit |

**Mainnet release path.** No laptop deploys to mainnet. A GitHub Actions workflow on the protected
branch runs every test and the Kani proofs, builds the verified build, proposes the upgrade to the
Squads v4 upgrade multisig, and prints the program hash. A release engineer builds the same commit
on a laptop and compares its hash with the hash that the workflow printed. Each approver checks the
program hash in the proposal text before approving. The devnet scripts (`scripts/ship`,
`scripts/host`) deploy from a laptop and do not apply to mainnet. The release workflow is not built.

## 9. Gates before production

Production is a separate project with its own design document.

1. Critical tier (§2), internal security review, and external audit (§3.4.3) of the service, the
   registry with `execute`, the text verifiers, the scope guard, and every builder. The
   verifiers' audit covers the crates that they run: `intents-vector-text`,
   `intents-spec`, `intents-render`,
   and `intents-owner-schemes` with the signature verifiers that it pins (`brine-ed25519`,
   `solana-ml-dsa`, `fips204`). The audit covers the commit of the verified build
   that deploys.
2. Deploy builders and the registry per §3.5.1 through the mainnet release path (section 8), with
   verified builds, IDLs, multisig upgrade authorities, and a multisig registry admin. Pin reviewed
   builder deployments where the implementation must stop on upgrade. Record the owner and residual
   trust of each unpinned builder.
3. A threat model for the service and the registry (§3.1).
4. M3 monitoring as in section 7 (§8.1). Record the devnet flow, owner-change and canary alert
   receipts before mainnet. Production runs under version-controlled monitoring configuration.
5. An audit of the guards and their evaluator (`intents-guards`).
6. An audited Anchor v2 release, or a builder audit that covers it.
7. M3 non-Bunker signers use locally configured independent RPC providers for verification account
   reads. Exercise disagreement and provider failure on the mainnet configuration before launch.
8. Use a Foundation-owned source repository for production verified builds. Protect `main` and
   release branches with an active ruleset, signed commits, passing CI and two independent approvals.
   Require Code Owner review for `programs/`, `crates/`, `definitions/`, signer packages and release
   workflows. Protect `.github/CODEOWNERS` itself. Verify the rule with a test PR before the first
   mainnet upgrade proposal. Record the protected commit and its review evidence in the proposal.
9. Keep organization creation gated until production governance approves a change and reviews the
   resulting trust for existing scopes.
10. Vector 2.0 is audited and deployed, and its core is frozen or a fixed version is pinned.
    `InitializePause` lands for each text verifier before that verifier is finalized (4.7).
11. Met: the scope and Vector definitions moved from `chewing.glass` to `solana.org` (4.23), so a
    new mainnet wallet opens and edits its scope under the default `org:solana.org`.

## 10. Status

| Built | Measured |
| :-- | :-- |
| The registry, the service, the CLI, the playground, and the builders of 4.14 | Every scenario of 4.14 lands on a mainnet fork |
| `execute` with static, program, and remote recipes | About 57,700 compute units for an SPL transfer (4.6) |
| The warm cache and the first-fetch prefetch | One `getMultipleAccounts` for a cold SPL transfer |
| Every transaction version | v0 with lookup tables and v1 land through the CLI, and legacy through the provider. A guarded SPL transfer is 1,018 bytes as v1. |
| The loop, `progress`, and the in-flight rule (4.19) | A shield, then a private transfer, run to done in the e2e and the playground |
| The shielded statement, circuit documents, and proofs | Shield, transfer, and unshield of SOL and USDC land with both onchain checks on |
| The implementation-first message, its expiry, decimal amounts, and deprecation | `execute` refuses an expired intent |
| The intents ring program with share notes and a float, and projected state, as an experiment | Private Kamino and Jupiter Lend positions enter and exit on a mainnet fork (4.17). The float refuses a lower balance, a new buffer token account above its bound, a closed one, and a new delegate (`experiments/private-bunker/programs/private-earn/src/buffer.rs`). |
| The Vector Bunker (4.7): both text verifiers, `check_render_v1`, `check_direct_v1`, relay fees, flows, cancels and the pause | In LiteSVM, SOL and USDC sends land from a text signature for Ed25519 and ML-DSA-44. Other text, a replay, another key, a mixed span, an extra `Passthrough` and a changed fee fail (`programs/core/registry/tests/registry/vector`). On devnet, `e2e/vector.mjs` sends through an external payer, through Kora, from a guarded scope and from an ML-DSA-44 wallet, and cancels unsent texts. |
| Opening, discovery, page-side reviews and co-signed relays (4.7) | `e2e/vector.mjs` opens a bunker with `bunker.open`, migrates it to a new key, and mints a Token-2022 token with a generated key through `/v1/vector-wallets/relay`, inline and through the signature buffer. The hosted run asserts that the service's create and setup pass the page's review. |
| Squads v4 propose, approve, and execute, for a keypair member and a Vector member | Each lands in LiteSVM with the mainnet Squads v4 program, for a Vector member guarded and unguarded. A stated intent, a stored `execute`, or a bunker text that differs fails (`programs/core/registry/tests/registry/squads`). |
| The stored `execute` of 4.7.1, the proposer's expiry and rent cap, and lookup tables | A direct Squads execution runs it. A Vector vote on a stored message with an extra instruction, another program, or a nested `execute` of an `execute` fails, and a vote that names other arguments fails (`squads/attacks.rs`). An expired `execute` and a stored intent that moves more than its outflow fail (`squads/checked.rs`). A stored message that loads keys from a table executes (`squads/lookup.rs`). A Kamino Lend deposit and withdrawal execute after the reserve changes (`squads/kamino.rs`). A Token-2022 send executes after someone creates the recipient's account, and fails after its hook's meta list changes (`squads/token2022.rs`). |
| Squads batches (4.7.1) | In LiteSVM, a keypair member and a Vector member create, fill, activate, approve and execute a batch of three transfers (`squads/batch.rs`). A vote that omits or reorders a transaction, a batch that grew, and an execution out of order fail (`squads/batch_attacks.rs`). An execution that takes the signature of the member or the fee payer fails (`squads/stored_signer.rs`). The wallet lists an open batch with the single proposals. Its page shows every stored transaction, and a Vector member approves in parts, rejects, and executes one transaction for each signature. In a browser on a mainnet fork, a Vector member reviewed a batch of eight transfers in three parts and executed all of it. The wallet offers no approval when it cannot decode a transaction. The multisig page lists a draft batch. Its creator adds transactions and opens the batch for votes with commands that the draft's row starts. |
| Program upgrades and IDLs as intents | Both land in LiteSVM with their hashes in the message. The builder refuses an IDL buffer that another key controls (`programs/core/registry/tests/registry/upgrade.rs`). |
| Payer guards and account kinds in the implementation (4.5) | In LiteSVM a payer that signs a memo needs no declaration, and a debit of a token account of the payer fails. `execute` refuses a declared authority that changes (`verify_remote.rs`). The guard tests list attacks on a payer (`crates/core/guards/src/attacks.rs`). |
| Output intent sources, `intent` read outputs, and stated signers (4.21) | The service fills each vote's stored `execute` from `multisig.storedIntent` and each new account from the stated signers. LiteSVM: `squads/checked.rs`, `squads/lookup.rs`, and `squads-builder/tests/read.rs`. |
| What a read's `intent` output builds (4.20) | On devnet `multisig.storedIntent` 2.0.0 answers `matches: false` for proposal 7 of the "team" multisig, whose stored transfer of 0.003 SOL states 0.002 SOL, and `matches: true` for proposal 6. The wallet names a proposal by its intent only on a match. LiteSVM: `squads/checked.rs` reads a stored transfer of 2 SOL under a stated 1 SOL. |
| Every registry authority as an intent (4.10) | On devnet the two-member "team.test" multisig moved the registry admin from its vault back to the deploy key with `set-registry-admin --multisig`, and moved the update authority of `team.test/note.balance` with `apply --multisig`. LiteSVM: `configuration.rs` creates an organization, gates, moves the admin, and changes a labels list. `squads/administration.rs` moves the admin through Squads. |
| The registry's administration as intents (4.10) | Each change lands in LiteSVM and on a mainnet fork, and on devnet through a multisig proposal. A buffer that changes after the plan fails (`programs/core/registry/tests/registry/administration.rs`). |
| Reads (4.20) | On a mainnet fork, `token.balance` takes 2 RPC calls, and `kamino.vault.position` 6. On devnet the wallet reads its token names, positions, stake accounts, and multisigs only through `POST /v1/reads`. A cold load of the test vault sends 2 to 4 batches, which take 5 to 9 `getMultipleAccounts` in all. |
| `bpf.program.release` as one program recipe | One transaction upgrades a program and sets its IDL, with one `execute` (`e2e/squads.mjs`, `upgrade.rs`) |
| A stated release in Squads v4 | A keypair member proposes, approves, and executes `bpf.program.release` in LiteSVM, and the Squads suite runs a Vector member (4.7.1) |
| Registry scopes, own scopes and the scope guard (4.7.2, 4.7.5) | In LiteSVM, a scoped wallet sends, proposes and approves only in-scope intents. An out-of-scope send or stored intent fails with `OutOfScope`, a raw proposal with `UncheckedOutput`, a transfer over its limit fails, and every forbidden change fails with `ScopeLocked` (`vector/scope.rs`, `vector/own_scope.rs`, `squads/scope.rs`). The guard refuses a transfer over the breaker, a run before its delay and a run inside its cooldown (`scope-guard/tests/hooks.rs`). On devnet a wallet widens its own scope and adds and removes entries in one text. |
| A bunker's private spends | On a mainnet fork, an owner registers, shields USDC, pays another owner, and enters Kamino. A proof of other text, or a text that names another amount, fails (`experiments/private-bunker/spike/tests/bunker.rs`). In LiteSVM, a replayed registration, a private text with a book, and the buffer or the vault as a payer fail (`experiments/private-bunker/programs/private-earn/tests`). |
| New accounts that sign (4.5, 4.7.1) | In LiteSVM, a Vector wallet creates an account with a key that its caller generated, and a member proposes, approves, and executes one at ephemeral signer 1. A new account with data, and an address other than the ephemeral signer, fail, and a funded ephemeral signer is still created (`squads/new_account.rs`). A wallet that holds no lamports keeps its owner, its tokens and its scope, and it never fills a `new` input (`empty_signer.rs`). |
| Labels (4.5): books, lists, `labels.add`, and suggestions | In LiteSVM, a transfer prints a label that `labels.add` set, and a bunker's Squads vote reads its stored transaction in the vault's labels and lands. Another book, or a label changed after signing, fails (`programs/core/registry/tests/registry/labels.rs`, `squads/labels.rs`). |
| Measured outputs (4.1) | In LiteSVM with mainnet kvault, a Kamino deposit and a withdrawal across two reserves report their balance changes. |

The prototype also serves `POST /v1/prepare`, which returns the plan of a one-step request without
`progress`. The service runs the loop. The Rust client does not run it.

Not built:

1. The multisig wallet of 4.7, and a ceremony for the bunker's circuits (4.17).
   Of multisig members: spending limits, and decimal amounts in a nested intent.
2. A real Plume implementation, which needs a wallet that Plume approves, and WisdomTree implementations.
3. Parity fixtures from the intents builders, golden fixtures, and a compatibility corpus in CI.
4. A LiteSVM feature set that matches the cluster.
5. Of private intents (4.17):
   - an implementation whose spend deposits and also consumes notes. The wallet builds and proves
     one, and none lands.
   - policy rings, `bind`, and a shielded implementation whose spend runs in the intents ring
     program.
   - a circuit's `module` and a WebAssembly prover, an app circuit's verifying key, and ZK apps.
   - the anonymous rail, and the browser verifier's check of a shielded statement.
   - a check at `publish` that a recipe's circuit exists.
6. The postconditions and clusters that the other platform modules need (4.18).
7. A limit on the spends that the local wallet records and never signs. It is a development wallet,
   and it keeps them in memory until it restarts.
8. Of the service's bounds (4.4):
   - an integrity check on `progress`. The service reads each step's slot from the cluster, but a
     caller can claim another successful signature as its step. That changes only its own request.
   - a limit for each caller. The bounds hold for each request and for the service as a whole.
9. Of the guarantees:
    - a check at `publish` that a remote recipe's endpoint is https at a host name. The service's
      transport checks it at each call.
    - one evaluator of the postconditions. `execute` uses
      `intents-guards`, and the planner builds the same guards. Its simulation check
      evaluates rule 3's guards with the same evaluator, and sums a key's SOL with the same
      account kinds, but its amount checks are its own code.
    - a strict guard for an account of a program that the code does not know. Rule 3 keeps an
      authority only where a native kind or a declared kind places it.
    - the Token-2022 extension state of the float's token accounts.
    - a derivation message in the intents domain. The private bunker signs Privacy Rings' message,
      so its signature also derives the owner's Privacy Rings keys.

## 11. Cost

About 37 engineering days for one engineer. No infrastructure or vendors: everything runs locally.

The Vector Bunker removes about 1,700 lines net, and the scope guard adds 800 to 1,200 lines
([estimate](research/vector-text-verifiers.md#estimate)). Mainnet needs an external audit of the
verifiers, the scopes and the guard, the audit of Vector 2.0, and the monitor of section 7.

## 12. Out of scope

1. Changes to platform routes or production code.
2. Custody and signing: adapters, routing, and provider calls. The registry and the service never
   know which custodian holds a key.
3. Deploying beyond local surfpool.
4. A definition marketplace.
