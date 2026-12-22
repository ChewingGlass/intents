//! `check_render_v1` over a flow where the second step sends what the first step added. A verifier
//! calls it before `execute`, so the amount does not exist yet and the text states the minimum.
#![allow(clippy::unwrap_used, reason = "the fixtures panic like the tests that call them")]

use anchor_v2_testing::Signer;
use intents_planner::Plan;
use intents_spec::invocation::execute_args::ChainedInputV1;
use intents_spec::registry::checks::BundleForm;
use registry::RegistryError;

use crate::chained::{with_chain, AMOUNT_OF_FIRST};
use crate::chained_policy::{publish_source, source_step};
use crate::check_render::Rendered;
use crate::execute::TestStep;
use crate::svm::Failure;

const MINIMUM: u64 = 10_000_000;

struct ChainedFlow {
    rendered: Rendered,
    source: TestStep,
}

impl ChainedFlow {
    /// The source's payer is the principal, which no other signer input may be.
    fn new(minimum: u64) -> Self {
        let mut rendered = Rendered::new();
        let published = publish_source(&mut rendered.setup);
        let message_accounts = rendered.step(minimum).message_accounts;
        let source = source_step(&rendered.setup, &published, &rendered.setup.from.pubkey(), minimum);

        Self { source: TestStep { message_accounts, ..source }, rendered }
    }

    /// The source, then a transfer that states `amount` and reads `reference`.
    fn bundle(self, amount: u64, reference: ChainedInputV1) -> (Rendered, Plan) {
        let steps = [self.source, self.rendered.step(amount)];
        let plan = self.rendered.setup.bundle_with(&steps, &self.rendered.terms()).unwrap();
        let plan = with_chain(&plan, 1, &[reference]).unwrap();

        (self.rendered, plan)
    }

    /// The text of the flow whose lines are `steps`.
    fn text(&self, steps: &str) -> String {
        let one_step = self.rendered.part(MINIMUM);
        let text = self.rendered.text(&[one_step.clone(), one_step], &self.rendered.terms());
        let window = text.rsplit_once("\nValid: ").unwrap().1;

        format!("Flow\n{steps}\n\nValid: {window}")
    }

    fn check(self, amount: u64, reference: ChainedInputV1, text: &str) -> Result<(), Failure> {
        let (mut rendered, bundle) = self.bundle(amount, reference);

        rendered.check(&bundle, BundleForm::Steps, text)
    }
}

#[test]
fn check_render_accepts_a_chained_input_that_names_its_source() {
    let flow = ChainedFlow::new(MINIMUM);
    let setup = &flow.rendered.setup;
    let (from, to) = (setup.from.pubkey(), setup.to.pubkey());
    let steps = format!(
        "chewing.glass/test-remote-earn@1.0.0
  1. > {from} pays 1 of SOL, at least 0.01 to {from}, the rest to {to}
    
    Checked: guarantees, programs
    Builder: https://example.invalid/earn
chewing.glass/system.token.transfer@1.0.3
  2. transfer {{step 1 received, at least 0.01}} SOL to {to}"
    );
    let text = flow.text(&steps);
    let (mut rendered, bundle) = flow.bundle(MINIMUM, AMOUNT_OF_FIRST);

    rendered.check(&bundle, BundleForm::Steps, &text).unwrap();

    let amounts = [
        "0.01",
        "at least 0.01",
        "{step 1 received}",
        "{step 1 gained, at least 0.01}",
        "{step 2 received, at least 0.01}",
        "{step 1 received, at least 0.02}",
    ];
    for amount in amounts {
        let text = text.replace("{step 1 received, at least 0.01}", amount);
        let failed = rendered.check(&bundle, BundleForm::Steps, &text).unwrap_err();

        assert!(failed.is(RegistryError::TextDiffers), "{failed}");
    }
}

/// The text would state a number that no check of `execute` enforces.
#[test]
fn check_render_refuses_a_chain_without_an_enforced_minimum() {
    let stated_above = ChainedFlow::new(MINIMUM).check(MINIMUM + 1, AMOUNT_OF_FIRST, "text").unwrap_err();
    assert!(stated_above.is(RegistryError::ChainAmountBelowMinimum), "{stated_above}");

    let no_minimum = ChainedFlow::new(0).check(0, AMOUNT_OF_FIRST, "text").unwrap_err();
    assert!(no_minimum.is(RegistryError::ChainSourceUnbounded), "{no_minimum}");
}
