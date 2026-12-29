// The intent of a command, filled from the interface's declarations only (`DESIGN.md`, 4.21). The
// acting address signs, a `new` signer gets a fresh key, a default fills what the command leaves
// out, and each read fills its outputs. The service's matches pick the implementation, and the
// implementation's read binding picks each read's implementation.

import { parseDecimal } from "@intents/client/decimal";
import {
  type AmountDisplay,
  type BatchedRead,
  type Candidate,
  type InterfaceDefinition,
  type InterfaceRead,
  isReadAmount,
  type ReadBinding,
} from "@intents/client/service";
import { chainedAmount, type SlotContext } from "#/choices";
import type { CommandContext } from "#/context";
import { type LookupOutputs, lookedUpOutput, lookupReads } from "#/lookups";
import { type Action, caretRange, implementationName, slotsOf } from "#/model/actions";
import { isAddress } from "#/model/addresses";
import { durationUnit, SLOTS_KIND, secondsOf } from "#/model/durations";
import { ownScopeFills, scopeFills, slotStep, VIA } from "#/model/grammar";
import {
  type Input,
  referencedInput,
  referencedOutput,
  referencedRead,
  roleOf,
  statedReadInputs,
  unitMintOutput,
} from "#/model/inputs";
import { withoutVersion } from "#/model/offered";
import { slotTypeOf, VECTOR_ACCOUNT_KIND } from "#/model/slot-type";
import { inflowInputs, receivesAt, sendsFromSigner } from "#/outflows";
import type { Parsed } from "#/parse";
import { checked } from "#/problems";
import {
  bindingImplementation,
  boundInputs,
  hasOwnInputs,
  ownInputsOf,
} from "./implementation-inputs";
import { statedDecimals } from "./quoted-mint";
import { readInputsOf } from "./read-inputs";
import { refusalOf } from "./refusal";
import type { CommandService, NewKey } from "./service";
import { literalValue, placeholderValue, typedValue } from "./values";

/// One entry of the body of `POST /v1/intents`.
export interface IntentRequest {
  interface: string;
  implementation: string;
  inputs: Record<string, unknown>;
}

export interface Prepared {
  intent: IntentRequest;
  newKeys: NewKey[];
  /// The decimals of each mint that a read's amount reported, such as a swap's minimum.
  decimals: Map<string, number>;
  /// The service's matches of the command's own action, which chose its implementation.
  matched: MatchesCall;
}

/// One `matches` call: the interface version, the body that the page sent, the candidates, and the
/// one that the intent names.
export interface MatchesCall {
  interfaceId: string;
  version: string;
  body: { inputs: Record<string, unknown>; payers: { fee: string } };
  candidates: Candidate[];
  chosen: Candidate;
}

/// The implementations that apply, by the interface's id, which the box offers after `via`.
export type Matches = Map<string, string[]>;

/// `key` names the slot that the problem is about: `via`, or `read:<name>` for a read.
export type Preparation =
  | { kind: "ready"; prepared: Prepared; matches: Matches }
  | { kind: "problem"; key: string; message: string; matches: Matches };

/// A read that the chosen implementation waits for, as one entry of `POST /v1/reads`.
export interface PendingRead {
  read: InterfaceRead;
  body: BatchedRead;
}

/// Which reads a command waits for after the lookups: those that fill an input, every other read when
/// the wallet probes a fit, or the quotes of the bounds that the person states. Quotes take a
/// placeholder in each bound.
type ReadSet = "filling" | "all" | "quotes";

/// How a stated bound takes its value: as the person typed it, or by a placeholder. A probe of every
/// read takes a placeholder only for a bound that the person leaves empty, so a fit needs no bound.
type BoundFill = "typed" | "placeholder" | "placeholderWhenEmpty";

const BOUND_FILLS: Record<ReadSet, BoundFill> = {
  filling: "typed",
  all: "placeholderWhenEmpty",
  quotes: "placeholder",
};

/// A lookup read's outputs, and the implementation that answered it.
interface Lookup {
  implementation: string;
  outputs: Inputs;
}

type Bindings = Readonly<Record<string, string | ReadBinding>>;

/// A command whose implementation applies: its inputs, and the reads that fill the rest.
export interface Applied {
  action: Action;
  chosen: Candidate;
  inputs: Inputs;
  reads: PendingRead[];
}

