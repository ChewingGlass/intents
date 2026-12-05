import { RiImageLine, RiStackLine } from "@remixicon/react";

import { useTokenImage } from "@/devnet/token-image";
import { type Collectible, placeName, type WalletState } from "./data";
import type { StakeStatus } from "./positions";
import { formatAmount, solBalance } from "./tokens";

const STATUS: Record<StakeStatus, { label: string; tone: string }> = {
  activating: { label: "Activating", tone: "bg-bk-violet-tint text-bk-violet" },
  active: { label: "Earning", tone: "bg-bk-brand-tint text-bk-brand-strong" },
  deactivating: { label: "Unstaking", tone: "bg-bk-warn-tint text-bk-warn" },
};

function format(value: number): string {
  return formatAmount(value, 2);
}

function SmallCard(props: { label: string; value: string; title: string }) {
  return (
    <div
      title={props.title}
      className="flex min-w-[132px] flex-col gap-0.5 rounded-[12px] border border-bk-line bg-bk-surface px-4 py-3"
    >
      <span className="text-[13px] text-bk-subtle">{props.label}</span>
      <span className="text-[18px] font-bold">{props.value}</span>
    </div>
  );
}

/// What a person checks first: the SOL they can spend, then what is staked and what is earning.
export function BalanceHero({ wallet }: { wallet: WalletState }) {
  const native = wallet.stakes.filter((s) => s.status !== "deactivating");
  const staked =
    native.reduce((total, s) => total + s.amount, 0) +
    wallet.liquid.reduce((total, stake) => total + stake.value, 0);
  const stakedWith = [
    ...native.map((s) => placeName(s.vote, wallet)),
    ...wallet.liquid.map((stake) => stake.label),
  ];
  const [earning, ...moreEarning] = wallet.earn;

  return (
    <section aria-label="Balance" className="flex flex-wrap items-end justify-between gap-6">
      <div className="flex flex-col gap-1">
        <span className="text-[14px] text-bk-subtle">Available</span>
        <span className="font-bk-display text-[clamp(44px,7vw,64px)] leading-[1] font-bold tracking-[-0.02em]">
          {format(solBalance(wallet.holdings))} <span className="text-bk-muted">SOL</span>
        </span>
      </div>
      <div className="flex flex-wrap gap-3">
        <SmallCard
          label="Staked"
          value={`${format(staked)} SOL`}
          title={
            stakedWith.length === 0
              ? "Nothing staked yet"
              : `With ${[...new Set(stakedWith)].join(", ")}`
          }
        />
        <SmallCard
          label="Earning"
          value={earning === undefined ? "0 SOL" : `${format(earning.value)} ${earning.symbol}`}
          title={
            earning === undefined
              ? "Nothing lent yet"
              : [earning, ...moreEarning]
                  .map((p) => `${format(p.value)} ${p.symbol} with ${p.label}`)
                  .join(", ")
          }
        />
      </div>
    </section>
  );
}

function PositionRow(props: { title: string; where: string; state?: StakeStatus }) {
  const state = props.state === undefined ? null : STATUS[props.state];

  return (
    <li className="flex min-h-[52px] items-center gap-3">
      <span className="flex size-9 shrink-0 items-center justify-center rounded-[10px] bg-bk-violet-tint text-bk-violet">
        <RiStackLine aria-hidden className="size-[18px]" />
      </span>
      <div className="flex min-w-0 flex-1 flex-col">
        <span className="font-medium">{props.title}</span>
        <span className="truncate text-[13px] text-bk-subtle">{props.where}</span>
      </div>
      {state !== null && (
        <span className={`rounded-full px-[9px] py-[3px] text-[12px] font-medium ${state.tone}`}>
          {state.label}
        </span>
      )}
    </li>
  );
}

/// Each stake and loan. The bar undoes one: its stake account or its vault is a suggestion there.
export function Positions(props: { wallet: WalletState }) {
  const { wallet } = props;
  if (wallet.stakes.length === 0 && wallet.earn.length === 0) return null;

  return (
    <>
      <h2 className="bk-heading mt-4 mb-2">Positions</h2>
      <ul aria-label="Positions" className="flex flex-col">
        {wallet.stakes.map((stake) => (
          <PositionRow
            key={stake.id}
            title={`${format(stake.amount)} SOL staked`}
            where={`With ${placeName(stake.vote, wallet)}`}
            state={stake.status}
          />
        ))}
        {wallet.earn.map((position) => (
          <PositionRow
            key={position.place}
            title={`${format(position.value)} ${position.symbol} lent`}
            where={`With ${position.label}`}
            state="active"
          />
        ))}
      </ul>
    </>
  );
}

export function Collectibles({ wallet }: { wallet: WalletState }) {
  if (wallet.collectibles.length === 0) return null;

  return (
    <section aria-labelledby="collectibles" className="flex flex-col gap-3">
      <h2 id="collectibles" className="bk-heading">
        Collectibles
      </h2>
      <ul className="grid grid-cols-[repeat(auto-fill,minmax(150px,1fr))] gap-4 max-[600px]:grid-cols-2 max-[600px]:gap-3">
        {wallet.collectibles.map((collectible) => (
          <li key={collectible.asset}>
            <figure className="m-0 flex flex-col gap-2">
              <CollectibleImage collectible={collectible} />
              <figcaption className="truncate text-[14px] font-medium">
                {collectible.name}
              </figcaption>
            </figure>
          </li>
        ))}
      </ul>
    </section>
  );
}

/// The image from the collectible's metadata, or a quiet placeholder until it loads or when it has
/// none.
function CollectibleImage({ collectible }: { collectible: Collectible }) {
  const image = useTokenImage(collectible);

  return (
    <div className="flex aspect-[1/1] items-center justify-center overflow-hidden rounded-[14px] border border-bk-line bg-bk-page text-bk-ghost">
      {image === null ? (
        <RiImageLine aria-hidden className="size-8" />
      ) : (
        <img
          src={image}
          alt={collectible.name}
          referrerPolicy="no-referrer"
          className="size-full object-cover"
        />
      )}
    </div>
  );
}
