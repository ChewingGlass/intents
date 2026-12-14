import { Flow } from "./Flow";
import { Section } from "./Section";

export function HowItWorks() {
  return (
    <Section id="how" title="How it works">
      <Flow />
      <p className="type-body-lg text-subtle">
        A Vector account is the wallet that signs only sentences like this one.
      </p>
    </Section>
  );
}