class Problem extends Error {
  constructor(
    readonly key: string,
    message: string
  ) {
    super(message);
  }
}

type Inputs = Record<string, unknown>;

const RENT_CAP = "rentCap";

/// Whether the action stores a transaction for a multisig's vault and can state its rent cap.
const statesProposalRent = ({ definition }: Action): boolean =>
  definition.inputs.some(({ name }) => name === RENT_CAP) &&
  definition.inputs.some(({ type }) => type === "intent");

function isIntentRequest(value: unknown): value is IntentRequest {
  return typeof value === "object" && value !== null && "interface" in value && "inputs" in value;
}

function isDecimal(value: unknown): value is { decimal: string } {
  return (
    typeof value === "object" &&
    value !== null &&
    "decimal" in value &&
    typeof value.decimal === "string"
  );
}

function exactUnits(name: string, value: string, decimals: number): string {
  const parsed = parseDecimal(value);
  const whole = parsed.kind === "valid" ? parsed.whole : undefined;
  const fraction = parsed.kind === "valid" ? parsed.fraction : "";
  if (
    whole === undefined ||
    !Number.isInteger(decimals) ||
    decimals < 0 ||
    decimals > 255 ||
    fraction.length > decimals
  )
    throw new Problem(name, "This token does not allow that many decimal places.");

  const units = BigInt(whole + fraction.padEnd(decimals, "0"));
  if (units > (1n << 64n) - 1n) throw new Problem(name, "The amount is above the maximum.");

  return units.toString();
}

const isApplied = (candidate: Candidate) => candidate.approved && candidate.status === "applies";

/// A shielded implementation spends a private balance. `via` must name it when a public one applies.
function publicFirst(applied: Candidate[]): Candidate[] {
  const open = applied.filter((candidate) => candidate.recipe !== "shielded");
  return open.length > 0 ? open : applied;
}

/// One command's preparation: the context it reads, and what it gathers on the way.
class Preparer {
  readonly matches: Matches = new Map();
  readonly calls = new Map<string, MatchesCall>();
  readonly newKeys: NewKey[] = [];
  readonly decimals = new Map<string, number>();
  readonly lookedUp = new Map<string, Lookup>();

  constructor(
    readonly context: CommandContext,
    readonly service: CommandService,
    readonly feePayer: string
  ) {}

  /// `nested` marks a stated intent, which runs later for another signer. Its implementation's
  /// stated signers stand in for each new key, so the page makes none.
  async intentOf(parsed: Parsed, nested = false): Promise<IntentRequest> {
    const { action, chosen, inputs, reads } = await this.applied(parsed, nested);
    if (!nested) await this.refuseOwnRecipient(parsed, chosen, inputs);
    const outputs = await Promise.all(
      reads.map(async (pending) => ({ read: pending.read, outputs: await this.answer(pending) }))
    );

    const filled = { ...inputs, ...readFilled(action, outputs) };

    const intent = {
      interface: `${action.id}@${action.version}`,
      implementation: `${chosen.id}@${chosen.version}`,
      inputs: nested
        ? await this.baseUnitInputs(action, filled, null, recipeMintAmounts(action.definition))
        : {
            ...(await this.withProposalRent(action, filled)),
            ...this.chainedInputs(parsed, action),
          },
    };

    return nested ? this.resolveNestedAmounts(intent, parsed.acting.address) : intent;
  }

  /// Each amount that reads an earlier intent of the plan, as the reference that the plan takes.
  private chainedInputs(parsed: Parsed, action: Action): Inputs {
    const slot = slotOf(parsed, action, this.context);
    const chained = slotsOf(action).flatMap((step) => {
      const source = chainedAmount(step, parsed.values[step.key] ?? "", slot);
      return source === undefined ? [] : [[step.key, { from: source.from }] as const];
    });

    return Object.fromEntries(chained);
  }

  private async resolveNestedAmounts(intent: IntentRequest, payer: string): Promise<IntentRequest> {
    const amount = Object.entries(intent.inputs).find(([, value]) => isDecimal(value));
    if (amount === undefined) return intent;

    try {
      const resolve = this.service.resolveIntentAmounts;
      if (resolve === undefined)
        throw new Error("The wallet cannot check which token this amount is in.");

      return { ...intent, inputs: await resolve(intent, payer) };
    } catch (error) {
      throw new Problem(amount[0], errorText(error));
    }
  }

