use std::time::Duration;

use reqwest::Url;
use sdp_intents_planner::Account;
use sdp_intents_spec::cluster::MAINNET;
use sdp_intents_spec::Address;
use solana_commitment_config::CommitmentConfig;
use solana_rpc_client::http_sender::HttpSender;
use solana_rpc_client::rpc_client::{RpcClient, RpcClientConfig};

use crate::rpc::fetch_accounts;
use crate::{Client, ClientError};

pub(crate) enum VerificationAccounts<'a> {
    Single(&'a RpcClient),
    Loopback(Box<RpcClient>),
    Paired { primary: Box<RpcClient>, secondary: Box<RpcClient> },
}

impl VerificationAccounts<'_> {
    pub(crate) fn for_signing(client: &Client) -> Result<VerificationAccounts<'_>, ClientError> {
        let primary = endpoint(&client.rpc.url())?;
        let Some(secondary) = client.signing_rpc.as_deref() else {
            if !loopback(&primary) {
                return Err(refused("signing requires two independent RPC providers"));
            }

            let rpc = client_for(&primary)?;
            check_development_cluster(Address(rpc.get_genesis_hash()?.to_bytes()))?;

            return Ok(VerificationAccounts::Loopback(Box::new(rpc)));
        };

        let secondary = endpoint(secondary)?;
        if host(&primary) == host(&secondary) {
            return Err(refused("the signing RPC providers must use different hosts"));
        }

        let primary = client_for(&primary)?;
        let secondary = client_for(&secondary)?;
        if primary.get_genesis_hash()? != secondary.get_genesis_hash()? {
            return Err(refused("the signing RPC providers serve different clusters"));
        }

        Ok(VerificationAccounts::Paired { primary: Box::new(primary), secondary: Box::new(secondary) })
    }

    pub(crate) fn read(&self, addresses: &[Address]) -> Result<Vec<Option<Account>>, ClientError> {
        match self {
            Self::Single(rpc) => fetch_accounts(rpc, addresses, CommitmentConfig::processed()),
            Self::Loopback(rpc) => fetch_accounts(rpc, addresses, CommitmentConfig::processed()),
            Self::Paired { primary, secondary } => {
                let commitment = CommitmentConfig::confirmed();
                let primary = fetch_accounts(primary, addresses, commitment)?;
                let secondary = fetch_accounts(secondary, addresses, commitment)?;
                if primary != secondary {
                    return Err(refused("the signing RPC providers disagree on the requested accounts"));
                }

                Ok(primary)
            }
        }
    }
}

fn check_development_cluster(genesis: Address) -> Result<(), ClientError> {
    if genesis == MAINNET {
        return Err(refused("mainnet signing requires two independent RPC providers"));
    }

    Ok(())
}

fn endpoint(source: &str) -> Result<Url, ClientError> {
    let server = Url::parse(source).map_err(|_| refused("the signing RPC URL is invalid"))?;
    let allowed = server.scheme() == "https" || (server.scheme() == "http" && loopback(&server));
    if !allowed
        || server.host_str().is_none()
        || !server.username().is_empty()
        || server.password().is_some()
        || server.fragment().is_some()
    {
        return Err(refused("signing RPC URLs must use HTTPS or a loopback address"));
    }

    Ok(server)
}

fn host(server: &Url) -> Option<&str> {
    server.host_str().map(|host| host.trim_end_matches('.'))
}

fn loopback(server: &Url) -> bool {
    matches!(host(server), Some("localhost" | "127.0.0.1" | "[::1]"))
}

#[allow(clippy::disallowed_methods, reason = "the Solana RPC sender needs a client with redirects disabled")]
fn client_for(server: &Url) -> Result<RpcClient, ClientError> {
    let transport = reqwest::Client::builder()
        .default_headers(HttpSender::default_headers())
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(15));

    let transport = if loopback(server) { transport.no_proxy() } else { transport };
    let transport = transport.build().map_err(|_| refused("the signing RPC client could not start"))?;

    Ok(RpcClient::new_sender(HttpSender::new_with_client(server, transport), RpcClientConfig::default()))
}

fn refused(reason: &str) -> ClientError {
    ClientError::Decode(reason.to_owned())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use serde_json::{json, Value};
    use solana_rpc_client_api::request::RpcRequest;

    use super::*;

    fn mocked_accounts(data: &str) -> Box<RpcClient> {
        let account = json!({
            "owner": "11111111111111111111111111111111",
            "lamports": 1,
            "data": [data, "base64"],
            "executable": false,
            "rentEpoch": 0,
        });
        let response = json!({ "context": { "slot": 1 }, "value": [account] });
        let methods: HashMap<RpcRequest, Value> = HashMap::from([(RpcRequest::GetMultipleAccounts, response)]);

        Box::new(RpcClient::new_mock_with_mocks("succeeds", methods))
    }

    #[test]
    fn a_remote_signer_needs_independent_rpc_hosts() {
        let client = Client::new("https://registry.example");
        assert!(VerificationAccounts::for_signing(&client).is_err());

        let client = client.with_signing_rpc("https://REGISTRY.example.:12345/second");
        assert!(VerificationAccounts::for_signing(&client).is_err());

        assert!(check_development_cluster(MAINNET).is_err());
        assert!(check_development_cluster(Address([1; 32])).is_ok());
    }

    #[test]
    fn signing_reads_require_matching_account_bytes() {
        let addresses = [Address([1; 32])];
        let agreeing =
            VerificationAccounts::Paired { primary: mocked_accounts("AA=="), secondary: mocked_accounts("AA==") };
        let disagreeing =
            VerificationAccounts::Paired { primary: mocked_accounts("AA=="), secondary: mocked_accounts("AQ==") };
        let malformed =
            VerificationAccounts::Paired { primary: mocked_accounts("AA=="), secondary: mocked_accounts("!") };

        let expected = vec![Some(Account { owner: Address::default(), lamports: 1, data: vec![0] })];
        assert_eq!(agreeing.read(&addresses).ok(), Some(expected));
        assert!(disagreeing.read(&addresses).is_err());
        assert!(malformed.read(&addresses).is_err());
    }
}
