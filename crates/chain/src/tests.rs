use solana_hash::Hash;
use solana_rpc_client::nonblocking::rpc_client::RpcClient;

use futures_util::future::BoxFuture;
use serde_json::json;
use solana_rpc_client::mock_sender::MocksMap;
use solana_rpc_client::rpc_client::RpcClientConfig;
use solana_rpc_client::rpc_sender::{RpcSender, RpcTransportStats};
use solana_rpc_client_api::client_error::Result as RpcResult;
use solana_rpc_client_api::request::RpcRequest;

use super::*;

/// Two plans within the age share one `getLatestBlockhash`.
#[tokio::test]
async fn plans_share_a_recent_blockhash() {
    let answer = json!({ "context": { "slot": 1 }, "value": { "blockhash": Hash::new_from_array([7; 32]).to_string(), "lastValidBlockHeight": 150 } });
    let mocks: MocksMap = [(RpcRequest::GetLatestBlockhash, answer)].into_iter().collect();
    let rpc = CachedRpc::with_client(
        RpcClient::new_mock_with_mocks_map("fails", mocks),
        "ws://unused",
        DEFAULT_MAX_AGE,
        SimulateIn::Rpc,
    );

    let first = rpc.latest_blockhash().await.unwrap();
    let second = rpc.latest_blockhash().await.unwrap();

    assert_eq!(first, second);
    assert_eq!(first.last_valid_block_height, 150);
    assert_eq!(rpc.calls().get_latest_blockhash, 1);
}

struct RecentBlockhashes;

impl RpcSender for RecentBlockhashes {
    fn send<'a, 'future>(
        &'a self,
        request: RpcRequest,
        params: serde_json::Value,
    ) -> BoxFuture<'future, RpcResult<serde_json::Value>>
    where
        'a: 'future,
        Self: 'future,
    {
        Box::pin(async move {
            assert_eq!(request, RpcRequest::GetLatestBlockhash);
            let recent = match params.pointer("/0/commitment").and_then(serde_json::Value::as_str) {
                Some("confirmed") => {
                    RecentBlockhash { blockhash: Hash::new_from_array([7; 32]), last_valid_block_height: 180 }
                }
                Some("finalized") => {
                    RecentBlockhash { blockhash: Hash::new_from_array([8; 32]), last_valid_block_height: 150 }
                }
                other => panic!("unexpected commitment {other:?}"),
            };

            Ok(json!({
                "context": { "slot": 100 },
                "value": {
                    "blockhash": recent.blockhash.to_string(),
                    "lastValidBlockHeight": recent.last_valid_block_height,
                },
            }))
        })
    }

    fn get_transport_stats(&self) -> RpcTransportStats {
        RpcTransportStats::default()
    }

    fn url(&self) -> String {
        "mock".to_owned()
    }
}

#[tokio::test]
async fn wallets_and_the_relay_cache_blockhashes_at_their_own_commitment() {
    let rpc = CachedRpc::with_client(
        RpcClient::new_sender(RecentBlockhashes, RpcClientConfig::default()),
        "ws://unused",
        DEFAULT_MAX_AGE,
        SimulateIn::Rpc,
    );

    let wallet = rpc.latest_blockhash().await.unwrap();
    let relay = rpc.latest_finalized_blockhash().await.unwrap();

    assert_eq!(wallet.blockhash, Hash::new_from_array([7; 32]));
    assert_eq!(wallet.last_valid_block_height, 180);
    assert_eq!(relay.blockhash, Hash::new_from_array([8; 32]));
    assert_eq!(relay.last_valid_block_height, 150);
    assert_eq!(rpc.latest_blockhash().await.unwrap(), wallet);
    assert_eq!(rpc.latest_finalized_blockhash().await.unwrap(), relay);
    assert_eq!(rpc.calls().get_latest_blockhash, 2);
}

/// Kora did not find the cached `finalized` blockhash, so the relay reads a new one.
#[tokio::test]
async fn a_refreshed_finalized_blockhash_reads_the_rpc_again() {
    let rpc = CachedRpc::with_client(
        RpcClient::new_sender(RecentBlockhashes, RpcClientConfig::default()),
        "ws://unused",
        DEFAULT_MAX_AGE,
        SimulateIn::Rpc,
    );

    let cached = rpc.latest_finalized_blockhash().await.unwrap();
    let refreshed = rpc.refreshed_finalized_blockhash().await.unwrap();

    assert_eq!(refreshed, cached);
    assert_eq!(rpc.calls().get_latest_blockhash, 2);
    assert_eq!(rpc.latest_finalized_blockhash().await.unwrap(), refreshed);
    assert_eq!(rpc.calls().get_latest_blockhash, 2);
}