  /// A proposal that states no rent cap lets the vault lose nothing beyond its transaction's
  /// outflows, so a transaction that creates an account never executes (`DESIGN.md`, 4.7.1). It
  /// states the rent that the service measures, and the member signs the text that states it.
  private async withProposalRent(action: Action, inputs: Inputs): Promise<Inputs> {
    const { multisig, transaction, rentCap } = inputs;
    if (!statesProposalRent(action) || (rentCap ?? null) !== null) return inputs;
    if (typeof multisig !== "string" || !isIntentRequest(transaction)) return inputs;

    const rent = await this.service.proposalRent(multisig, transaction);
    return rent === "0" ? inputs : { ...inputs, rentCap: rent };
  }

  /// A send whose implementation lands an inflow at the acting address sends nothing anywhere, and
  /// its plan fails a guarantee. The implementation states the inflow when its interface does not.
  /// An interface that states it, such as a withdrawal to the owner, answers for that input.
  private async refuseOwnRecipient(parsed: Parsed, chosen: Candidate, inputs: Inputs) {
    const { action } = parsed;
    if (action === null || !sendsFromSigner(action)) return;

    const document = await this.service.implementationDocument(chosen.id, chosen.version);
    const own = inflowInputs(document.postConditions ?? []).find(
      (key) => !receivesAt(action, key) && inputs[key] === parsed.acting.address
    );
    if (own !== undefined) throw new Problem(own, `${parsed.values[own] ?? own} is the sender`);
  }

  /// The implementation that applies to the command, its inputs, and the reads that fill the rest.
  async applied(parsed: Parsed, nested = false, readSet: ReadSet = "filling"): Promise<Applied> {
    const { action } = parsed;
    if (action === null) throw new Problem(VIA, "the command names no action");

    const slot = slotOf(parsed, action, this.context);
    const stated = await this.statedInputs(parsed, slot, nested, BOUND_FILLS[readSet]);
    const given = { ...stated, ...this.defaults(action, stated) };
    const inputs = { ...given, ...(await this.lookups(action, given, slot)) };
    const { chosen, own } = await this.implementation(action, inputs, parsed, slot);
    const reads = readsIn(action, readSet);
    const bindings = await this.bindings(chosen, reads);
    const probe = nested || readSet === "filling" ? null : chosen;
    const deferred = new Set([
      ...amountsOfReadMints(action.definition),
      ...(nested ? recipeMintAmounts(action.definition) : []),
    ]);
    const converted =
      nested || reads.length > 0
        ? await this.baseUnitInputs(action, inputs, probe, deferred)
        : inputs;
    const pending = await Promise.all(
      reads.map((read) =>
        this.pendingRead(read, bindings[read.name], { ...converted, ...own }, slot)
      )
    );
    const intentInputs = nested ? converted : inputs;

    return { action, chosen, inputs: { ...intentInputs, ...own }, reads: pending };
  }

  /// The candidates of the command as it stands, for a probe. A new key takes none, a bound takes a
  /// placeholder, and a lookup input stays out.
  async candidatesOf(parsed: Parsed): Promise<Candidate[]> {
    const { action } = parsed;
    if (action === null) return [];

    const slot = slotOf(parsed, action, this.context);
    const stated = await this.statedInputs(parsed, slot, true, "placeholder");
    const inputs = { ...stated, ...this.defaults(action, stated) };
    return this.service.matches(action.id, action.version, {
      inputs,
      payers: { fee: this.feePayer },
    });
  }

  /// What every lookup read of the command finds, whatever the command states. Each bound that the
  /// person states takes a placeholder.
  async lookupsOf(parsed: Parsed): Promise<LookupOutputs> {
    const { action } = parsed;
    if (action === null) throw new Problem(VIA, "the command names no action");

    const slot = slotOf(parsed, action, this.context);
    const stated = await this.statedInputs(parsed, slot, false, "placeholder");
    await this.runLookups(
      lookupReads(action),
      { ...stated, ...this.defaults(action, stated) },
      slot
    );

    return this.lookupOutputs();
  }

