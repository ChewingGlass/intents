// What the playground explains about the chain: the intents programs' errors, explorer links, and
// amounts. The chosen organizations' lists name programs, mints and vaults (`names.ts`).

/// The custom errors that the playground's attacks end in, by program, then by code. The programs
/// are the intents registry, which also checks the postconditions.
const PROGRAM_ERRORS: Record<string, Record<string, string>> = {
  RegiWVaiNg2hMJQ6HLysgBx8BkYoxJ27apKVw2Kujky: {
    "0x1784":
      "WrongAssert: end_intent does not follow the instructions with the payer's scratch account",
    "0x1788": "WrongInstruction: an instruction differs from what the implementation builds",
    "0x178a": "WrongInstructionsHash: the instructions do not hash to the builder's hash",
    "0x179d": "PostconditionFailed: a guarantee does not hold after the instructions",
    "0x17ab": "ScratchInSpan: an instruction names the intent scratch account of its segment",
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

/// The cluster's RPC, as Solana Explorer reaches it from the browser.
const CLUSTER = `cluster=custom&customUrl=${encodeURIComponent(import.meta.env.VITE_PLAYGROUND_RPC)}`;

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
