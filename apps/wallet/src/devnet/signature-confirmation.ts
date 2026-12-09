// The texts that wait for the owner's approval. A wallet asks with `confirmTexts`, and the page
// shows them in `SignatureConfirmation` before any passkey prompt. One request shows at a time.

export type ConfirmationRequest = {
  texts: readonly string[];
  settle: (approved: boolean) => void;
};

let shown: ConfirmationRequest | null = null;
let waiting: Promise<unknown> = Promise.resolve();
const listeners = new Set<() => void>();

function show(request: ConfirmationRequest | null): void {
  shown = request;
  for (const listener of listeners) listener();
}

export function subscribeToConfirmation(listener: () => void): () => void {
  listeners.add(listener);

  return () => listeners.delete(listener);
}

export const shownConfirmation = (): ConfirmationRequest | null => shown;

/// Resolves true when the owner approves every text. A later request waits for the earlier one.
export function confirmTexts(texts: readonly string[]): Promise<boolean> {
  const answer = waiting.then(
    () =>
      new Promise<boolean>((resolve) => {
        const request: ConfirmationRequest = {
          texts,
          settle: (approved) => {
            if (shown !== request) return;

            show(null);
            resolve(approved);
          },
        };
        show(request);
      })
  );
  waiting = answer;

  return answer;
}