  /// Each lookup input that the command leaves out. Its read runs before the implementation is
  /// chosen, because an implementation's `applies` may test the input.
  private async lookups(action: Action, given: Inputs, slot: SlotContext): Promise<Inputs> {
    const open = action.definition.inputs.flatMap((input) => {
      const role = roleOf(input);
      return role.kind === "lookup" && !(input.name in given) ? [{ input, role }] : [];
    });
    const reads = lookupReads(action).filter((read) =>
      open.some(({ role }) => role.read === read.name)
    );

    await this.runLookups(reads, given, slot);

    return Object.fromEntries(
      open.map(({ input, role }) => [
        input.name,
        this.lookedUp.get(role.read)?.outputs[role.output],
      ])
    );
  }

  /// No implementation is chosen yet, so no binding picks a lookup's implementation. Each takes the
  /// one implementation of its read interface that applies.
  private async runLookups(reads: InterfaceRead[], given: Inputs, slot: SlotContext) {
    const answered = await Promise.all(
      reads.map(async (read) => {
        const pending = await this.pendingRead(read, undefined, given, slot);
        const implementation = pending.body.implementation ?? "";
        return [read.name, { implementation, outputs: await this.answer(pending) }] as const;
      })
    );

    for (const [name, lookup] of answered) this.lookedUp.set(name, lookup);
  }

  private lookupOutputs(): LookupOutputs {
    return new Map([...this.lookedUp].map(([name, lookup]) => [name, lookup.outputs]));
  }

  /// The chosen implementation's read bindings. One that binds a lookup to another implementation
  /// than the one that ran is a problem, because the lookup's value already picked the implementation.
  private async bindings(chosen: Candidate, reads: InterfaceRead[]): Promise<Bindings> {
    if (reads.length === 0 && this.lookedUp.size === 0) return {};

    const bindings: Bindings =
      (await this.service.implementationDocument(chosen.id, chosen.version)).reads ?? {};
    const unlike = [...this.lookedUp].find(([read, lookup]) => {
      const bound = bindingImplementation(bindings[read]);
      return bound !== undefined && withoutVersion(bound) !== withoutVersion(lookup.implementation);
    });

    if (unlike !== undefined) {
      const [read, lookup] = unlike;
      throw new Problem(
        `read:${read}`,
        `${chosen.id} binds the ${read} read to another implementation than ${lookup.implementation}`
      );
    }

    return bindings;
  }

  /// `probe` is the chosen implementation of a quote or a fit probe. The service answers those reads
  /// itself, so its base units of an amount whose mint only the implementation names add no trust.
  /// The intent takes only units that the wallet converts. Each `deferred` amount stays a decimal,
  /// because its mint is known only once a read answers. The inputs of an implementation stay as given.
  private async baseUnitInputs(
    action: Action,
    inputs: Inputs,
    probe: Candidate | null,
    deferred: ReadonlySet<string>
  ): Promise<Inputs> {
    const entries = await Promise.all(
      action.definition.inputs.map(async (input) => {
        const value = inputs[input.name];
        if (!isDecimal(value) || deferred.has(input.name)) {
          if (Array.isArray(value) && value.some(isDecimal))
            throw new Problem(input.name, "Decimal amount lists need verified units.");

          return [input.name, value] as const;
        }

        const unit = input.display?.amount;
        const units = probe === null ? null : this.probeUnits(probe, input.name, unit);
        if (units !== null) return [input.name, units] as const;

        const decimals = await this.amountDecimals(input.name, unit, inputs);
        return [input.name, exactUnits(input.name, value.decimal, decimals)] as const;
      })
    );

    return { ...inputs, ...Object.fromEntries(entries) };
  }

  /// The service's base units of an amount whose mint is an output that no lookup found.
  private probeUnits(probe: Candidate, name: string, unit: AmountDisplay | undefined) {
    const mint = unit !== undefined && "mint" in unit ? unit.mint : null;
    if (mint === null || referencedOutput(mint) === null) return null;
    if (lookedUpOutput(this.lookupOutputs(), mint) !== undefined) return null;

    const units = probe.inputs?.[name];
    return typeof units === "string" && /^\d+$/.test(units) ? units : null;
  }

  private async amountDecimals(
    name: string,
    unit: NonNullable<Input["display"]>["amount"],
    inputs: Inputs
  ): Promise<number> {
    if (unit === undefined) throw new Problem(name, "The amount has no unit.");

    if ("decimals" in unit) {
      const decimals = statedDecimals(unit, inputs);
      if (decimals === null)
        throw new Problem(name, "The wallet cannot find this token's decimals.");

      return decimals;
    }

    const reference = referencedInput(unit.mint);
    const mint =
      reference === null
        ? (lookedUpOutput(this.lookupOutputs(), unit.mint) ?? unit.mint)
        : inputs[reference];
    if (typeof mint !== "string" || !isAddress(mint))
      throw new Problem(
        name,
        "The wallet does not know which token this amount is in. Enter the token first."
      );

    return this.service.mintDecimals(mint);
  }

