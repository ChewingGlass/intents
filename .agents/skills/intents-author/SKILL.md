---
name: intents-author
description: Draft intents interfaces and implementations for the programs of a Solana protocol from their IDLs, source, and SDKs. Proposes the operations that users run, maps each one to an existing interface where one fits, chooses static or builder recipes, writes the draft JSON under definitions, and proves each draft on a mainnet-fork surfnet. Use when explicitly invoked, or when asked to "add <protocol> to the intents registry", "write intents for <program>", or "turn this IDL into intents".
disable-model-invocation: true
---

Draft the intents definitions of one program, or of one protocol's programs. The design is
`packages/intents/DESIGN.md`: 4.1 (model), 4.2 (recipes and the builder ABI), 4.10
(registry and packages), 4.13 (definitions and CLI), and 4.16 (trust tiers).

## 1. Collect the sources

Ask for each source that is missing. Do not guess a program id or an account layout.

- The IDL: Codama, Anchor, or Shank. Some programs have none.
- The program source at the deployed commit. The source decides when it and the IDL disagree.
  To find the commit, read `https://verify.osec.io/status/<program id>`. Then compare the SHA-256
  of `solana program dump`, with its trailing zeros removed, with OtterSec's executable hash.
- Every program of the protocol. A protocol can put a product in a separate program, such as ORE
  staking in `stakecNP3…`. Look for sibling programs in the repository history, the SDK
  dependencies, the CLI, and the docs.
- The SDKs and clients, and the protocol's docs. They show how users call the program: which
  instructions go together, which accounts a client creates first, and which values come from
  an API.
- The cluster and the program id.

Vendor each IDL with `scripts/refresh-idls.mjs` (5.2), then read it. The refresh can upgrade a
Codama v1 tree and import a legacy Anchor or Shank IDL to a Codama tree. Check each discriminator,
each PDA seed, and each argument layout against the source, because an IDL can be stale or
hand-written. A recent mainnet transaction of each instruction is the final check. Anchor uses an
8-byte discriminator. Steel and native programs often use 1 byte, and keep their IDLs by hand. A
Steel IDL calls it `discriminant`. An IDL's `metadata.address` can be an old program id.

## 2. Read the registry first

List every interface before you propose one:

- `definitions/*/interfaces/<theme>.json` for the sources in the repository, and
  `definitions/*/compiled/interfaces/` for each document that they compile to.
- `GET /v1/interfaces` on a running service, for what is published.

For each operation of the program, find an existing interface that states the same operation:
the same kind of inputs, outputs that mean the same, and guarantees that the program can keep.
`vault.deposit`, `vault.withdraw`, and `token.transfer` are generic on purpose. Prefer them,
because wallets and agents already call them.

When no interface fits, decide whether the operation is generic, which means that other protocols
do the same thing. Propose a generic interface for review under `solana.org`. When you can write
only to the protocol's organization, draft it there, and name it a generic candidate in the
report. Otherwise, propose an interface under the protocol's organization.

Place each document by the split rule (DESIGN.md 4.23):

- An interface that several providers implement goes in `solana.org`. An interface that only one
  protocol implements goes with that protocol.
- An implementation of a protocol with an active team goes in `chewing.glass` until the team
  publishes under its own domain, or in the protocol's own organization. A core program that no
  such team publishes, such as System or SPL Token, goes in `solana.org`.
- A program file goes with its implementations. An IDL that several organizations read stays in
  one folder, and the others read it by a relative path, such as
  `../../../solana.org/idls/fetched/associatedToken/tree.json`.
- A bunker runs an implementation only when its scope allows the implementation's organization.
  The scope defaults allow only `solana.org`, so a person allows another organization with one
  `scope.widen` before its actions run. Say so in the report for each new organization.
- An organization can publish a profile at `https://<organization>/.well-known/intents-organization.json`,
  with `name`, `description`, `url`, `authority` and a display name for each `programName`.
- A document that leaves an organization's tree goes in its `retired.json`, so `apply`
  deprecates the copy that the registry holds. A retired interface names its replacement.

