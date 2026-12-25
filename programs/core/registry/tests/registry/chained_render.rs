//! `check_render_v1` over a flow where the second step sends what the first step added. A verifier
//! calls it before `execute`, so the amount does not exist yet and the text names the output.
#![allow(clippy::unwrap_used, reason = "the fixtures panic like the tests that call them")]

use anchor_v2_testing::Signer;
use intents_planner::Plan;
use intents_spec::invocation::execute_args::ChainedInputV1;
use intents_spec::registry::checks::BundleForm;
use registry::RegistryError;

use crate::chained::{
    failed_applies, input, landed, reads, with_chain, with_stated_chain, AMOUNT_OF_FIRST, SPEND, SPEND_SOL,
};
use crate::chained_policy::{publish_beside, publish_source, source_step, supplied_step};
use crate::check_render::{Rendered, TEXT_DIFFERS};
use crate::client::system_program;
use crate::execute::TestStep;
use crate::intents::system_transfer;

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

    /// The source, then `sink`, which reads `reference`.
    fn bundle(self, sink: TestStep, reference: ChainedInputV1) -> (Rendered, Plan) {
        let plan = self.rendered.setup.bundle_with(&[self.source, sink], &self.rendered.terms()).unwrap();
        let plan = with_chain(&plan, 1, &[reference]).unwrap();

        (self.rendered, plan)
    }

    /// A step of [`SPEND_SOL`], which refuses an amount below 60 and a note of zero.
    fn spend(&mut self) -> TestStep {
        let setup = &mut self.rendered.setup;
        let published = publish_beside(setup, SPEND, SPEND_SOL);
        let (from, to) = (setup.from.pubkey(), setup.to.pubkey());
        let sol = system_program();
        let text = format!(
            r#"{{ "spec": "intents@1", "kind": "intent", "interface": "chewing.glass/test.spend@^1",
                  "implementation": "chewing.glass/test-spend-sol@^1",
                  "inputs": {{ "owner": "{from}", "to": "{to}", "mint": "{sol}", "second": "{sol}",
                    "amount": "60", "note": "1" }} }}"#
        );
        let message_accounts = self.source.message_accounts.clone();
        let step = supplied_step(setup, &published, &text, vec![system_transfer(&from, &to, 60)]);

        TestStep { supplied: false, message_accounts, ..step }
    }

    /// The lines of a source that ensures `minimum`.
    fn source_text(&self, minimum: &str) -> String {
        let setup = &self.rendered.setup;
        let (from, to) = (setup.from.pubkey(), setup.to.pubkey());

        format!(
            "chewing.glass/test-remote-earn@1.0.0
  1. > {from} pays 1 of SOL, at least {minimum} to {from}, the rest to {to}
    
    Checked: guarantees, programs
    Builder: https://example.invalid/earn"
        )
    }

    /// The text of the flow whose lines are `steps`.
    fn text(&self, steps: &str) -> String {
        let one_step = self.rendered.part(MINIMUM);
        let text = self.rendered.text(&[one_step.clone(), one_step], &self.rendered.terms());
        let window = text.rsplit_once("\nValid: ").unwrap().1;

        format!("Flow\n{steps}\n\nValid: {window}")
    }
}

#[test]
fn check_render_accepts_a_chained_input_that_names_its_source() {
    let flow = ChainedFlow::new(MINIMUM);
    let steps = format!(
        "{}
chewing.glass/system.token.transfer@1.0.3
  2. > transfer {{step 1 received}} SOL from {} to {}",
        flow.source_text("0.01"),
        flow.rendered.setup.from.pubkey(),
        flow.rendered.setup.to.pubkey(),
    );
    let text = flow.text(&steps);
    let sink = flow.rendered.step(MINIMUM);
    let (mut rendered, bundle) = flow.bundle(sink, AMOUNT_OF_FIRST);

    rendered.check(&bundle, BundleForm::Steps, &text).unwrap();

    let amounts =
        ["0", "0.01", "step 1 received", "{step 1 gained}", "{step 2 received}", "{step 1 received, at least 0.01}"];
    for amount in amounts {
        let text = text.replace("{step 1 received}", amount);
        let failed = rendered.check(&bundle, BundleForm::Steps, &text).unwrap_err();

        assert!(failed.error.starts_with(TEXT_DIFFERS), "{failed}");
    }
}

/// The text prints no stated amount, so an intent that states one does not render.
#[test]
fn check_render_refuses_a_stated_amount() {
    let flow = ChainedFlow::new(MINIMUM);
    let sink = flow.rendered.step(MINIMUM);
    let plan = flow.rendered.setup.bundle_with(&[flow.source, sink], &flow.rendered.terms()).unwrap();
    let stated = with_stated_chain(&plan, 1, &[AMOUNT_OF_FIRST]).unwrap();
    let mut rendered = flow.rendered;

    let failed = rendered.check(&stated, BundleForm::Steps, "text").unwrap_err();

    assert!(failed.is(RegistryError::ChainInputInvalid), "{failed}");
}

const SPENDS_OUTPUT: ChainedInputV1 = reads(input::SPEND_AMOUNT, 0, landed::RECEIVED);

/// The step refuses an amount below 60 and states zero. No amount exists at the render, so only
/// `execute` can refuse it, in `chained::execute_refuses_a_chain_below_a_minimum_of_its_spender`.
#[test]
fn the_render_skips_a_minimum_of_a_chained_input() {
    let mut flow = ChainedFlow::new(0);
    let sink = flow.spend();
    let setup = &flow.rendered.setup;
    let steps = format!(
        "{}
chewing.glass/test-spend-sol@1.0.0
  2. > send {{step 1 received}} of SOL and of SOL from {} to {}; note 0.000000001",
        flow.source_text("0"),
        setup.from.pubkey(),
        setup.to.pubkey(),
    );
    let text = flow.text(&steps);
    let (mut rendered, bundle) = flow.bundle(sink, SPENDS_OUTPUT);

    rendered.check(&bundle, BundleForm::Steps, &text).unwrap();
}

/// The note states zero and reads no output, so the render refuses the step.
#[test]
fn a_check_of_an_input_that_reads_no_output_runs_at_the_render() {
    let note = reads(input::SPEND_NOTE, 0, landed::RECEIVED);
    let mut flow = ChainedFlow::new(MINIMUM);
    let sink = flow.spend();
    let (mut rendered, bundle) = flow.bundle(sink, SPENDS_OUTPUT);
    let both_zero = with_chain(&bundle, 1, &[SPENDS_OUTPUT, note]).unwrap();
    let bundle = with_stated_chain(&both_zero, 1, &[SPENDS_OUTPUT]).unwrap();

    let failed = rendered.check(&bundle, BundleForm::Steps, "text").unwrap_err();

    assert!(failed_applies(&failed), "{failed}");
}