  /// Every input but the defaults: the acting address, new keys, typed values, the scope's value,
  /// a nested intent, and a placeholder for each read's output.
  private async statedInputs(
    parsed: Parsed,
    slot: SlotContext,
    nested: boolean,
    bounds: BoundFill
  ): Promise<Inputs> {
    const entries = await Promise.all(
      slot.action.definition.inputs.map(async (input): Promise<[string, unknown] | null> => {
        const value = await this.statedValue(input, parsed, slot, nested, bounds);
        return value === undefined ? null : [input.name, value];
      })
    );

    return Object.fromEntries(entries.filter((entry) => entry !== null));
  }

  /// The value of an input, or undefined for a default, which `defaults` fills.
  private async statedValue(
    input: Input,
    parsed: Parsed,
    slot: SlotContext,
    nested: boolean,
    bounds: BoundFill
  ): Promise<unknown> {
    const role = roleOf(input);
    const type = slotTypeOf(input);
    const typed = parsed.values[input.name];

    switch (role.kind) {
      case "acting":
        return type?.labelKind === VECTOR_ACCOUNT_KIND
          ? signingVectorAccount(input, slot)
          : parsed.acting.address;
      case "newKey":
        return nested ? null : this.freshKey();
      case "read":
        return readValue(input, slot, typed, bounds);
      case "lookup":
        return typed === undefined || typed === "" || type === null
          ? undefined
          : typedValue(slotStep(input.name, input.name, type), typed, slot);
      case "option":
        if (typed === undefined) return role.fallback === null ? null : undefined;
        return type === null
          ? null
          : typedValue(slotStep(input.name, input.name, type), typed, slot);
      case "stated":
        if (filledByScope(input, parsed, typed)) return scopeValue(parsed, slot);
        if (type?.kind === "intent") {
          const inner = parsed.nested;
          if (inner === null) return null;

          return this.intentOf(inner.parsed, true).catch((error: unknown) => {
            if (error instanceof Problem)
              throw new Problem(`${inner.key}/${error.key}`, error.message);
            throw error;
          });
        }
        return type === null
          ? null
          : typedValue(slotStep(input.name, input.name, type), typed ?? "", slot);
    }
  }

  private async freshKey(): Promise<string> {
    const key = await this.service.newKey();
    this.newKeys.push(key);
    return key.address;
  }

  /// A default in slots from a duration input, such as a builder's wait from a version's wait, at the
  /// wallet's measured slot time. Every other default stays as it is.
  private inSlots(action: Action, input: Input, other: string | null, value: unknown): unknown {
    const source = action.definition.inputs.find((one) => one.name === other);
    const unit = source === undefined ? null : durationUnit(slotTypeOf(source)?.labelKind ?? null);
    if (slotTypeOf(input)?.labelKind !== SLOTS_KIND || unit === null) return value;

    const perSlot = this.context.wallet.secondsPerSlot;
    if (perSlot === undefined || perSlot <= 0)
      throw new Problem(input.name, "The wallet has not measured the slot time yet. Try again.");

    const seconds = Number(secondsOf(BigInt(String(value)), unit));
    return String(Math.ceil(seconds / perSlot));
  }

  /// Each default that the command leaves out: a literal, or another input's value.
  private defaults(action: Action, stated: Inputs): Inputs {
    const entries = action.definition.inputs.flatMap((input) => {
      const role = roleOf(input);
      const type = slotTypeOf(input);
      if (role.kind !== "option" || role.fallback === null || input.name in stated || type === null)
        return [];

      const other = typeof role.fallback === "string" ? referencedInput(role.fallback) : null;
      const value = other === null ? literalValue(type, role.fallback) : stated[other];
      return [[input.name, this.inSlots(action, input, other, value)] as const];
    });

    return Object.fromEntries(entries);
  }