## 3. Propose operations, not instructions

An operation is what a user asks for. It can span several instructions, such as a refresh, then
a borrow, or the creation of a token account, then a deposit. Leave out admin, crank, keeper, and
migration instructions unless the user asks for them.

Start from the products that the protocol's app and docs show, such as mining and staking, not
from one IDL. Map each product to its program. A product with no program is an open question.

Show this table, and wait for the user to agree before you write files:

| Operation | Program | Interface | Existing or new | Instructions | Recipe | Package |
| :-- | :-- | :-- | :-- | :-- | :-- | :-- |

- One recipe can serve several interfaces, such as the protocol's own interface and a generic
  one. Write one implementation for each interface. They hold the same recipe.
- A package groups an organization's interfaces, such as `earn` or `klend`. It is the
  organization's choice: by product, by program, or by protocol. Implementations usually have no
  package, because a reader finds them under their interface.

## 4. Choose the recipe

| Recipe | When |
| :-- | :-- |
| `static` | One fixed sequence of instructions. Each account comes from the inputs, a constant, a PDA, an associated token account, a `read` address from the bytes of another account, or a PDA whose seed is a `read` of another account at a fixed offset |
| `program` (a builder) | Any of: an instruction that runs only in some states, such as a checkpoint only when one is owed; a variable list of accounts; a resolver in the IDL; a value that needs arithmetic; or more than a few instructions |
| `remote` | Offchain search, such as a swap route. It is tier 2 or 3, so prefer the others. |

Recommend a builder for every operation that is not plainly static. A builder upgrades with the
program, and it fails at compile time when an instruction changes. A static recipe goes stale
with no signal. `programs/builders/kamino-builder` and `programs/builders/ore-builder` are builders
to copy. A new builder:

- Goes in `programs/<name>`, and in the `members` of `programs/Cargo.toml`.
- Takes its `declare_id!` from a new keypair. Keep the keypair out of the repository.
- Is called with `sha256("global:<function>")[..8]`. A `&[u8]` argument is a borsh `Vec<u8>`,
  and `{builder.bumps}` is the last argument. It sets the interface's outputs with `build.output`.
- Names the rent payer in an instruction only when that instruction creates an account. The
  planner refuses an instruction that names the rent payer and creates nothing, except an
  idempotent associated token account create. Outside the library's System and ATA creates, it
  places the payer with `Meta::rent_payer()`, and the implementation declares that slot.
- Reads the accounts of earlier rounds with `build.earlier_accounts()` or `build.require_accounts`,
  and finds any other remaining account only by its address. It never reads the remaining accounts
  by position, such as all accounts before the last one: the signing accounts sit before the last.
  It never states the signer role of a signer input or the rent payer. The library adds that role.
  A reviewer checks these rules before approval (DESIGN.md 5, Builder review).
- Has LiteSVM tests in `tests/` against the mainnet program and accounts of one slot. Copy
  `ore-builder/fixtures/dump.mjs`, and pin each program file in `programs/tools/fixture-programs.json`.

A scope or guard setting that a person states as a goal, such as "allow everything from a
publisher" or "let at most 500 USDC leave each day", is a story action. Write it as one
implementation of an existing primitive with typed inputs, not as a new program:

- A scope entry: `build_admin_v1` with `AddScopeEntry`. State the entry as a template, and fill at
  most three blanks with `Text`, `Address` or `Amount` values
  (`definitions/solana.org/programs/registry/program.json`, `scope.story.*`).
- An allow entry is a rule: `org:<organization>`, `interface:<id>@^<major>` or
  `impl:<id>@<version>`, with ` where <limit> and <limit>` after it when it has limits. A
  restriction starts with `limit:` and has limits, such as
  `limit:interface:solana.org/token.transfer@^1 where to in label book`. A deny starts with
  `deny:` and has none, such as `deny:org:ore.com`. A restriction permits nothing on its own.
