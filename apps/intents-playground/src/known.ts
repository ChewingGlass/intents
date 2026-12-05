// What the playground explains about the chain: SDP's own programs' errors, explorer links, and
// amounts. The chosen organizations' lists name programs, mints and vaults (`names.ts`).

/// The custom errors that the playground's attacks end in, by program, then by code. The programs
/// are SDP's registry and bunker, and the Lighthouse program that checks the postconditions.
const PROGRAM_ERRORS: Record<string, Record<string, string>> = {
  RegioizeT7GLF4w7NvnoxFiBxNwGDL4rVm8a4HV5D8g: {
    "0x1784":
      "WrongAssertions: a Lighthouse instruction differs from what the postconditions assert",
    "0x1788": "WrongInstruction: an instruction differs from what the implementation builds",
    "0x178a": "WrongInstructionsHash: the instructions do not hash to the builder's hash",
  },
  L2TExMFKdjpN9kozasaurPirfHy9P8sbXoAN1qA3S95: {
    "0x1771": "an assertion failed, so a guarantee does not hold",
  },
  BunkEknzYbuj2hSwqbLbcpMdF5WuaMqUfQXqmCjqheeC: {
    "0x1772": "WrongSignature: the signature is not the owner's signature of the text",
    "0x1773":
      "InvalidWindow: the text has expired, starts in the future, or outlives the wallet's maximum",
    "0x1774": "StaleNonce: the text's lane already ran a text, or a cancel moved it",
    "0x1775": "BadLane: a bunker has lanes 0 to 7",
  },
};

/// "Registry · WrongInstruction: …" for an RPC error that names a program's custom error. `nameOf`
/// names a program by the lists.
export function programError(
  text: string,
  nameOf: (address: string) => string | null
): string | null {
  const failed = text.match(/Program (\w+) failed: custom program error: (0x[0-9a-f]+)/);

  if (failed === null) return null;

  const [, address = "", code = ""] = failed;
  const program = nameOf(address) ?? shortAddress(address);

  return `${program} refused it · ${PROGRAM_ERRORS[address]?.[code] ?? `custom error ${code}`}`;
}

/// The surfnet, as Solana Explorer reaches it from the browser.
const CLUSTER = `cluster=custom&customUrl=${encodeURIComponent("http://localhost:8899")}`;

export function explorerUrl(kind: "tx" | "address", value: string): string {
  return `https://explorer.solana.com/${kind}/${value}?${CLUSTER}`;
}

/// An amount in its mint's units with the mint's label, or in base units while the decimals load.
export function tokenAmount(
  amount: string,
  mint: string,
  label: string | null,
  decimals?: number
): string {
  const unit = label ?? `${mint.slice(0, 4)}…`;

  return decimals === undefined
    ? `${amount} ${unit}`
    : `${(Number(amount) / 10 ** decimals).toLocaleString()} ${unit}`;
}

export function shortAddress(address: string): string {
  return address.length > 12 ? `${address.slice(0, 4)}…${address.slice(-4)}` : address;
}