  /// Asks the service which implementations apply, and keeps the call with the one chosen. An
  /// implementation with own inputs is asked again with them, because its `applies` may test them.
  private async implementation(
    action: Action,
    inputs: Inputs,
    parsed: Parsed,
    slot: SlotContext
  ): Promise<{ chosen: Candidate; own: Inputs }> {
    const payers = { fee: this.feePayer };
    const first = await this.service.matches(action.id, action.version, { inputs, payers });
    const owned = await this.withOwnInputs(action, first, inputs, slot);
    const candidates = owned.map((entry) => entry.candidate);
    const typedLast = Object.keys(parsed.values).at(-1) ?? null;
    const chosen = this.chosen(action, candidates, parsed.values[VIA] ?? "", typedLast);
    const own = owned.find((entry) => entry.candidate === chosen)?.own ?? {};
    this.calls.set(action.id, {
      interfaceId: action.id,
      version: action.version,
      body: { inputs: { ...inputs, ...own }, payers },
      candidates,
      chosen,
    });

    return { chosen, own };
  }

  /// Each candidate with the own inputs that it fills, as `matches` finds it with them.
  private async withOwnInputs(
    action: Action,
    candidates: Candidate[],
    inputs: Inputs,
    slot: SlotContext
  ): Promise<{ candidate: Candidate; own: Inputs }[]> {
    const owning = candidates.filter(
      (candidate) =>
        candidate.approved && hasOwnInputs(this.context.offered, action.id, candidate.id)
    );
    if (owning.length === 0) return candidates.map((candidate) => ({ candidate, own: {} }));

    const deferred = amountsOfReadMints(action.definition);
    const converted = await this.baseUnitInputs(action, inputs, null, deferred).catch(() => inputs);
    return Promise.all(
      candidates.map(async (candidate) => {
        if (!owning.includes(candidate)) return { candidate, own: {} };

        const document = await this.service.implementationDocument(candidate.id, candidate.version);
        const own = await ownInputsOf(document, converted, slot, this.service);
        if (Object.keys(own).length === 0) return { candidate, own };

        const body = { inputs: { ...inputs, ...own }, payers: { fee: this.feePayer } };
        const again = await this.service.matches(action.id, action.version, body);
        return { candidate: again.find((entry) => entry.id === candidate.id) ?? candidate, own };
      })
    );
  }

  /// The implementation that `via` names, or the one that applies.
  private chosen(
    action: Action,
    candidates: Candidate[],
    via: string,
    typedLast: string | null
  ): Candidate {
    const applied = candidates.filter(isApplied);
    this.matches.set(
      action.id,
      applied.map((candidate) => candidate.id)
    );

    const spoken = via.toLowerCase().replaceAll("-", " ");
    const named = applied.find(
      (candidate) => candidate.id === via || implementationName(candidate.id, action.id) === spoken
    );
    if (via !== "" && named === undefined)
      throw new Problem(VIA, `${via} does not apply to these values`);
    if (named !== undefined) return named;

    const [only, second] = publicFirst(applied);
    const refusal = only === undefined ? refusalOf(action, candidates, typedLast) : null;
    if (refusal !== null) throw new Problem(refusal.input, refusal.message);
    if (only === undefined) {
      const reasons = candidates.map(
        (candidate) =>
          `${implementationName(candidate.id, action.id)}: ${candidate.reason ?? candidate.status}`
      );
      throw new Problem(VIA, ["No route can run this with these values.", ...reasons].join("\n"));
    }
    if (second !== undefined)
      throw new Problem(VIA, "More than one route can run this. Pick one with via.");

    return only;
  }

  /// A binding object also binds the read implementation's own inputs, such as an Orca quote's pool.
  private async pendingRead(
    read: InterfaceRead,
    binding: string | ReadBinding | undefined,
    inputs: Inputs,
    slot: SlotContext
  ): Promise<PendingRead> {
    const definition = this.context.offered.definitions.get(withoutVersion(read.interface));
    if (definition === undefined)
      throw new Problem(`read:${read.name}`, `the registry offers no ${read.interface}`);

    const readInputs = {
      ...readInputsOf(read, definition, inputs, slot),
      ...boundInputs(binding, inputs),
    };
    const bound = bindingImplementation(binding);
    try {
      const implementation = bound ?? (await this.readImplementation(read, definition, readInputs));
      return { read, body: { interface: read.interface, implementation, inputs: readInputs } };
    } catch (error) {
      throw readProblem(read, error);
    }
  }

