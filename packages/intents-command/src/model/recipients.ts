// The book entries that name an account a send can pay. A multisig account and a scope are
// accounts of programs, so funds that a send moves there cannot come back.

import { SCOPE_LABEL_KIND } from "./live";
import { OWN_SCOPE_KIND } from "./slot-type";

/// The label kinds of accounts that cannot receive funds. `recipients.test.ts` pins them to the
/// registry's `NOT_RECIPIENT_KINDS`.
export const NOT_RECIPIENT_KINDS: readonly string[] = [SCOPE_LABEL_KIND, OWN_SCOPE_KIND];

export const isRecipientKind = (kind: string): boolean => !NOT_RECIPIENT_KINDS.includes(kind);
