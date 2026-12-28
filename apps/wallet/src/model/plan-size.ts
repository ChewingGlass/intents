// The service refuses a plan whose text or transaction is too large, and asks for fewer intents.
// A plan of several steps then says which step passed the limit and how to sign the rest.

const PLAN_FEWER = /Plan fewer intents\./;

/// The service's refusal of a plan of `steps` steps, with advice when the last step made it too large.
export function planSizeAdvice(message: string, steps: number): string {
  if (steps < 2 || !PLAN_FEWER.test(message)) return message;

  const earlier = steps === 2 ? "step 1" : `steps 1 to ${steps - 1}`;
  return `${message}\nStep ${steps} makes this too large to sign at once. Remove it and sign ${earlier}, then enter it as a new command.`;
}