  /// The read's outputs in base units. Its amounts' decimals join `decimals`.
  private async answer(pending: PendingRead): Promise<Inputs> {
    try {
      const answer = await this.service.read(pending.body);
      for (const value of Object.values(answer.outputs).filter(isReadAmount))
        this.decimals.set(value.mint, value.decimals);

      return Object.fromEntries(
        Object.entries(answer.outputs).map(([name, value]) => [name, baseUnitsOf(value)])
      );
    } catch (error) {
      throw readProblem(pending.read, error);
    }
  }

  /// Without a binding, the one implementation of the read interface that applies.
  private async readImplementation(
    read: InterfaceRead,
    definition: InterfaceDefinition,
    inputs: Inputs
  ) {
    const candidates = await this.service.matches(definition.id, definition.version, {
      inputs,
      payers: { fee: this.feePayer },
    });
    const applied = candidates.filter(isApplied);
    const [only] = applied;
    if (only === undefined)
      throw new Problem(`read:${read.name}`, `no implementation of the ${read.name} read applies`);
    if (applied.length > 1)
      throw new Problem(
        `read:${read.name}`,
        `${applied.length} implementations of the ${read.name} read apply`
      );

    return caretRange(only.id, only.version);
  }
}

const errorText = (error: unknown) => (error instanceof Error ? error.message : String(error));

/// A stored command runs as its multisig or later without the owner, and no Vector account signs it.
function signingVectorAccount(input: Input, { context, acting }: SlotContext): string {
  const { vault, vectorAccount } = context.wallet;
  if (vectorAccount === undefined || acting.stored === true || acting.address !== vault)
    throw new Problem(
      input.name,
      "Only the bunker itself can sign this. A proposal or a stored command cannot."
    );

  return vectorAccount;
}

function readProblem(read: InterfaceRead, error: unknown): Problem {
  return error instanceof Problem
    ? error
    : new Problem(`read:${read.name}`, `The ${read.name} read failed: ${errorText(error)}`);
}

/// A read's input: a placeholder until the read runs, or the bound that the person states.
function readValue(
  input: Input,
  slot: SlotContext,
  typed: string | undefined,
  bounds: BoundFill
): unknown {
  const type = slotTypeOf(input);
  const option = slot.action.phrase.options.find(
    (entry) => entry.required && entry.slot.key === input.name
  );
  const empty = typed === undefined || typed === "";
  const placeholder = bounds === "placeholder" || (bounds === "placeholderWhenEmpty" && empty);

  if (option === undefined || placeholder) return type === null ? null : placeholderValue(type);
  if (empty) throw new Problem(input.name, `Enter ${option.slot.label}.`);

  return typedValue(option.slot, typed, slot);
}

function slotOf(parsed: Parsed, action: Action, context: CommandContext): SlotContext {
  return { context, action, values: parsed.values, acting: parsed.acting };
}

/// The reads of `readSet`, by the inputs that each read's outputs fill. A read that fills no input or
/// output of the interface fills only implementation inputs, which the chosen implementation reads.
function readsIn(action: Action, readSet: ReadSet): InterfaceRead[] {
  const explicit = statedReadInputs(action.definition);
  const lookups = new Set(lookupReads(action).map((read) => read.name));
  const fills = (read: InterfaceRead, stated: boolean) =>
    action.definition.inputs.some((input) => {
      const role = roleOf(input);
      return role.kind === "read" && role.read === read.name && explicit.has(input.name) === stated;
    });
  const fillsInterface = (read: InterfaceRead) =>
    [...action.definition.inputs, ...action.definition.outputs].some(
      (field) => referencedRead(field.from) === read.name
    );

  const wanted: Record<ReadSet, (read: InterfaceRead) => boolean> = {
    filling: (read) => fills(read, false),
    all: (read) => !lookups.has(read.name) && fillsInterface(read),
    quotes: (read) => fills(read, true),
  };
  return (action.definition.reads ?? []).filter(wanted[readSet]);
}

/// Each input that a read's output fills.
function readFilled(action: Action, answered: { read: InterfaceRead; outputs: Inputs }[]): Inputs {
  const explicit = statedReadInputs(action.definition);
  const filled = action.definition.inputs.flatMap((input) => {
    const role = roleOf(input);
    if (role.kind !== "read" || explicit.has(input.name)) return [];

    const output = answered.find((entry) => entry.read.name === role.read)?.outputs[role.output];
    return [[input.name, output] as const];
  });

  return Object.fromEntries(filled);
}

