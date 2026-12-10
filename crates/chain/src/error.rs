use solana_rpc_client_api::client_error::ErrorKind;

/// A failed RPC call, as text, so that every request that shares a fetch gets the same error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChainError {
    Rpc(String),
    /// The RPC answer does not decode, or a transaction does not compile.
    Decode(String),
    /// The request spent its budget of RPC calls, so the call was not made.
    BudgetExceeded {
        limit: u64,
    },
}

/// A transport error names the request's URL, which can hold an API key, so the text drops it.
impl From<solana_rpc_client_api::client_error::Error> for ChainError {
    fn from(error: solana_rpc_client_api::client_error::Error) -> Self {
        let kind = *error.kind;

        if let ErrorKind::Reqwest(transport) = kind {
            Self::Rpc(transport.without_url().to_string())
        } else {
            Self::Rpc(kind.to_string())
        }
    }
}

impl From<sdp_intents_client::ClientError> for ChainError {
    fn from(error: sdp_intents_client::ClientError) -> Self {
        Self::Decode(error.to_string())
    }
}

impl core::fmt::Display for ChainError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Rpc(error) => write!(f, "the RPC call failed: {error}"),
            Self::Decode(error) => write!(f, "the RPC answer does not decode: {error}"),
            Self::BudgetExceeded { limit } => write!(f, "the request spent its budget of {limit} RPC calls"),
        }
    }
}

impl std::error::Error for ChainError {}

#[cfg(test)]
mod tests {
    use solana_rpc_client::nonblocking::rpc_client::RpcClient;

    use super::ChainError;

    #[tokio::test]
    async fn a_transport_error_does_not_name_the_api_key() {
        let rpc = RpcClient::new("http://127.0.0.1:1/?api-key=secret".to_owned());
        let error = rpc.get_slot().await.map(|_| ()).map_err(ChainError::from);

        assert!(matches!(&error, Err(ChainError::Rpc(text)) if !text.contains("secret")), "{error:?}");
    }
}
