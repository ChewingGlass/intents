use serde::{Deserialize, Serialize};

use intents_check_call::vector::VectorPrograms;
use intents_client::message::WireMessage;

use crate::kora::{co_signature, from_base64, submit_vector};
use crate::requests::wire::WireAddress;
use crate::{Service, ServiceError};

use super::refused;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Relay {
    message_bytes: String,
    signatures: Vec<CoSigned>,
    /// The key that wrote the signature buffer of an ML-DSA-44 `Verify` that reads one.
    #[serde(default)]
    signature_writer: Option<WireAddress>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CoSigned {
    address: String,
    signature: String,
}

/// Kora pays for a submitted Vector relay whose new accounts' keys signed it. The gateway admits
/// the same shape as a relay that `submit` sends, and each signer beside Kora needs its signature.
/// A `Verify` that reads a signature buffer reads the buffer of `signatureWriter`.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct Relayed {
    signature: String,
}

pub(crate) async fn relay(service: &Service, request: Relay) -> Result<Relayed, ServiceError> {
    let co_signatures = request
        .signatures
        .iter()
        .map(|signed| co_signature(&signed.address, &signed.signature))
        .collect::<Result<Vec<_>, _>>()?;
    let bytes = from_base64(&request.message_bytes).map_err(|error| refused(error.to_string()))?;
    let message = WireMessage::parse(&bytes)?;
    let programs = VectorPrograms::for_cluster(service.cluster);
    let writer = request.signature_writer.map(|WireAddress(writer)| writer);
    let signature = submit_vector(service, &message, programs, &co_signatures, writer).await?;

    Ok(Relayed { signature })
}
