//! The registry's CPI helper passes each account to the call in order, with the role that the step
//! names. It keeps the accounts of a call on the stack in a list of 16 or of 40 slots, and on the heap
//! beyond 40. A static step calls `test-builder`'s `log_accounts_v1`, which logs what it receives.

use anchor_lang::{Address, Discriminator};
use anchor_v2_testing::Signer;

use crate::client::system_program;
use crate::svm::{send_plan, Failure, SOL};
use crate::verify_static::{plan, setup};

/// A static recipe names at most 32 accounts, and its two programs count among them. So a call of
/// more accounts names them again.
const UNIQUE_ACCOUNTS: usize = intents_spec::limits::ACCOUNTS - 2;

/// An account of the logged call. `From` signs and `To` takes the transfer. Each `Extra` is an
/// address of `test-builder` at a seed of its name, and it is writable at an even position.
#[derive(Clone, Copy, PartialEq)]
enum Logged {
    From,
    To,
    Extra(usize),
}

impl Logged {
    fn at(position: usize) -> Self {
        match position % UNIQUE_ACCOUNTS {
            0 => Self::From,
            1 => Self::To,
            at => Self::Extra(at),
        }
    }

    fn name(self) -> String {
        match self {
            Self::From => "from".into(),
            Self::To => "to".into(),
            Self::Extra(at) => format!("extra{at}"),
        }
    }

    fn writable(self) -> bool {
        match self {
            Self::From | Self::To => true,
            Self::Extra(at) => at % 2 == 0,
        }
    }

    /// The declaration of an `Extra` in the recipe. The recipe declares `from` and `to` itself.
    fn declaration(self) -> Option<String> {
        let Self::Extra(_) = self else { return None };
        let seeds = format!(r#"[{{ "value": "{}", "encoding": "utf8" }}]"#, self.name());

        Some(format!(
            r#"{{ "name": "{}", "address": {{ "pda": {{ "program": "{}", "seeds": {seeds} }} }}, "writable": {} }}"#,
            self.name(),
            test_builder::ID,
            self.writable()
        ))
    }

    /// The line that `log_accounts_v1` logs for this account at `position`.
    fn line(self, position: usize, from: &Address, to: &Address) -> String {
        let address = match self {
            Self::From => *from,
            Self::To => *to,
            Self::Extra(_) => {
                let name = self.name();

                Address::find_program_address(&[name.as_bytes()], &test_builder::ID).0
            }
        };

        let prefix = address.as_array().first_chunk::<4>().copied().unwrap_or_default();
        let roles = (u8::from(self == Self::From), u8::from(self.writable()));

        format!("Program log: account {position} {:08x} {}{}", u32::from_be_bytes(prefix), roles.0, roles.1)
    }
}

/// An implementation of `token.transfer` that sends the SOL, then calls `log_accounts_v1` with
/// `count` accounts.
fn implementation(count: usize) -> &'static str {
    let declared: String = (2..UNIQUE_ACCOUNTS.min(count))
        .filter_map(|at| Logged::Extra(at).declaration())
        .map(|declaration| format!(",\n      {declaration}"))
        .collect();
    let named: Vec<String> = (0..count).map(|position| format!(r#""{}""#, Logged::at(position).name())).collect();
    let discriminator: String =
        test_builder::instruction::LogAccountsV1::DISCRIMINATOR.iter().map(|byte| format!("{byte:02x}")).collect();
    let text = format!(
        r#"{{
  "spec": "intents@1",
  "kind": "implementation",
  "id": "solana.org/logged.transfer",
  "version": "1.0.0",
  "cluster": "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d",
  "implements": "solana.org/token.transfer@^1.1",
  "restrictions": "notStated",
  "applies": [{{ "value": "{{inputs.mint}}", "equals": "11111111111111111111111111111111" }}, {{ "value": "{{inputs.memo}}", "present": false }}],
  "message": "transfer {{inputs.amount}} SOL from {{inputs.from}} to {{inputs.to}}",
  "recipe": {{
    "kind": "static",
    "accounts": [
      {{ "name": "from", "address": "{{inputs.from}}", "writable": true, "signer": true }},
      {{ "name": "to", "address": "{{inputs.to}}", "writable": true }}{declared}
    ],
    "instructions": [
      {{
        "program": "11111111111111111111111111111111",
        "accounts": ["from", "to"],
        "data": [{{ "value": "02000000", "encoding": "hex" }}, {{ "value": "{{inputs.amount}}", "encoding": "u64le" }}]
      }},
      {{
        "program": "{program}",
        "accounts": [{named}],
        "data": [{{ "value": "{discriminator}", "encoding": "hex" }}]
      }}
    ]
  }},
  "postConditions": [{{ "inflow": {{ "to": "{{inputs.to}}", "mint": "{{inputs.mint}}", "min": "{{inputs.amount}}" }} }}]
}}"#,
        program = test_builder::ID,
        named = named.join(", "),
    );

