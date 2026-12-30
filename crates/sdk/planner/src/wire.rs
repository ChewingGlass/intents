//! The JSON documents that more than one crate writes or reads: a plan (`DESIGN.md`, 4.1), an
//! instruction, a provider's signature and a shielded statement. Each is one serde type, so its
//! writer and its reader cannot drift apart. `intents-client` pins each document to a fixture.

use core::ops::Range;

use intents_spec::wire::{DocumentIdV1, SemverV1};
use intents_spec::{Address, ShieldedProtocol};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    ChainedAmount, ChainedMeasurement, Instruction, KeptOutput, MeasuredOutputMint, PlannedIntent, ProviderSignature,
    RequiredSignature, ShieldedCircuit, ShieldedLeg, ShieldedNote, ShieldedSpend,
};

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanJson {
    pub spec: PlanSpec,
    pub kind: PlanKind,
    pub request: Value,
    pub message: String,
    pub intents: Vec<IntentJson>,
    pub signers: Vec<SignerJson>,
    #[serde(with = "decimal")]
    pub priority_fee_lamports: u64,
    /// A provider's transaction has no instructions and no compute budget, because the provider
    /// signed every byte of its message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions: Option<Vec<Instruction>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compute_budget: Option<ComputeBudgetJson>,
    /// There when the request asks for a transaction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transaction: Option<TransactionJson>,
    pub simulation: SimulationJson,
}

#[derive(Debug, Serialize, Deserialize)]
pub enum PlanSpec {
    #[serde(rename = "intents@1")]
    Intents1,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlanKind {
    Plan,
}

/// `verify` and `span` are positions in the transaction's instructions. A reader ignores a field that
/// it does not know, such as the service's `foundStoredExecutes`.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IntentJson {
    #[serde(with = "base64")]
    pub intent: Vec<u8>,
    pub versions: VersionsJson,
    pub chained: Vec<ChainedJson>,
    pub display: String,
    pub guarantees: Vec<String>,
    pub digests: DigestsJson,
    pub builder: Option<BuilderJson>,
    #[serde(with = "base64")]
    pub outputs: Vec<u8>,
    pub verify: Option<usize>,
    pub span: Range<usize>,
    pub builder_simulations: usize,
    pub labels: Option<LabelsJson>,
    pub kept_outputs: Vec<KeptOutput>,
    pub measured_mints: Vec<MeasuredOutputMint>,
}