- A list story takes a list of actions and writes one entry for each item with
  `AddScopeEntries`. Each item is an action and the inputs that the template names:
  `scope.story.sendToLabeled` takes an action and its recipient input, and
  `scope.story.limitSend` takes an action and its amount and mint inputs. Their inputs state the
  label kinds `registry.payout.recipient` and `registry.payout.amount`, so the wallet offers each
  send with those inputs filled.
- `scope.story.onlyActions` and `scope.story.onlyPublisher` keep a stated set of allow rules with
  `AllowOnlyScopeEntries`, and remove every other allow rule.
- A list input of the label kind `registry.interface` takes named groups beside the actions:
  `sends` stands for every action that pays out, and `scope changes` for every action that changes
  a scope. "Only allow sends" thus reads one value.
- A guard rule: a composition of the scope guard's single-rule instruction, such as
  `set_mint_rule`, then `scopeGuard.register` for the counter of its `wallet` input and
  `registry.scope_ensure_guard`, so one step also turns the guard on
  (`definitions/solana.org/programs/scopeGuard/program.json`, `guard.*`). An added guard tightens a
  scope, so a scope that denies `scope.addGuard` still lets an allowed guard rule add the guard.
- The message says what a wider entry or the unlisted policy still permits.
- Each scope and guard action has the keywords `scope` and `guard`, so typing either word lists all
  of them. A guard action has `spending cap` too.
- The wallet fills the bunker's own scope, so the display ends with `in scope {inputs.scope}`, or
  `under scope {inputs.scope}`, and the rest reads as a plain phrase: `Only allow {inputs.actions}
  to labeled addresses in scope {inputs.scope}` reads "only allow sends to labeled addresses".

## 5. Write the drafts

### 5.1 The folders

A person edits the sources. A tool writes every other folder, and the checks refuse a hand edit
there. `definitions/<organization>/README.md` lists the folders and the command that writes each one.

```
definitions/<organization>/
  organization.json                 a person writes it
  programs/<program>/program.json   a person writes it
  interfaces/<theme>.json           a person writes it
  circuits/, labels/, retired.json  a person writes them
  idls/fetched/<idl>/               scripts/refresh-idls.mjs writes it
  idls/built/<idl>/                 cargo run -p intents-idl, then scripts/refresh-idls.mjs
  compiled/interfaces/              intents compile writes it
  compiled/implementations/         intents compile writes it
  versions.lock.json                intents compile writes it
```

- `definitions/<organization>/organization.json`, when the organization is new. It holds
  `{ "authority": "<base58>" }`, or `{}` for the key that runs `apply`.
- Interfaces go in the theme file `interfaces/<theme>.json`, an `interfaces` map keyed by the
  dotted name, such as `vault.withdraw`. Implementations go in a program file
  `programs/<program>/program.json`. A program folder holds only its program file and the files that
  it includes.

### 5.2 Vendor each IDL

Use the IDL whenever one exists, for the protocol's programs and for every other program that the
actions touch, such as the program that a builder calls. `idl_coverage_tests.rs` in the compiler
enforces it:

- Each program file names `idls`, or `NO_IDL` states why it cannot.
- A program file reads each vendored IDL.
- No program file writes an explicit `static` or `program` recipe that its IDLs can state.
  `EXPLICIT` lists each exception with its reason.
- No program file writes bytes that one of its IDLs names: a PDA, an account discriminator, an
  authority offset or a field offset.

An IDL from outside this repository goes in `idls/fetched/<idl>/`. Write its `source.json` with
`program`, `format` and `fetch`, and `"sha256": ""`. `fetch` is one of these:

- `{ "url": "<raw.githubusercontent.com URL at a commit>", "branch": "<branch>" }`. The refresh
  follows the branch.
- `{ "url": "…", "pinned": "<why>" }` for a file that stays at its commit.
- `{ "account": "<IDL account>", "layout": "anchorIdl" | "programMetadata" }` for an onchain IDL.

