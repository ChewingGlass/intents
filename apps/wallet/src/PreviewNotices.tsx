import { Link } from "@solana/ui/link";

import { type VersionFacts, versionNotices } from "@/model/version-notices";
import { Warning } from "@/ScopeSettings";

/// The version and builder notices of a preview, each with its link when it has one.
export function PreviewNotices(props: { facts: VersionFacts }) {
  return versionNotices(props.facts).map((notice) => (
    <Warning key={notice.text}>
      {notice.text}
      {notice.link !== null && (
        <>
          {" "}
          <Link href={notice.link.href} target="_blank" rel="noreferrer">
            {notice.link.label}
          </Link>
        </>
      )}
    </Warning>
  ));
}
