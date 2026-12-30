import { VerifyError } from "#/error";

/// The module's entry points, by the name of the export without its underscores.
const ENTRIES = [
  "verify",
  "landed",
  "signingReview",
  "registryInterface",
  "intentAmounts",
  "guardSteps",
  "interfaceKey",
  "statedAction",
  "programAddress",
  "vectorRelay",
  "vectorSignedMessage",
  "vectorWallet",
] as const;

type Entry = (typeof ENTRIES)[number];

interface Exports {
  memory: WebAssembly.Memory;
  input(len: number): number;
  output(): number;
  entries: ReadonlyMap<Entry, () => number>;
}

async function fetchModule(url: URL | string): Promise<ArrayBuffer> {
  const response = await fetch(url);

  if (!response.ok) {
    throw new VerifyError("noModule", `the verifier module at ${url} answered ${response.status}`);
  }

  return response.arrayBuffer();
}

function exportsOf(instance: WebAssembly.Instance): Exports {
  const { memory, input, output } = instance.exports;
  const notVerifier = () => new VerifyError("noModule", "the module is not the intents verifier");
  const entry = (name: Entry): [Entry, () => number] => {
    const run = instance.exports[name.replace(/[A-Z]/g, (letter) => `_${letter.toLowerCase()}`)];
    if (typeof run !== "function") throw notVerifier();

    return [name, () => Number(run())];
  };

  if (
    !(memory instanceof WebAssembly.Memory) ||
    typeof input !== "function" ||
    typeof output !== "function"
  ) {
    throw notVerifier();
  }

  return {
    memory,
    input: (len) => Number(input(len)),
    output: () => Number(output()),
    entries: new Map(ENTRIES.map(entry)),
  };
}

export class WasmModule {
  readonly #exports: Exports;

  private constructor(exports: Exports) {
    this.#exports = exports;
  }

  static async load(module: BufferSource | URL | string): Promise<WasmModule> {
    const bytes =
      module instanceof URL || typeof module === "string" ? await fetchModule(module) : module;
    const { instance } = await WebAssembly.instantiate(bytes);

    return new WasmModule(exportsOf(instance));
  }

  call(input: Uint8Array, entry: Entry): unknown {
    const run = this.#exports.entries.get(entry);
    if (run === undefined) throw new VerifyError("noModule", `the module has no ${entry}`);
    const inputAt = this.#exports.input(input.length) >>> 0;
    // An input allocation can replace the memory buffer.
    new Uint8Array(this.#exports.memory.buffer, inputAt, input.length).set(input);

    const length = run() >>> 0;
    const output = new Uint8Array(
      this.#exports.memory.buffer,
      this.#exports.output() >>> 0,
      length
    );
    const answer: unknown = JSON.parse(new TextDecoder().decode(output));

    return answer;
  }
}
