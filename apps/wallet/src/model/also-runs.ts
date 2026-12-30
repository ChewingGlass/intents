/// The note that says what runs beside the text without the owner's signature, such as a guard
/// counter that the fee payer creates, or a stake pool's epoch update that lands first.
export const alsoRunsNotes = (alsoRuns: readonly string[]): string[] =>
  alsoRuns.length === 0 ? [] : [`Also runs without your signature: ${alsoRuns.join(" ")}`];
