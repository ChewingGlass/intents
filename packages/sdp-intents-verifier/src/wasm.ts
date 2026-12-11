import { VerifyError } from "#/error";

interface Exports {
  memory: WebAssembly.Memory;
  input(len: number): number;
  verify(): number;
  landed(): number;
  bunker(): number;
  ownedBunkers(): number;
  bunkerRelay(): number;
  ownerReview(): number;
  signingReview(): number;
  registryInterface(): number;
  intentAmounts(): number;
  ownerMessages(): number;
  signedMessage(): number;
  ownerSignature(): number;
  programAddress(): number;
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
    bunker,
    owned_bunkers,
    bunker_relay,
    owner_review,
    signing_review,
    registry_interface,
    intent_amounts,
    owner_messages,
    signed_message,
    owner_signature,
    program_address,
    output,
  } = instance.exports;

  if (
    !(memory instanceof WebAssembly.Memory) ||
    typeof input !== "function" ||
    typeof verify !== "function" ||
    typeof landed !== "function" ||
    typeof bunker !== "function" ||
    typeof owned_bunkers !== "function" ||
    typeof bunker_relay !== "function" ||
    typeof owner_review !== "function" ||
    typeof signing_review !== "function" ||
    typeof registry_interface !== "function" ||
    typeof intent_amounts !== "function" ||
    typeof owner_messages !== "function" ||
    typeof signed_message !== "function" ||
    typeof owner_signature !== "function" ||
    typeof program_address !== "function" ||
    typeof output !== "function"
  ) {
    throw new VerifyError("noModule", "the module is not the SDP verifier");
  }

  return {
    memory,
    input: (len) => Number(input(len)),
    verify: () => Number(verify()),
    landed: () => Number(landed()),
    bunker: () => Number(bunker()),
    ownedBunkers: () => Number(owned_bunkers()),
    bunkerRelay: () => Number(bunker_relay()),
    ownerReview: () => Number(owner_review()),
    signingReview: () => Number(signing_review()),
    registryInterface: () => Number(registry_interface()),
    intentAmounts: () => Number(intent_amounts()),
    ownerMessages: () => Number(owner_messages()),
    signedMessage: () => Number(signed_message()),
    ownerSignature: () => Number(owner_signature()),
    programAddress: () => Number(program_address()),
    output: () => Number(output()),
  };
}

type Entry =
  | "verify"
  | "landed"
  | "bunker"
  | "ownedBunkers"
  | "bunkerRelay"
  | "ownerReview"
  | "signingReview"
  | "registryInterface"
  | "intentAmounts"
  | "ownerMessages"
  | "signedMessage"
  | "ownerSignature"
  | "programAddress";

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
    const inputAt = this.#exports.input(input.length) >>> 0;
    // An input allocation can replace the memory buffer.
    new Uint8Array(this.#exports.memory.buffer, inputAt, input.length).set(input);

    const length = this.#exports[entry]() >>> 0;
    const output = new Uint8Array(
      this.#exports.memory.buffer,
      this.#exports.output() >>> 0,
      length
    );
    const answer: unknown = JSON.parse(new TextDecoder().decode(output));

    return answer;
  }
}