Add `"tree": { "upgrade": "@codama/upgrade@2.0.0-rc.1" }` to upgrade a Codama v1 tree, or
`"tree": { "importer": "@codama/nodes-from-anchor@2.0.0-rc.1" }` to import a legacy Anchor or Shank
IDL. A tree needs those packages:
`npm install --no-save --ignore-scripts @codama/upgrade@2.0.0-rc.1 @codama/nodes-from-anchor@2.0.0-rc.1`.
Then run `node scripts/refresh-idls.mjs`. It writes `upstream.json`, `tree.json` and the SHA-256 of
each file. A legacy Anchor IDL that the program file reads as Anchor states
`"convert": { "tool": "anchor-cli@1.1.2 idl convert" }`. The refresh then names the folder: run
`anchor idl convert` on `upstream.json` to `idl.json`, and record the SHA-256 of `idl.json` in
`convert.sha256`.

The IDL of a program of this repository goes in `idls/built/<idl>/`, with
`"fetch": { "build": "programs/builders/<crate>" }`. Run `cd programs && cargo run -q -p intents-idl`,
then the refresh. It copies `programs/target/idl/<crate>.json` to `idl.json`.

Name the folder as the program files name the IDL, and give a program the same name in every file:
`token`, `token2022`, `system`, `associatedToken`, `memo`, `whirlpools`, `orcaBuilder`, `klend`,
`kvault`, `kaminoBuilder`, `registry`, `scopeGuard`. `node scripts/refresh-idls.mjs --check` fails
when a vendored file does not have the SHA-256 that its `source.json` records.

### 5.3 The program file

A program file has `organization`, `programName`, `cluster`, `idls` and `implementations`.
`programName` is the first part of the id of each document of the file, such as `kamino` in
`chewing.glass/kamino.vault.withdraw`. A file can name the IDLs of several programs, and it still
has one `programName`. Two files can share a `programName`, as the registry and the scope guard
share `intents`.

`idls` maps a name that you pick to `{ "path": "<file>", "program": "<address>" }`. The path is
relative to the program file. Every reference to an IDL item starts with that name, so each lookup
starts at one IDL:

| What | Form |
| :-- | :-- |
| One instruction, called directly | `"instruction": "token.transferChecked"` |
| An instruction of a builder program | `"builder": "orcaBuilder.build_swap_v1"` |
| A call of a composition | `{ "label": "fund", "instruction": "system.transferSol" }` in `instructions` |
| The PDA of an instruction account | `{ "pda": { "instruction": "whirlpools.lock_position", "account": "position", "seeds": { "position_mint": "{inputs.position}" } } }` |
| A PDA that a Codama tree names | `{ "pda": { "name": "programMetadata.canonical", "seeds": { … } } }` |
| An account type | `"accountType": "klend.Reserve"`, which gives the owner and the discriminator |
| An account field | `"field": "klend.Reserve.liquidity.mint_pubkey"` in a read or an authority, which gives the owner and the offset |

A stated `owner` must be the program of the named IDL, so leave it out. A finding for a missing
prefix, an unknown IDL or an unknown item names the entry and the closest valid name.

The entry key says how the action is produced, and the value says which IDL and which item:

- `instruction`: one instruction, called directly. The entry gets `invokesOnly` of the IDL's
  program unless it writes `postConditions`, and `"postConditions": []` writes none.
- `builder`: an instruction of a builder program. The document is a `program` recipe, and the
  `bytes` field `bumps` takes `{builder.bumps}`. It gets no default postcondition.
- `instructions`: a composition of several calls in one transaction. An input binds
  `instructions.<label>.accounts.<name>` or `instructions.<label>.data.<path>`.
- `recipe`: an explicit document. Write one only when the format cannot state the recipe, and add
  it to `EXPLICIT` with the reason.

