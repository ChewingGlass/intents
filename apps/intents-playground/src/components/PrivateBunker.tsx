import { useBunkerMode, useConnectedWallet } from "@/queries";

export function PrivateBunker() {
  const mode = useBunkerMode();
  const wallet = useConnectedWallet();

  if (!mode || wallet === null) return null;

  return (
    <div className="card f-section">
      <div className="section-title">Private bunker</div>
      <div className="section-sub">
        Private authorization is unavailable until this browser can build and verify private
        witnesses locally.
      </div>
    </div>
  );
}
