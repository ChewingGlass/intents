use crate::MessageError;
use core::fmt;
use sdp_intents_planner::PlanError;
use solana_rpc_client_api::client_error::ErrorKind;
#[derive(Debug)]
pub enum ClientError {
    Plan(PlanError),
    Rpc(Box<solana_rpc_client_api::client_error::Error>),
    /// The simulation transaction does not compile, such as one over the account limit.
    Compile(String),
    /// The RPC answer or the message does not decode.
    Decode(String),
    /// The transaction does not verify.
    Verify(sdp_intents_planner::VerifyError),
    /// The message needs the signature of this address, and no signer holds its key.
    MissingSigner(String),
    /// A remote recipe's endpoint did not answer, or answered with an error status.
    Remote(String),
    /// A transaction calls a relay program and is not in the shape that a relayer signs.
    Relay(String),
    /// The transaction does not prove the message that its signer expects.
    Unproven(crate::Unproven),
}

impl From<PlanError> for ClientError {
    fn from(error: PlanError) -> Self {
        Self::Plan(error)
    }
}

impl From<MessageError> for ClientError {
    fn from(error: MessageError) -> Self {
        match error {
            MessageError::Plan(error) => Self::Plan(error),
            MessageError::Compile(error) => Self::Compile(error),
            MessageError::Decode(error) => Self::Decode(error),
        }
    }
}

impl From<sdp_intents_planner::VerifyError> for ClientError {
    fn from(error: sdp_intents_planner::VerifyError) -> Self {
        Self::Verify(error)
    }
}

/// A transport error names the request's URL, which can hold an API key, so the error drops it.
impl From<solana_rpc_client_api::client_error::Error> for ClientError {
    fn from(error: solana_rpc_client_api::client_error::Error) -> Self {
        let kind = *error.kind;
        let kind =
            if let ErrorKind::Reqwest(transport) = kind { ErrorKind::Reqwest(transport.without_url()) } else { kind };

        Self::Rpc(Box::new(solana_rpc_client_api::client_error::Error { request: error.request, kind: Box::new(kind) }))
    }
}

impl From<base64::DecodeError> for ClientError {
    fn from(error: base64::DecodeError) -> Self {
        Self::Decode(error.to_string())
    }
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Plan(error) => write!(f, "{error}"),
            Self::Rpc(error) => write!(f, "the RPC call failed: {error}"),
            Self::Compile(error) => write!(f, "the simulation does not compile: {error}"),
            Self::Decode(error) => write!(f, "the answer does not decode: {error}"),
            Self::Verify(error) => write!(f, "the transaction does not verify: {error}"),
            Self::MissingSigner(address) => write!(f, "no signer holds the key of {address}"),
            Self::Remote(error) => write!(f, "the remote endpoint failed: {error}"),
            Self::Relay(error) => write!(f, "the relayed transaction is refused: {error}"),
            Self::Unproven(reason) => write!(f, "the transaction is refused: {reason}"),
        }
    }
}

impl std::error::Error for ClientError {}
