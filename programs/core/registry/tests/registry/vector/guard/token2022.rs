//! Token-2022 holdings under the breaker. The wallet's account holds the immutable owner extension,
//! so the guard reads an account with an account type and extensions.

use core::ops::Range;

use crate::token::{associated_token_2022_account, set_token_2022_account, set_token_2022_mint};

use super::*;

const CLOSE_AUTHORITY_INTERFACE: &str = include_str!("token-close-authority-interface.json");
const CLOSE_AUTHORITY: &str = include_str!("token-close-authority-2022.json");
const CLOSE_AUTHORITY_TAG: Range<usize> = 129..133;
const FUNDED: u64 = 5_000_000;

/// A guarded wallet whose Token-2022 account `source` holds [`FUNDED`] of `mint`.
struct Funded {
    guarded: Guarded,
    mint: Address,
    source: Address,
}

impl Funded {
    fn new(mut guarded: Guarded) -> Result<Self, Failure> {
        let setup = &mut guarded.setup;
        let mint = Address::new_unique();
        let owner = setup.wallet.system_address();
        let recipient = setup.recipient;
        let source = associated_token_2022_account(&owner, &mint);
        let destination = associated_token_2022_account(&recipient, &mint);
        set_token_2022_mint(&mut setup.svm, &mint, 6)?;
        set_token_2022_account(&mut setup.svm, &source, &mint, &owner, FUNDED)?;
        set_token_2022_account(&mut setup.svm, &destination, &mint, &recipient, 0)?;

        Ok(Self { guarded, mint, source })
    }

    fn run(&mut self, interface: &str, implementation: &str, inputs: &str) -> Result<TransactionMetadata, Failure> {
        let setup = &mut self.guarded.setup;
        let request = format!(
            r#"{{"spec":"intents@1","kind":"intent","interface":"chewing.glass/{interface}@^1",
                "implementation":"chewing.glass/{implementation}@^1","inputs":{inputs}}}"#
        );
        let documents = setup.published.compile(&request, &setup.payer.pubkey())?;
        let plan = prepare(&setup.svm, &documents).map_err(|error| failure(format!("{error:?}")))?;
        let transaction = setup.signed(&plan, None)?;

        send(&mut setup.svm, &transaction, &[&setup.payer])
    }

    fn source_bytes(&self, range: Range<usize>) -> Vec<u8> {
        let account = self.guarded.setup.svm.get_account(&self.source).unwrap_or_default();

        account.data.get(range).map(<[u8]>::to_vec).unwrap_or_default()
    }
}

/// Rule 3 keeps the close authority of a signer's token account, so `end_intent` refuses the change
/// before the guard measures it. The guard's own count of this loss has a unit test in `holdings.rs`.
#[test]
fn a_token_2022_close_authority_change_does_not_land() {
    let guarded = Guarded::for_definition(CLOSE_AUTHORITY_INTERFACE, CLOSE_AUTHORITY).unwrap();
    let mut funded = Funded::new(guarded).unwrap();
    funded.guarded.set_rules(&[cap(Address::default(), SOL), cap(funded.mint, FUNDED)], &[]).unwrap();
    let wallet = funded.guarded.setup.wallet.system_address();
    let source = funded.source;
    let authority = Address::new_from_array([0x45; 32]);
    let inputs = format!(r#"{{"wallet":"{wallet}","account":"{source}","authority":"{authority}"}}"#);

    let error = funded.run("test.tokenCloseAuthority", "test.token2022CloseAuthority", &inputs).unwrap_err();
    assert!(error.to_string().contains("end_intent: Violated"), "{error}");
    assert_eq!(funded.source_bytes(CLOSE_AUTHORITY_TAG), [0; 4]);
}