/// The amounts whose mint a read fills, such as a collect's `minA`.
function amountsOfReadMints(definition: InterfaceDefinition): ReadonlySet<string> {
  const amounts = definition.inputs.filter((input) => unitMintOutput(definition, input) !== null);
  return new Set(amounts.map((input) => input.name));
}

function recipeMintAmounts(definition: InterfaceDefinition): ReadonlySet<string> {
  const amounts = definition.inputs.filter((input) => {
    const unit = input.display?.amount;
    return unit !== undefined && "mint" in unit && referencedOutput(unit.mint) !== null;
  });

  return new Set(amounts.map((input) => input.name));
}

/// A read returns an amount with its decimals. An input takes its base units.
function baseUnitsOf(value: unknown): unknown {
  return typeof value === "object" && value !== null && "amount" in value ? value.amount : value;
}

/// The implementation that applies to the command and the reads it waits for, or null when none
/// applies. It sends only the lookup reads.
export async function appliedCommand(
  parsed: Parsed,
  context: CommandContext,
  service: CommandService,
  feePayer: string
): Promise<Applied | null> {
  try {
    return await new Preparer(context, service, feePayer).applied(parsed, false, "all");
  } catch (error) {
    if (error instanceof Problem) return null;
    throw error;
  }
}

/// `matches` holds the implementations that apply, so a caller can tell when none does.
export type QuotedCommand =
  | { kind: "applied"; applied: Applied }
  | { kind: "problem"; message: string; matches: Matches };

/// What every lookup read of the command finds. It picks no implementation.
/// The candidates of a command that a probe fills, with the service's refusals.
export function probedCandidates(
  parsed: Parsed,
  context: CommandContext,
  service: CommandService,
  feePayer: string
): Promise<Candidate[]> {
  return new Preparer(context, service, feePayer).candidatesOf(parsed);
}

export async function lookedUpCommand(
  parsed: Parsed,
  context: CommandContext,
  service: CommandService,
  feePayer: string
): Promise<LookupOutputs> {
  return new Preparer(context, service, feePayer).lookupsOf(parsed);
}

/// The implementation that applies to the command and the quote reads of its stated bounds. It
/// sends only the lookup reads.
export async function quotedCommand(
  parsed: Parsed,
  context: CommandContext,
  service: CommandService,
  feePayer: string
): Promise<QuotedCommand> {
  const preparer = new Preparer(context, service, feePayer);

  try {
    return { kind: "applied", applied: await preparer.applied(parsed, false, "quotes") };
  } catch (error) {
    if (!(error instanceof Problem)) throw error;
    return { kind: "problem", message: error.message, matches: preparer.matches };
  }
}

/// Whether the scope fills the input: a multisig's page fills its multisig, and a wallet fills its
/// own scope unless the command names another.
const filledByScope = (input: Input, parsed: Parsed, typed: string | undefined): boolean =>
  scopeFills(input, parsed.acting.scope) ||
  (ownScopeFills(input, parsed.acting.scope) && (typed ?? "") === "");

const scopeValue = (parsed: Parsed, slot: SlotContext): string | null =>
  parsed.acting.scope === "multisig"
    ? (parsed.acting.multisig?.address ?? null)
    : (slot.context.wallet.ownScope ?? null);

export async function prepare(
  parsed: Parsed,
  context: CommandContext,
  service: CommandService,
  feePayer: string
): Promise<Preparation> {
  const preparer = new Preparer(context, service, feePayer);

  try {
    const checks = checked(parsed, context);
    const issue = Object.entries(checks.problems)[0];
    if (issue !== undefined) throw new Problem(issue[0], issue[1]);

    const missing = checks.missing[0];
    if (missing !== undefined) throw new Problem(missing, "Enter a value for this input.");

    const intent = await preparer.intentOf(parsed);
    const matched = preparer.calls.get(parsed.action?.id ?? "");
    if (matched === undefined) throw new Problem(VIA, "the command names no action");

    const { newKeys, decimals } = preparer;
    return {
      kind: "ready",
      prepared: { intent, newKeys, decimals, matched },
      matches: preparer.matches,
    };
  } catch (error) {
    if (!(error instanceof Problem)) throw error;
    return { kind: "problem", key: error.key, message: error.message, matches: preparer.matches };
  }
}
