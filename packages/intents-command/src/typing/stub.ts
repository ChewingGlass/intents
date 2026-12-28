// The service of a generated walk, in process. It answers from the example, so a walk needs no
// network: `matches` says that one approved implementation applies, a read reports the values that
// the example gives the inputs it fills, and a document comes from the tree. It checks no `applies`
// check, so a walk shows what the person types and reads, not whether the chain takes it.

import type {
  AmountDisplay,
  BatchedAnswer,
  BatchedRead,
  Candidate,
  InterfaceDefinition,
  ReadAmount,
} from "@intents/client/service";

import { referencedInput, referencedOutput } from "#/model/inputs";
import { withoutVersion } from "#/model/offered";
import type { Names } from "./example-world";
import type { RawService } from "./tape";
import type { DefinitionsTree, Example, TreeInterface } from "./tree";

type Inputs = Record<string, unknown>;

export interface StubSource {
  tree: DefinitionsTree;
  /// The interface of the example. Its reads report the example's values.
  definition: InterfaceDefinition;
  example: Example;
  names: Names;
}

function baseUnits(decimal: string, decimals: number): string {
  const [whole = "0", fraction = ""] = decimal.split(".");
  return BigInt(whole + fraction.padEnd(decimals, "0").slice(0, decimals)).toString();
}

function isDecimal(value: unknown): value is { decimal: string } {
  return typeof value === "object" && value !== null && "decimal" in value;
}

class Stub {
  constructor(private readonly source: StubSource) {}

  private entry(id: string): TreeInterface {
    const found = this.source.tree.interfaces.get(withoutVersion(id));
    if (found === undefined) throw new Error(`the tree holds no interface ${id}`);
    return found;
  }

  /// The mint of an amount: a literal, an input of `inputs`, or an output that `output` names.
  private unitMint(
    unit: AmountDisplay | undefined,
    inputs: Inputs,
    output: (name: string) => string | undefined = (name) => this.source.example.outputs?.[name]
  ): string | undefined {
    if (unit === undefined || !("mint" in unit)) return undefined;

    const input = referencedInput(unit.mint);
    if (input !== null) {
      const value = inputs[input];
      return typeof value === "string" ? value : undefined;
    }

    const named = referencedOutput(unit.mint);
    const value = named === null ? unit.mint : output(named);
    return value === undefined ? undefined : this.source.names.address(value);
  }

  /// The decimals that the example or a default states, for an amount of a coin without a mint yet.
  private statedDecimals(unit: AmountDisplay | undefined): number | null {
    if (unit === undefined || !("decimals" in unit)) return null;

    const { definition, example } = this.source;
    const name = referencedInput(String(unit.decimals));
    const fallback = definition.inputs.find((input) => input.name === name)?.default;
    return Number(name === null ? unit.decimals : (example.inputs[name] ?? fallback));
  }

  private units(value: { decimal: string }, unit: AmountDisplay | undefined, inputs: Inputs) {
    const mint = this.unitMint(unit, inputs);
    const decimals =
      mint === undefined ? this.statedDecimals(unit) : this.source.names.decimals(mint);
    return decimals === null ? value.decimal : baseUnits(value.decimal, decimals);
  }

  matches(id: string, body: { inputs: Inputs }): Candidate[] {
    const entry = this.entry(id);
    const own = entry.definition.id === this.source.definition.id;
    const wanted = own ? this.source.example.implementation : undefined;
    const chosen = entry.approved.find((one) => wanted === undefined || one.id === wanted);
    if (chosen === undefined) return [];

    const inputs = Object.fromEntries(
      Object.entries(body.inputs).map(([name, value]) => {
        const unit = entry.definition.inputs.find((input) => input.name === name)?.display?.amount;
        return [name, isDecimal(value) ? this.units(value, unit, body.inputs) : value];
      })
    );

    return [
      {
        ...chosen,
        recipe: "static",
        approved: true,
        deprecation: null,
        restrictions: "notStated",
        newestRestrictions: null,
        status: "applies",
        reason: null,
        failed: null,
        inputs,
      },
    ];
  }

  /// The example's value of the output `output` of the read interface `reader`: the value of an
  /// input that the output fills, or the example's own output of that name.
  private exampleOutput(reader: string, output: string) {
    const { definition, example } = this.source;
    const read = (definition.reads ?? []).find((one) => withoutVersion(one.interface) === reader);
    const filled = definition.inputs.find(
      (input) => read !== undefined && input.from === `{reads.${read.name}.outputs.${output}}`
    );
    const value = filled === undefined ? undefined : example.inputs[filled.name];

    return { filled, value: typeof value === "string" ? value : example.outputs?.[output] };
  }

  read(body: BatchedRead): BatchedAnswer {
    const reader = this.entry(body.interface);
    const outputs = reader.definition.outputs.flatMap((output): [string, unknown][] => {
      const { filled, value } = this.exampleOutput(reader.definition.id, output.name);
      if (value === undefined) return [];

      const base = typeof output.type === "string" ? output.type : output.type.array;
      if (base === "mint" || base === "address")
        return [[output.name, this.source.names.address(value) ?? value]];

      const unit = output.display?.amount ?? filled?.display?.amount;
      const own = (name: string) => this.exampleOutput(reader.definition.id, name).value;
      const mint = this.unitMint(unit, { ...this.exampleAddresses(), ...body.inputs }, own);
      const stated = this.statedDecimals(unit);
      if (mint === undefined && stated !== null) return [[output.name, baseUnits(value, stated)]];
      if (mint === undefined) return [[output.name, value]];

      const decimals = this.source.names.decimals(mint);
      const amount: ReadAmount = {
        amount: baseUnits(value, decimals),
        decimals,
        uiAmountString: value,
        mint,
      };
      return [[output.name, amount]];
    });
    const [approved] = reader.approved;

    return {
      interface: `${reader.definition.id}@${reader.definition.version}`,
      implementation: body.implementation ?? `${approved?.id}@${approved?.version}`,
      recipe: "read",
      outputs: Object.fromEntries(outputs),
      rawOutputs: "",
      message: "",
      display: "",
    };
  }

  /// The example's inputs as addresses, for the unit of an amount that names another input.
  private exampleAddresses(): Inputs {
    return Object.fromEntries(
      Object.entries(this.source.example.inputs).flatMap(([name, value]): [string, string][] => {
        const address = typeof value === "string" ? this.source.names.address(value) : undefined;
        return address === undefined ? [] : [[name, address]];
      })
    );
  }
}

export function stubService(source: StubSource): RawService {
  const stub = new Stub(source);

  return {
    matches: (id, _version, body) => Promise.resolve(stub.matches(id, body)),
    read: (body) => Promise.resolve(stub.read(body)),
    implementationDocument: (id) => {
      const found = source.tree.implementations.get(id);
      return found === undefined
        ? Promise.reject(new Error(`the tree holds no implementation ${id}`))
        : Promise.resolve(found);
    },
    mintDecimals: (mint) => Promise.resolve(source.names.decimals(mint)),
    proposalRent: () => Promise.resolve("0"),
  };
}
