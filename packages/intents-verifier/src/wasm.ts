import { VerifyError } from "#/error";

interface Exports {
  memory: WebAssembly.Memory;
  input(len: number): number;
  verify(): number;
  landed(): number;
  signingReview(): number;
  registryInterface(): number;
  intentAmounts(): number;
  /// The private bunker's derivation messages. A module built without them has none.
  ownerMessages: (() => number) | null;
  programAddress(): number;
  vectorRelay(): number;
  vectorSignedMessage(): number;
  output(): number;
}

async function fetchModule(url: URL | string): Promise<ArrayBuffer> {
  const response = await fetch(url);

  if (!response.ok) {
    throw new VerifyError("noModule", `the verifier module at ${url} answered ${response.status}`);
  }

  return response.arrayBuffer();
}

function exportsOf(instance: WebAssembly.Instance): Exports {
  const {
    memory,
    input,
    verify,
    landed,
    signing_review,
    registry_interface,
    intent_amounts,
    owner_messages,
    program_address,
    vector_relay,
    vector_signed_message,
    output,
  } = instance.exports;

  if (
    !(memory instanceof WebAssembly.Memory) ||
    typeof input !== "function" ||
    typeof verify !== "function" ||
    typeof landed !== "function" ||
    typeof signing_review !== "function" ||
    typeof registry_interface !== "function" ||
    typeof intent_amounts !== "function" ||
    typeof program_address !== "function" ||
    typeof vector_relay !== "function" ||
    typeof vector_signed_message !== "function" ||
    typeof output !== "function"
  ) {
    throw new VerifyError("noModule", "the module is not the intents verifier");
  }

  return {
    memory,
    input: (len) => Number(input(len)),
    verify: () => Number(verify()),
    landed: () => Number(landed()),
    signingReview: () => Number(signing_review()),
    registryInterface: () => Number(registry_interface()),
    intentAmounts: () => Number(intent_amounts()),
    ownerMessages: typeof owner_messages === "function" ? () => Number(owner_messages()) : null,
    programAddress: () => Number(program_address()),
    vectorRelay: () => Number(vector_relay()),
    vectorSignedMessage: () => Number(vector_signed_message()),
    output: () => Number(output()),
  };
}

type Entry =
  | "verify"
  | "landed"
  | "signingReview"
  | "registryInterface"
  | "intentAmounts"
  | "ownerMessages"
  | "programAddress"
  | "vectorRelay"
  | "vectorSignedMessage";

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
    const run = this.#exports[entry];
    if (run === null) throw new VerifyError("noModule", `the verifier module has no ${entry} call`);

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
