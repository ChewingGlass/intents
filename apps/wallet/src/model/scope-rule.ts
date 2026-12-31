// A scope rule as the registry reads it (`crates/core/spec/src/registry/scope_rule.rs`), and the
// check that decides whether a rule permits an implementation. An allow entry is a rule, optionally
// with ` where <limit> and <limit>` after it. A restriction is `limit:<rule> where <limits>`, and a
// deny is `deny:<rule>`. A restriction permits nothing.

export type ParsedRule =
  | { kind: "org"; organization: string }
  | { kind: "interface"; organization: string; id: string; major: number }
  | { kind: "impl"; organization: string; id: string; version: string };

/// An approved implementation as the scope check sees it: its id and version, and the interface
/// and major version that it implements.
export interface ScopeCandidate {
  id: string;
  version: string;
  interfaceId: string;
  interfaceMajor: number;
}

const ID_PART = /^[A-Za-z0-9._-]+$/;
const NUMBER = /^(0|[1-9]\d{0,4})$/;
const MAX_U16 = 65_535;
const LIMITS_START = " where ";

const numberOf = (digits: string): number | null =>
  NUMBER.test(digits) && Number(digits) <= MAX_U16 ? Number(digits) : null;

/// `organization/name` with each part a registry id part.
function documentId(text: string): { organization: string; id: string } | null {
  const [organization = "", name = "", extra] = text.split("/");

  return extra === undefined && ID_PART.test(organization) && ID_PART.test(name)
    ? { organization, id: text }
    : null;
}

function interfaceRule(text: string): ParsedRule | null {
  const [reference = "", major = "", extra] = text.split("@^");
  const named = documentId(reference);
  const parsed = numberOf(major);
  if (extra !== undefined || named === null || parsed === null) return null;

  return { kind: "interface", ...named, major: parsed };
}

function implementationRule(text: string): ParsedRule | null {
  const [reference = "", version = "", extra] = text.split("@");
  const named = documentId(reference);
  const parts = version.split(".").map(numberOf);
  if (extra !== undefined || named === null || parts.length !== 3) return null;
  if (parts.some((part) => part === null)) return null;

  return { kind: "impl", ...named, version };
}

/// The rule in its one canonical form, or `null`.
export function parseRule(text: string): ParsedRule | null {
  if (text.startsWith("org:")) {
    const organization = text.slice("org:".length);

    return ID_PART.test(organization) ? { kind: "org", organization } : null;
  }

  if (text.startsWith("interface:")) return interfaceRule(text.slice("interface:".length));
  if (text.startsWith("impl:")) return implementationRule(text.slice("impl:".length));

  return null;
}

export function ruleText(rule: ParsedRule): string {
  switch (rule.kind) {
    case "org":
      return `org:${rule.organization}`;
    case "interface":
      return `interface:${rule.id}@^${rule.major}`;
    case "impl":
      return `impl:${rule.id}@${rule.version}`;
    default:
      return rule satisfies never;
  }
}

export type EntryEffect = "allow" | "limit" | "deny";

const PREFIXES: Record<Exclude<EntryEffect, "allow">, string> = { limit: "limit:", deny: "deny:" };

/// The effect that the text of an entry states, and the text after its prefix.
export function entryEffectOf(entry: string): { effect: EntryEffect; body: string } {
  if (entry.startsWith(PREFIXES.limit))
    return { effect: "limit", body: entry.slice(PREFIXES.limit.length) };
  if (entry.startsWith(PREFIXES.deny))
    return { effect: "deny", body: entry.slice(PREFIXES.deny.length) };

  return { effect: "allow", body: entry };
}

/// The rule of an entry, without its prefix and its limits.
export const ruleOfEntry = (entry: string): string => {
  const { body } = entryEffectOf(entry);

  return body.split(LIMITS_START)[0] ?? body;
};

/// The limits of an entry as their texts, such as `to in label book as wallet`.
export function limitsOfEntry(entry: string): string[] {
  const [, limits] = entryEffectOf(entry).body.split(LIMITS_START, 2);

  return limits === undefined ? [] : limits.split(" and ");
}

/// The allow entry of `rule` with `limits`, as the registry's builder reads it.
export const entryText = (rule: string, limits: readonly string[]): string =>
  limits.length === 0 ? rule : `${rule}${LIMITS_START}${limits.join(" and ")}`;

/// The restriction of `rule`: a deny without limits, and a limit with them.
export const restrictionText = (rule: string, limits: readonly string[]): string =>
  limits.length === 0 ? `${PREFIXES.deny}${rule}` : `${PREFIXES.limit}${entryText(rule, limits)}`;

/// The organization that publishes a document, from its id such as `solana.org/token.transfer`.
export const organizationOf = (id: string): string => id.split("/")[0] ?? "";

/// The registry's check: the organization of the implementation, the interface at that major
/// version, or the implementation at that exact version.
export function rulePermits(rule: ParsedRule, candidate: ScopeCandidate): boolean {
  switch (rule.kind) {
    case "org":
      return organizationOf(candidate.id) === rule.organization;
    case "interface":
      return candidate.interfaceId === rule.id && candidate.interfaceMajor === rule.major;
    case "impl":
      return candidate.id === rule.id && candidate.version === rule.version;
    default:
      return rule satisfies never;
  }
}

const namesCandidate = (text: string, candidate: ScopeCandidate): boolean => {
  const rule = parseRule(ruleOfEntry(text));

  return rule !== null && rulePermits(rule, candidate);
};

/// Whether any allow entry of `entries` permits `candidate`. An entry with limits permits some of
/// its intents, so it counts. A restriction permits nothing.
export const rulesPermit = (entries: readonly string[], candidate: ScopeCandidate): boolean =>
  entries.some((text) => entryEffectOf(text).effect === "allow" && namesCandidate(text, candidate));

/// What decides whether a scope runs an implementation: the texts of its allow entries, and the
/// rules of its denies. A limit restriction lets some intents through, so it does not take part.
export interface ScopeRules {
  allows: readonly string[];
  denies: readonly string[];
}

/// The scope rules of a scope view, whose entries are stored apart by their effect.
export const scopeRulesOf = (scope: {
  rules: readonly { rule: string }[];
  restrictions: readonly { rule: string; limits: readonly unknown[] }[];
}): ScopeRules => ({
  allows: scope.rules.map(({ rule }) => rule),
  denies: scope.restrictions.filter(({ limits }) => limits.length === 0).map(({ rule }) => rule),
});

/// Whether a deny of `denies` names `candidate`.
export const deniedBy = (denies: readonly string[], candidate: ScopeCandidate): boolean =>
  denies.some((rule) => namesCandidate(rule, candidate));

/// Whether the scope can run some intent of `candidate`: an allow entry permits it, and no deny
/// names it.
export const scopePermits = (scope: ScopeRules, candidate: ScopeCandidate): boolean =>
  rulesPermit(scope.allows, candidate) && !deniedBy(scope.denies, candidate);

/// The major version of `version`, such as 1 for `1.2.0`.
export const majorOf = (version: string): number => Number(version.split(".")[0] ?? "0");