    Box::leak(text.into_boxed_str())
}

/// The lines that a call of `log_accounts_v1` logged, and the lines that its accounts should give.
struct LoggedCall {
    logged: Vec<String>,
    expected: Vec<String>,
}

/// Sends a SOL transfer whose step then calls `log_accounts_v1` with `count` accounts.
fn logged_call(count: usize) -> Result<LoggedCall, Failure> {
    let mut transfer = setup(implementation(count), true)?;
    let plan = plan(&transfer, "logged.transfer", &system_program(), SOL)?;
    let sent = send_plan(&mut transfer.svm, &plan, &[&transfer.fee_payer, &transfer.from])?;

    let (from, to) = (transfer.from.pubkey(), transfer.to.pubkey());
    let expected = (0..count).map(|position| Logged::at(position).line(position, &from, &to)).collect();
    let logged = sent.logs.into_iter().filter(|line| line.starts_with("Program log: account ")).collect();

    Ok(LoggedCall { logged, expected })
}

#[test]
fn each_account_reaches_the_call_in_order_with_its_role() {
    for count in [0, 1, 16, 17, 40, 41, 126] {
        let call = logged_call(count).unwrap();

        assert_eq!(call.logged.len(), count);
        assert_eq!(call.logged, call.expected, "{count} accounts");
    }
}

/// An implementation of `token.transfer` whose builder returns one call of `log_accounts_v1` with
/// `count` accounts, `from` and `to` in turn. It transfers nothing.
fn built_implementation(count: u8) -> &'static str {
    let discriminator: String =
        test_builder::instruction::BuildLoggedCallV1::DISCRIMINATOR.iter().map(|byte| format!("{byte:02x}")).collect();
    let text = format!(
        r#"{{
  "spec": "intents@1",
  "kind": "implementation",
  "id": "solana.org/built.logged.transfer",
  "version": "1.0.0",
  "cluster": "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d",
  "implements": "solana.org/token.transfer@^1.1",
  "applies": [{{ "value": "{{inputs.mint}}", "equals": "11111111111111111111111111111111" }}, {{ "value": "{{inputs.memo}}", "present": false }}],
  "message": "transfer {{inputs.amount}} SOL from {{inputs.from}} to {{inputs.to}}",
  "recipe": {{
    "kind": "program",
    "program": "{program}",
    "accounts": [{{ "name": "from", "address": "{{inputs.from}}" }}, {{ "name": "to", "address": "{{inputs.to}}" }}],
    "data": [
      {{ "value": "{discriminator}", "encoding": "hex" }},
      {{ "value": "{count:02x}", "encoding": "hex" }},
      {{ "value": "{{builder.bumps}}", "encoding": "borsh" }}
    ]
  }}
}}"#,
        program = test_builder::ID,
    );

    Box::leak(text.into_boxed_str())
}

/// Sends the step of [`built_implementation`] with `count` accounts.
fn built_call(count: u8) -> Result<LoggedCall, Failure> {
    let mut transfer = setup(built_implementation(count), true)?;
    let plan = plan(&transfer, "built.logged.transfer", &system_program(), SOL)?;
    let sent = send_plan(&mut transfer.svm, &plan, &[&transfer.fee_payer, &transfer.from])?;

    let (from, to) = (transfer.from.pubkey(), transfer.to.pubkey());
    let line = |position: usize| match position % 2 {
        0 => Logged::From.line(position, &from, &to),
        _ => Logged::To.line(position, &from, &to),
    };
    let logged = sent.logs.into_iter().filter(|line| line.starts_with("Program log: account ")).collect();

    Ok(LoggedCall { logged, expected: (0..usize::from(count)).map(line).collect() })
}

#[test]
fn a_built_call_of_128_accounts_reaches_the_call_in_order() {
    let call = built_call(128).unwrap();

    assert_eq!(call.logged.len(), 128);
    assert_eq!(call.logged, call.expected);
}

/// A call holds at most 128 accounts. The registry refuses a built call of more with
/// `InvalidArgument`, and the compiler refuses a static recipe of more than 128 instruction accounts.
#[test]
fn a_call_of_more_than_128_accounts_is_refused() {
    let built = built_call(129).err().map(|failed| failed.error).unwrap_or_default();
    assert!(built.contains("InvalidArgument"), "{built}");

    let stated = logged_call(129).err().map(|failed| failed.error).unwrap_or_default();
    assert!(stated.contains("instruction accounts, and the limit is 128"), "{stated}");
}