`inputs` maps each input to the slot that it binds, `accounts.<name>` or `data.<path>`. An input
whose value is an object declares an input of the implementation (DESIGN.md 4.21, "Implementation
inputs"). The object is the declaration, and its `slot` binds it:

```json
"whirlpools.swap": {
  "builder": "orcaBuilder.build_swap_v1",
  "inputs": {
    "owner": "accounts.owner",
    "sell": "accounts.input_mint",
    "buy": "accounts.output_mint",
    "amount": "data.args.amount",
    "minOut": "data.args.min_output",
    "pool": {
      "slot": "data.args.pool",
      "type": "address",
      "optional": true,
      "labelKind": "pool",
      "from": "{reads.route.outputs.pool}"
    }
  },
  "implements": "solana.org/token.swap@^2.2"
}
```

A new protocol starts with `intents init <idl> --program programs/<program>/program.json`, never
with an explicit recipe. It names the IDL by its folder, or by `--name`, and writes an entry of
`"instruction": "<idl>.<instruction>"` for each instruction. An entry of one instruction then states
only `implements`, its `inputs`, the message, `applies` and postconditions. Copy the shape of a
neighbour of the same kind, such as `solana.org/programs/system/program.json` for a short entry and
the `implementations` map of `chewing.glass/programs/kamino/program.json` for a builder.

### 5.4 The documents

- An implementation's name is its protocol, then its product when it has one, then the interface,
  such as `kamino.vault.withdraw`. A protocol that serves one interface family leaves the family
  out, such as `squads.v4.propose` and `splToken.transfer`. Each part is camelCase, with no dash.
- Run `intents compile` after each edit. It writes the snapshot of each document at the folders of
  its dotted name below `compiled`, such as `compiled/implementations/kamino/vault/withdraw.json`,
  and the computed versions in `versions.lock.json`. Never edit a snapshot.
- An interface states its own `version`. A minor may only add optional inputs and postconditions.
  A removed, moved or changed input, or an added input that is not optional, needs a new major,
  because the registry refuses it in the same major. `compile` and `lint` refuse such a minor. A
  new major also needs `implements: "<id>@^<major>"` and an approval of the new version.
- The interface's `index` key holds its approvals, such as
  `"index": { "approveNewVersions": false, "approvals": { "chewing.glass/kamino.vault.withdraw": ["1.0.0"] } }`.
  An interface lists an implementation of another organization in the same way, and the
  interface's organization approves it.
- The interface's `display` is the phrase that a person types. It reads as an active command: a
  verb, then its inputs, such as `Deposit {inputs.amount} {inputs.asset} into {inputs.vault}`.
  Wallets build their typed command line from it, so do not start with a placeholder or write it as
  a description. The implementation's `message` is the text that the person signs. It says what the
  transaction does, with every amount, address, authority and bound, so it is longer than the
  phrase.
- No two actions of any organization share a verb, a number of typed inputs and a tail. The parse
  skips a filler word that the person leaves out, and the words after the last typed input are not
  part of the command, so `Claim {inputs.amount} {inputs.mint} of mining rewards` and
  `... of staking yield` read one command. An input that the wallet fills, such as the own scope,
  takes only its own words, such as `in scope`. The words before them stay as the tail of the
  phrase, so `Only allow {inputs.actions} to labeled addresses in scope {inputs.scope}` and
  `Only allow {inputs.actions} in scope {inputs.scope}` are two commands. A filler word between
  inputs does not start the words of an option, a bound or a lookup, such as `and mint` beside
  `mintRent`. `lint` refuses both (`ambiguousVerb`, `fillerCollision`).
- No display or message holds a raw address, an input key such as `minOut`, or doubled
  punctuation (`rawText`). Name a fixed address by an input or an account, so the wallet writes its
  label.
- An address costs about 44 bytes of the 1,024-byte text, and a person cannot read it. A bundle's
  text prints the principal as its book label or `my vault`, and its own scope as `my scope`
  (DESIGN.md 4.5, "Own labels"). So print a signer input or a scope input as a placeholder, such
  as `under scope {inputs.scope}`, and the text reads `under scope "my scope"` for the signer's own
  scope and the address for any other scope. Keep the signer input in the text, such as
  `open bunker {inputs.owner} as {inputs.name}`. It reads `open bunker "my vault"` for the signer.
  Nested in a proposal of another vault, it names that vault. A text with no signer input, such as
  `open this bunker`, reads as the voter's own bunker there. Keep an input that can name another
  party's account, such as a recipient, a followed scope or the wallet of a guard counter.
- A request, which the provider settles after the transaction, says `later` in its display, such
  as `paid later in {inputs.asset}`. Each implementation's message then says `later` too, such as
  `Hastra pays later, with no deadline` (`unstatedSettlement`).
- Displays and messages are stored onchain, and messages are signed, so write them
  without articles or filler: `create token {inputs.name}`, not `create the token {inputs.name}`.
  Keep every amount, address, authority and bound.
- The registry returns the text that a person signs as return data, which holds 1,024 bytes
  (`MAX_CHECKED_TEXT_LEN`). `prepare` refuses a longer text, and the registry refuses it with
  `TextTooLong`. Long ids, long values and nested intents count toward the limit. A builder result
  in return data has the same 1,024-byte limit (`MAX_RETURN_DATA`). A builder whose result can be
  longer writes it to a result account.
- Every input has a place in the command: it is in the display, it is a signer, it is optional,
  or it states where the client takes its value. `from` names a read's output, such as
  `{reads.quote.outputs.minOut}`. `default` is a value that the person can change. `new` makes a
  fresh key for a signer. A bound that depends on chain state, such as a minimum output, comes from
  a quote interface `<interface>.quote`, whose outputs have the names of the inputs that they fill.
  Write its implementation as a static read with computed outputs (DESIGN.md 4.20, 4.21). Each
  action implementation binds its quote in `"reads": { "quote": "<org>/<impl>.quote@^1" }`. An input
  that the person picks from a list states a `labelKind`. `lint` refuses an input with no place.
- A text input whose `labelKind` names a list that the wallet holds, such as `registry.organization`,
  `registry.interface` or `registry.implementation`, is a closed set. It takes only one of the
  listed values, and the wallet writes no free text there.
- An integer duration states its unit in its `labelKind`: `duration.seconds`, `duration.hours` or
  `duration.slots`. The person can type "5 minutes" or "2 hours", and the intent takes the whole
  number in the input's own unit. A `duration.slots` input whose default is a duration input
  converts it at the measured slot time. Write `labelKind` before `default`, as the decompiler does.
- A bound that a quote fills has an amount display, and one bound of the interface states `rank`:
  `"higher"` on a minimum, `"lower"` on a maximum. A client orders the routes by it. When the
  routes never compete, because the vault or the pool picks the one implementation, the interface
  states `"unranked": "<why>"` instead (`unrankedBound`). A bound whose mint the intent creates,
  such as a new coin, cannot name a unit before the plan. When the protocol fixes its decimals, the
  interface states `"baseUnits": { "<input>": "<why>" }`, and the bound stays in base units
  (`unresolvedUnit`).
- An argument that only one venue takes, such as an Orca pool, is an input of the implementation,
  not of the interface (spec 1.14, DESIGN.md 4.21, "Implementation inputs"). It is optional and
  filled `from` a read that the implementation binds, such as `route`, so the person never types
  it. An interface input is for a value that every implementation reads. A short entry declares it
  as an object in `inputs` (5.3).
- The message prints every input that can change what the transaction does, unless a
  postcondition names it, `applies` pins it or requires it absent, it is a signer or a `new` key,
  or the interface states `"affects": false` on it. `lint` refuses an input that the message
  does not print.
- The message starts with what the operation does, in words that a signer reads, such as
  `deposit {inputs.amount} of {inputs.asset} into Kamino {inputs.vault}`.
- Each postcondition bounds a value that the operation moves. A token flow names its owner and
  its mint. A postcondition states no `message`: the spec words each guarantee from its check
  (DESIGN.md 4.1, "Guarantees"), and the compiler refuses one from spec 1.8. Each argument of a postcondition is a reference, except a `mint`, which can be an address.
  An amount whose unit is always one mint, such as SOL, names that mint by address in its display:
  `"display": { "amount": { "mint": "11111111111111111111111111111111" } }`. Its postconditions
  name the same address, and no output of an implementation binds it. An amount
  whose token the person picks takes the mint input. Never take a unit from an output that only
  the recipe sets: the wallet cannot name the unit before it plans (`unresolvedUnit`). An output
  that a read reports, such as `liquidMint` of a stake quote, is a unit the wallet knows.
- Write no placeholder, except the `"builder"` annotation that names a builder address before
  its deploy. `lint` must pass before you report.
- Do not write in an annotation that the deployed build of a program is verified or audited, or name
  a commit as the deployed version. A redeploy makes the claim false. The service reads the
  verified-build status from the chain.
- An `applies` hint narrows the implementation to the vaults, mints, or markets that it serves.
  When a sibling implementation serves native SOL with `equals`, give the general one `notEquals`
  on the same input, so a request matches one implementation. A hard limit of the program, such as
  the stake program's minimum delegation, is an `atLeast` or `atMost` hint in base units.
- Every `applies` check has a `message` that a person reads on its input, and that says what to
  change: `the stake program delegates at least 1 SOL`, `no Orca pool trades these two tokens`.
  Without one, the wallet shows the check itself (`appliesWithoutMessage`).
- State restrictions on each implementation (DESIGN.md 4.22). Write `"restrictions": "notStated"`
  unless you read the terms of the protocol, or a review that cites them. Do not infer a
  restriction. When you read the terms, state the set once under the program file's
  `restrictions`, name it from each money-in entry, and cite the source and its day in the file's
  `annotations`. A code names a whole country, so terms that bar a region list the country. State
  `reviewedAt` as the day of the reading. Leave a withdraw `"notStated"`, because a wallet never
  blocks money out by these.
- An output that a client keeps, such as a new multisig, states its `labelKind`.
- `"outputs": { "<output>": "<account>" }` in a recipe says that an output is the address of an
  account. A static recipe takes the value from the account. For a builder or a remote recipe, the
  registry checks the value that the builder or the endpoint returns.
- A value that the person gets, such as the shares that a deposit mints, is a measured output. The
  interface declares it in `measuredOutputs`. The implementation measures it in `measured`, as the
  `delta` of an owner's balance of a mint (DESIGN.md 4.1). A later intent of a plan can read it, and
  no message or postcondition names it.
- A builder names the rent payer at any account that needs it, with no declaration. The guards
  keep the tokens and the authorities of a payer that is no signer input, and the rent cap bounds
  its SOL. Declare an `accountKinds` entry for each account of the program that holds a signer's
  authority at a fixed offset, such as a multisig's config authority or a position's owner, so
  rule 3 keeps it. State `setsAuthority` when the operation passes that authority on (DESIGN.md
  4.5).
- An implementation that stores another intent for later, such as a multisig proposal, passes
  `{builder.nestedCall}` to its builder in borsh. It marks the account that pays when the intent
  runs with `statedPayer`. The registry does not read what the builder stores, so the builder must
  store the nested call and nothing else. Its `expiresAt` and `rentCap` inputs set the expiry and the rent cap of the stored `execute` (DESIGN.md 4.7).
- The interface's `keywords` list the words that a person might type instead of the verb, such as
  `earn` and `yield` for `vault.deposit`. Leave out protocol names, because a client finds those
  from the implementations.
  An operation on a program with one instance, such as one board or one pool, needs none. A scope or
  guard action has both `scope` and `guard`.
- Use the word "label" for an entry of a bunker's label book, and never "contact". Use the word
  "scope" for the set of rules of a bunker, and never "list".
- Each interface that a person types has `examples`: the value that a person types for each input
  that the display places, each stated input and each bound, a value for each output that the
  display places, and the sentence that the display renders with them. A value is what a person
  types: `0.001` for an amount, `SOL` for a mint, a list's label, or an address. The sentence
  writes an address in its short form and joins a list with `, `. `implementation` names the
  implementation that the walk answers with, the first approved one when it is left out:

  ```json
  "examples": [{ "inputs": { "amount": "10", "asset": "USDC", "vault": "Kamino Lend USDC", "minShares": "9.5" },
                 "outputs": { "shareMint": "Kamino USDC shares" },
                 "sentence": "Deposit 10 USDC into Kamino Lend USDC" }]
  ```

  `examples`, `unranked` and `baseUnits` are not part of the document, so adding them needs no new
  version.

## 6. Prove each draft

Run each command on its own, from the repository root. The `just` recipes are in `justfile`. Run
their commands directly when `just` is not installed.

1. `cargo run -q -p intents-cli -- compile`, then `cargo run -q -p intents-cli -- lint`. Lint
   blocks every UX finding of a new document or a new version. Never add an entry to
   `definitions/ux-baseline.json`: it holds only documents that the registry published before the
   UX rules. Then `node scripts/refresh-idls.mjs --check`, and
   `cargo test -p intents-compiler idl_coverage` for the IDL coverage tests.
2. `pnpm --dir packages/intents-command exec vitest run src/typing/examples.test.ts`. It types
   the command of each example key by key, offline, and fails on a dead end, a premature or raw
   problem line, a value in the wrong slot, a command that reads as another action, or a command
   that does not plan. Fix the definition, not the example. A finding that only a change of the
   command package fixes goes in the report.
3. Get a surfnet that forks mainnet, with the registry:
   - A new one: `just surfnet`, then `node programs/tools/deploy-surfnet.mjs` and
     `node e2e/playground.mjs`. These reset the registry.
   - One that runs already, which other people may use: run `intents plan --rpc … --keypair …` and check
     that only your organization's steps are pending, because `lint`, `plan`, and `apply` act on
     the whole tree. Then `intents apply --rpc … --keypair target/playground/wallets/authority.json`.
     That key is the registry admin, which creates an organization while the registry is gated.
     Place a new builder with the `surfnet_writeProgram` cheatcode.
4. For each implementation, `intents prepare <request> --rpc http://127.0.0.1:8899`, then
   `intents send <plan> --rpc … --keypair …` with a funded test key. `send` verifies the
   message first. A request:

   ```json
   { "spec": "intents@1", "kind": "plan", "payers": { "fee": "<payer>" },
     "intents": [{ "interface": "<id>@^1", "implementation": "<id>@^1", "inputs": { "amount": "1000" } }] }
   ```

   A `u64` is a string, and a list is a JSON array. Use a fee payer that is not the owner, so the
   owner's balances show only the operation.
5. Read the balances after each send, and compare them with the message.
6. Show the refusals. A bad input fails at `prepare`, in the builder or the simulation. To see the
   chain refuse, change state with a cheatcode between `prepare` and `send`. Then `execute`
   refuses it.

The surfnet reads each mainnet account on first use, and keeps that copy. Its clock can lag
mainnet. A program that works in rounds or epochs can need state that you set with
`surfnet_setAccount`. Write down each cheatcode that you use.

A new surfnet with clients attached, such as Photon, the service, or a wallet, can exceed the
rate limit of the public mainnet RPC. `deploy-surfnet.mjs` then fails with 429. Do not restart a
shared surfnet. Start a private one with `-p 8898 -w 8897`, and stop it when you finish.

An onchain refusal is a custom error code. A registry code is 6000 plus the index of its variant in
`programs/core/registry/src/error.rs`, such as 6005 for `WrongBuffer`. The index in
`InstructionError` names the instruction. `PostconditionFailed` (6033) is a
guarantee that does not hold, and its log names the reason.

## 7. Report

- Each product of the protocol and its program. Name each product that you did not draft.
- Each operation that you drafted, its interface, and its recipe.
- Each generic interface that you reused, and each new one that you propose, with the reason.
- Each instruction that you left out, and why.
- What each send moved, and each refusal that you saw.
- The state that you set with cheatcodes.
- Each change that the drafts need outside `definitions`, such as a workspace member.
- Each lint or walk finding that the drafts keep, and why.
- The open questions for the protocol, such as an account that the source and the IDL disagree on.
