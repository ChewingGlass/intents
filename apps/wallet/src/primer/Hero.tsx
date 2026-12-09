import { Flow } from "./Flow";

export function Hero() {
  return (
    <section aria-labelledby="hero" className="flex flex-col gap-2xl">
      <h1 id="hero" className="type-display-lg text-strong">
        Read what you sign
      </h1>
      <Flow />
      <p className="type-body-lg text-subtle">
        Bunker is the wallet that signs only sentences like this one.
      </p>
    </section>
  );
}