/// An input that reads a measured output of an earlier intent. `from` is the reference that the owner
/// signs. `estimate` is what the simulation measured, in base units, and no signed byte holds it.
/// `spends` is set when a postcondition limits an outflow or a delegation by the input.
#[derive(Debug, Serialize, Deserialize)]
pub struct ChainedJson {
    pub input: String,
    pub from: ChainedFromJson,
    pub measurement: ChainedMeasurement,
    pub spends: bool,
    pub estimate: EstimateJson,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ChainedFromJson {
    pub intent: u8,
    pub output: String,
}

/// `mint` is `null` for a field without an `amount` display.
#[derive(Debug, Serialize, Deserialize)]
pub struct EstimateJson {
    #[serde(with = "decimal")]
    pub amount: u128,
    #[serde(with = "optional_base58")]
    pub mint: Option<Address>,
}

/// The version accounts of the intent's interface and implementation.
#[derive(Debug, Serialize, Deserialize)]
pub struct VersionsJson {
    #[serde(with = "base58")]
    pub interface: Address,
    #[serde(with = "base58")]
    pub implementation: Address,
}

/// Each digest as `sha256:` and its hex.
#[derive(Debug, Serialize, Deserialize)]
pub struct DigestsJson {
    pub interface: String,
    pub implementation: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct BuilderJson {
    #[serde(with = "base58")]
    pub program: Address,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct LabelsJson {
    #[serde(with = "base58")]
    pub book: Address,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SignerJson {
    #[serde(with = "base58")]
    pub address: Address,
    /// As [`crate::SignerRole::as_text`] writes it.
    pub role: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComputeBudgetJson {
    #[serde(with = "decimal")]
    pub unit_limit: u32,
    #[serde(with = "decimal")]
    pub loaded_accounts_data_size_limit: u32,
    #[serde(with = "decimal")]
    pub heap_size: u32,
    /// Whether the transaction requests a heap frame larger than the default of 32 KiB. The planner
    /// requests one only when a simulation ran out of heap in the default frame.
    #[serde(default)]
    pub larger_heap: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransactionJson {
    /// `"legacy"`, `0`, or `1`, as Kit writes a version.
    pub version: Value,
    #[serde(with = "base64")]
    pub message_bytes: Vec<u8>,
    pub last_valid_block_height: Option<Decimal<u64>>,
    #[serde(default)]
    pub presigned: Vec<ProviderSignature>,
}

/// The units of the whole run, and of each instruction. A builtin program logs no units, so its
/// entry is `null`.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SimulationJson {
    #[serde(with = "decimal")]
    pub units_consumed: u64,
    pub units_by_instruction: Vec<Option<Decimal<u64>>>,
}

impl IntentJson {
    pub fn of(intent: &PlannedIntent) -> Self {
        let digest = |digest: &[u8; 32]| format!("sha256:{}", crate::json::hex(digest));

        Self {
            intent: intent.intent.clone(),
            versions: VersionsJson {
                interface: intent.versions.interface,
                implementation: intent.versions.implementation,
            },
            chained: intent.chained.iter().map(ChainedJson::of).collect(),
            display: intent.display.clone(),
            guarantees: intent.guarantees.clone(),
            digests: DigestsJson {
                interface: digest(&intent.digests.interface),
                implementation: digest(&intent.digests.implementation),
            },
            builder: intent.builder.map(|program| BuilderJson { program }),
            outputs: intent.outputs.clone(),
            verify: intent.verify,
            span: intent.span.clone(),
            builder_simulations: intent.builder_simulations,
            labels: intent.labels.as_ref().map(|labels| LabelsJson { book: labels.book }),
            kept_outputs: intent.kept_outputs.clone(),
            measured_mints: intent.measured_mints.clone(),
        }
    }
}

impl ChainedJson {
    fn of(chained: &ChainedAmount) -> Self {
        Self {
            input: chained.input.clone(),
            from: ChainedFromJson { intent: u8::from(chained.reference.step), output: chained.output.clone() },
            measurement: chained.measurement,
            spends: chained.spends,
            estimate: EstimateJson { amount: chained.estimate, mint: chained.mint },
        }
    }
}

impl SignerJson {
    pub fn of(signature: &RequiredSignature) -> Self {
        Self { address: signature.address, role: signature.role.as_text() }
    }
}

/// A shielded statement (`DESIGN.md`, 4.17): the protocol, the circuit pin, the spender, the notes
/// that the spend creates, and its public deposits and withdrawals.
#[derive(Debug, Serialize, Deserialize)]
pub struct SpendJson {
    pub protocol: SpendProtocol,
    pub circuit: CircuitJson,
    #[serde(with = "base58")]
    pub spender: Address,
    #[serde(default)]
    pub notes: Vec<ShieldedNote>,
    #[serde(default)]
    pub deposits: Vec<ShieldedLeg>,
    #[serde(default)]
    pub withdrawals: Vec<ShieldedLeg>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpendProtocol {
    #[serde(rename = "privacy-rings")]
    PrivacyRings,
    /// A protocol that this build does not know. A reader refuses it, and no writer writes it.
    #[serde(other, skip_serializing)]
    Unsupported,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CircuitJson {
    #[serde(with = "base58")]
    pub publisher: Address,
    pub name: String,
    #[serde(with = "version")]
    pub version: SemverV1,
    #[serde(with = "hex")]
    pub proving_keys: [u8; 32],
}

impl From<&ShieldedSpend> for SpendJson {
    fn from(spend: &ShieldedSpend) -> Self {
        let protocol = match spend.protocol {
            ShieldedProtocol::PrivacyRings => SpendProtocol::PrivacyRings,
        };
        let circuit = CircuitJson {
            publisher: spend.circuit.id.publisher,
            name: spend.circuit.name.clone(),
            version: spend.circuit.id.version,
            proving_keys: spend.circuit.proving_keys,
        };

        Self {
            protocol,
            circuit,
            spender: spend.spender,
            notes: spend.notes.clone(),
            deposits: spend.deposits.clone(),
            withdrawals: spend.withdrawals.clone(),
        }
    }
}

impl SpendJson {
    /// The statement, or `None` for a protocol that this build does not know.
    pub fn spend(self) -> Option<ShieldedSpend> {
        let protocol = match self.protocol {
            SpendProtocol::PrivacyRings => ShieldedProtocol::PrivacyRings,
            SpendProtocol::Unsupported => return None,
        };
        let name_hash = intents_registry_client::name_hash(&self.circuit.name);
        let id = DocumentIdV1 { publisher: self.circuit.publisher, name_hash, version: self.circuit.version };

        Some(ShieldedSpend {
            protocol,
            circuit: ShieldedCircuit { id, name: self.circuit.name, proving_keys: self.circuit.proving_keys },
            spender: self.spender,
            notes: self.notes,
            deposits: self.deposits,
            withdrawals: self.withdrawals,
        })
    }
}

/// An address as base58 text.
pub mod base58 {
    use intents_spec::Address;
    use serde::{de::Error as _, Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(address: &Address, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&crate::json::base58(address))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Address, D::Error> {
        let text = String::deserialize(deserializer)?;

        crate::json::from_base58(&text).ok_or_else(|| D::Error::custom("expected a base58 address"))
    }
}

/// An address as base58 text, or `null`.
pub mod optional_base58 {
    use intents_spec::Address;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(address: &Option<Address>, serializer: S) -> Result<S::Ok, S::Error> {
        match address {
            Some(address) => super::base58::serialize(address, serializer),
            None => serializer.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Address>, D::Error> {
        let text = Option::<String>::deserialize(deserializer)?;

        text.map(|text| {
            crate::json::from_base58(&text).ok_or_else(|| serde::de::Error::custom("expected a base58 address"))
        })
        .transpose()
    }
}

/// Bytes as standard base64.
pub mod base64 {
    use base64::Engine as _;
    use serde::{de::Error as _, Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&base64::engine::general_purpose::STANDARD.encode(bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(deserializer)?;

        base64::engine::general_purpose::STANDARD.decode(text).map_err(D::Error::custom)
    }
}

/// Bytes as lowercase hex, into a `Vec<u8>` or a fixed array of the length that the text holds.
pub mod hex {
    use serde::{de::Error as _, Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bytes: impl AsRef<[u8]>, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&crate::json::hex(bytes.as_ref()))
    }

    pub fn deserialize<'de, D: Deserializer<'de>, T: TryFrom<Vec<u8>>>(deserializer: D) -> Result<T, D::Error> {
        let text = String::deserialize(deserializer)?;
        let bytes = crate::json::from_hex(&text).ok_or_else(|| D::Error::custom("expected hexadecimal bytes"))?;

        T::try_from(bytes).map_err(|_| D::Error::custom("the hex holds another number of bytes"))
    }
}

/// An integer as decimal text, which a JavaScript number cannot hold above 2^53.
pub mod decimal {
    use core::fmt::Display;
    use core::str::FromStr;

    use serde::{de::Error as _, Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer, T: Display>(value: &T, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(value)
    }

    pub fn deserialize<'de, D: Deserializer<'de>, T>(deserializer: D) -> Result<T, D::Error>
    where
        T: FromStr<Err: Display>,
    {
        String::deserialize(deserializer)?.parse().map_err(D::Error::custom)
    }
}

/// An integer as decimal text, where it sits in an `Option` or a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decimal<T>(pub T);

impl<T: core::fmt::Display> Serialize for Decimal<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        decimal::serialize(&self.0, serializer)
    }
}

impl<'de, T: core::str::FromStr<Err: core::fmt::Display>> Deserialize<'de> for Decimal<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        decimal::deserialize(deserializer).map(Self)
    }
}

/// A version as `major.minor.patch`.
mod version {
    use intents_spec::wire::SemverV1;
    use serde::{de::Error as _, Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(version: &SemverV1, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(version)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<SemverV1, D::Error> {
        intents_compiler::parse_version(&String::deserialize(deserializer)?).map_err(D::Error::custom)
    }
}

/// An account role as the number that `AccountRole` converts from.
pub(crate) mod role {
    use intents_spec::AccountRole;
    use serde::{de::Error as _, Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(role: &AccountRole, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u8(u8::from(*role))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<AccountRole, D::Error> {
        AccountRole::try_from(u8::deserialize(deserializer)?).map_err(|_| D::Error::custom("expected a valid role"))
    }
}

/// A 64-byte signature as base58 text.
pub(crate) mod signature {
    use serde::{de::Error as _, Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(signature: &[u8; 64], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&bs58::encode(signature).into_string())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<[u8; 64], D::Error> {
        let bytes = bs58::decode(String::deserialize(deserializer)?).into_vec().map_err(D::Error::custom)?;

        bytes.try_into().map_err(|_| D::Error::custom("expected a 64-byte signature"))
    }
}
