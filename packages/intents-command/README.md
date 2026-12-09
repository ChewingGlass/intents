# @sdp/intents-command

The command line of the Bunker wallet, without the page. It reads a command such as
`swap 0.001 sol for devusdc` against the grammar that the offered interfaces' displays give. It
suggests the next value, ranks the actions, and turns a complete command into an intent.

The package uses no browser API. All of its inputs are plain data in a `CommandContext`:

- the offered definitions, implementations and lists (`Offered`);
- the wallet as `CommandWallet`: holdings, held positions, the label book, multisigs, validators
  and stakes;
- the interfaces that the vault used recently, from its history.

A `CommandService` carries every call to the intents service. The caller builds it over
`@sdp/intents-client`, so the package sends no request and keeps no cache.

## API

`index.ts` exports these functions. Each takes the command as text.

| Function                                             | Result                                                                       |
| ---------------------------------------------------- | ---------------------------------------------------------------------------- |
| `parse(text, context)`                               | The action, its values, the problems and the missing slots                   |
| `hintAt(text, caret, context)`                       | The slot at the caret, its suggestions, the ghost text and what Tab writes   |
| `accept(text, caret, insert, context)`               | The command after a suggestion is accepted                                   |
| `rank(actions, context)`                             | The actions, recently used and fillable first                                |
| `prepare(text, context, service, feePayer)`          | The intent of a complete command, or the problem that stops it               |
| `fit(text, preparation, context, service, feePayer)` | The optional input that one listed choice fits, when nothing applies         |
| `rowActions(row, context)`                           | The commands that a token's, a collectible's or a held position's row starts |

The wallet's page also imports the modules under these functions by path, such as
`@sdp/intents-command/suggest`.

## Example

```ts
import { serviceClient } from "@sdp/intents-client/service";
import { fit, parse, prepare } from "@sdp/intents-command";
import type { CommandContext } from "@sdp/intents-command/context";
import { ReadBatch } from "@sdp/intents-command/fill/read-batch";
import type { CommandService } from "@sdp/intents-command/fill/service";

const client = serviceClient("http://127.0.0.1:8790");
const reads = new ReadBatch(client);
const service: CommandService = {
  matches: client.matches,
  read: (read) => reads.read(read),
  implementationDocument: (id, version) =>
    client.implementationVersion(id, version).then((published) => published.document),
  newKey,
};

const context: CommandContext = {
  wallet,
  offered,
  scope: { kind: "wallet" },
  matches: new Map(),
  fits: new Map(),
  recent: [],
};

const text = "swap 0.001 sol for devusdc";
if (parse(text, context).complete) {
  const preparation = await prepare(text, context, service, feePayer);
  if (preparation.kind === "ready") {
    // The body of POST /v1/intents takes `preparation.prepared.intent`.
  } else {
    // `placement.text` is "swap 0.001 sol for devusdc pool orca" when one pool fits.
    const { placement } = await fit(text, preparation, context, service, feePayer);
  }
}
```

`wallet`, `offered`, `newKey` and `feePayer` come from the caller.

## Typing walks

`src/typing` types each offered action the way a person does: key by key, with the picks and Tabs
of the wallet page, and the page's reads when the person rests. Each step records the list, the
ghost text, the problem lines and the reads. A walk fails on a dead end, on a premature or
unactionable problem, and on a finished command that does not plan. `verdicts.ts` holds these
checks and the others, such as a header that hides a unit or a plan that leaves out a typed word.
No problem line, header, row or preview may hold a raw address, an input key, a brace, a line of a
program log, or doubled punctuation. A row may write back an address that the person typed.
`actions.ts` holds the table.
An entry's `open` names the known issues that its failures show, and an open issue that no longer
shows fails the walk too.

| Command                          | Use                                                                      |
| :------------------------------- | :----------------------------------------------------------------------- |
| `pnpm typing`                    | Replays the recorded fixtures, with no network. `pnpm test` runs it too. |
| `pnpm typing --live`             | Records the world and each walk's calls again from devnet.               |
| `pnpm typing --live --walks a,b` | Records only those walks again, over the saved world.                    |
| `pnpm typing --report <dir>`     | Writes each walk's steps to `<dir>` as JSON.                             |

The live mode reads the service at `TYPING_SERVICE` (default `http://127.0.0.1:8790`), the RPC at
`TYPING_RPC`, and the vault at `TYPING_VAULT`. It sends no transaction and asks for no plan.

### Generated walks

`examples.test.ts` walks each example of an interface in `intents/definitions` (its `examples`).
The command comes from the display: the verb, the fillers, each value in its slot, then each bound
and each optional input by its words. The walk types each word and pastes each address, and rests
after each word. `stub.ts` answers as the service would, from the example, over the saved world, so
the walks need no network, and `--live` does not change them. A walk holds the command to every
verdict. The command must also read as its own action, each value must land in its slot, and each
amount must reach the intent. `KNOWN` lists the failures that a known issue explains.
