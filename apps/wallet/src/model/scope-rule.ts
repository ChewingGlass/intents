// A scope rule as the registry reads it (`crates/core/spec/src/registry/scope_rule.rs`), and the
// check that decides whether a rule permits an implementation. An entry is a rule, optionally with
// ` where <limit> and <limit>` after it.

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

/// The rule of an entry, without its limits.
export const ruleOfEntry = (entry: string): string => entry.split(LIMITS_START)[0] ?? entry;

/// The limits of an entry as their texts, such as `to in label book`.
export function limitsOfEntry(entry: string): string[] {
  const [, limits] = entry.split(LIMITS_START, 2);

  return limits === undefined ? [] : limits.split(" and ");
}

/// The entry of `rule` with `limits`, as the registry's builder reads it.
export const entryText = (rule: string, limits: readonly string[]): string =>
  limits.length === 0 ? rule : `${rule}${LIMITS_START}${limits.join(" and ")}`;

/// The organization that publishes a document, from its id such as `chewing.glass/token.transfer`.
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

/// Whether any of `rules` permits `candidate`. A rule with limits permits some of its intents, so
/// it counts.
export function rulesPermit(rules: readonly string[], candidate: ScopeCandidate): boolean {
  return rules.some((text) => {
    const rule = parseRule(ruleOfEntry(text));

    return rule !== null && rulePermits(rule, candidate);
  });
}

/// The major version of `version`, such as 1 for `1.2.0`.
export const majorOf = (version: string): number => Number(version.split(".")[0] ?? "0");
