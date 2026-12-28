// A rule that another page asks the scope page to allow, such as the command bar's "Allow
// chewing.glass". The scope page opens its confirmation once, so a reload does not repeat it.

let requested: string | null = null;

export function requestAllow(rule: string): void {
  requested = rule;
}

/// The requested rule, which this call clears.
export function takeAllowRequest(): string | null {
  const rule = requested;
  requested = null;

  return rule;
}
