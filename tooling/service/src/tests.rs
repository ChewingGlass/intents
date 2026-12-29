//! The bounds of the service's state and work against a mock RPC: what a stream of requests from
//! one caller can make the service hold, call, or run at once.

use crate::ErrorCode;
use intents_spec::chain::cluster::Cluster;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::routing::get;
use axum::{extract::State, Json};
use serde_json::Value;
use solana_rpc_client::mock_sender::MocksMap;
use solana_rpc_client::nonblocking::rpc_client::RpcClient;
use tower::ServiceExt as _;

use intents_chain::{CachedRpc, FollowFootprint, SimulateIn, DEFAULT_MAX_AGE};
use intents_client::remote::{EndpointPolicy, RemoteTransport};

use crate::listing::Listed;
use crate::{router, Metrics, RegistryListing, Service, ServiceError};

/// A service over a mock RPC that answers every account as absent.
fn service() -> Arc<Service> {
    service_with(MocksMap::default())
}

/// A service over a mock RPC that answers `mocks` first.
pub(crate) fn service_with(mocks: MocksMap) -> Arc<Service> {
    service_with_max_age(mocks, DEFAULT_MAX_AGE)
}

/// A service whose cache serves an account for `max_age`, so a test does not depend on its speed.
pub(crate) fn service_with_max_age(mocks: MocksMap, max_age: Duration) -> Arc<Service> {
    let rpc = RpcClient::new_mock_with_mocks_map("succeeds", mocks);

    Arc::new(service_over(CachedRpc::with_client(rpc, "ws://unused", max_age, SimulateIn::Rpc)))
}

/// A mainnet service without a relay or a prover.
pub(crate) fn service_over(chain: CachedRpc) -> Service {
    Service {
        chain,
        allow_tamper: false,
        metrics: Metrics::default(),
        prover: None,
        relay: None,
        history: crate::LandedHistory::default(),
        vector_wallets: Default::default(),
        registry: RegistryListing::default(),
        orca_pools: crate::OrcaPools::default(),
        remote: RemoteTransport::new(EndpointPolicy::Public).unwrap(),
        cluster: Cluster::Mainnet,
        profiles: crate::profiles::OrganizationProfiles::new(Default::default(), false).unwrap(),
        verified_builds: crate::verified_builds::VerifiedBuilds::off(),
    }
}

async fn get_json(service: &Arc<Service>, uri: &str) -> (StatusCode, Value) {
    let request = Request::builder().uri(uri).body(Body::empty()).unwrap();
    let response = router(Arc::clone(service)).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20).await.unwrap();

    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

/// An id that names no index still answers 404, and leaves nothing that the service follows.
#[tokio::test]
async fn a_thousand_unknown_ids_add_no_subscription() {
    let service = service();

    for name in 0..1_000 {
        let (status, body) = get_json(&service, &format!("/v1/interfaces/acme.org/n{name}")).await;

        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["error"]["code"], "unknownInterface");
    }

    assert_eq!(service.chain.footprint().follows, FollowFootprint::default());
    assert!(service.chain.footprint().entries <= 1_000);
}

/// A list route reads the listing through the cache, and never lists the registry itself.
#[tokio::test]
async fn the_list_routes_make_no_program_account_call() {
    let service = service();

    let (status, body) = get_json(&service, "/v1/registry").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["error"]["code"], "registryLoading");
    assert_eq!(get_json(&service, "/health").await.0, StatusCode::SERVICE_UNAVAILABLE);

    service.registry.set(Listed::default());
    assert_eq!(get_json(&service, "/health").await.0, StatusCode::OK);
    for uri in ["/v1/registry", "/v1/organizations", "/v1/interfaces", "/v1/implementations", "/v1/circuits"] {
        assert_eq!(get_json(&service, uri).await.0, StatusCode::OK, "{uri}");
    }

    let metrics = router(Arc::clone(&service))
        .oneshot(Request::builder().uri("/metrics").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let metrics =
        String::from_utf8(axum::body::to_bytes(metrics.into_body(), 1 << 20).await.unwrap().to_vec()).unwrap();
    assert!(metrics.contains("route=\"registry\",outcome=\"registryLoading\""));
    assert!(metrics.contains("route=\"registry\",outcome=\"ok\""));

    assert_eq!(service.chain.calls().get_program_accounts, 0);
}

/// Past its concurrency, the router answers `503` at once and does not queue the request.
#[tokio::test]
async fn the_router_sheds_a_request_past_its_concurrency() {
    let release = Arc::new(tokio::sync::Notify::new());
    let held = Arc::clone(&release);
    let routes = axum::Router::new().route(
        "/slow",
        get(move || {
            let held = Arc::clone(&held);

            async move { held.notified().await }
        }),
    );
    let limited = crate::with_limits(routes, 1, Duration::from_secs(60));
    let call = |router: axum::Router| async move {
        router.oneshot(Request::builder().uri("/slow").body(Body::empty()).unwrap()).await.unwrap().status()
    };

    let first = tokio::spawn(call(limited.clone()));
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }

    let second = call(limited.clone()).await;
    release.notify_waiters();

    assert_eq!(second, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(first.await.unwrap(), StatusCode::OK);
}

/// A request that runs past its time gets `504`.
#[tokio::test]
async fn the_router_times_a_request_out() {
    let routes = axum::Router::new().route("/slow", get(|| tokio::time::sleep(Duration::from_secs(60))));
    let limited = crate::with_limits(routes, 4, Duration::from_millis(20));
    let request = Request::builder().uri("/slow").body(Body::empty()).unwrap();

    assert_eq!(limited.oneshot(request).await.unwrap().status(), StatusCode::GATEWAY_TIMEOUT);
}

/// A request past its budget gets `422 rpcBudget`, and not `502`.
#[tokio::test]
async fn a_spent_budget_is_the_request_s_refusal() {
    let error = ServiceError::from(intents_chain::ChainError::BudgetExceeded { limit: 20 });

    assert_eq!((error.status, error.code), (StatusCode::UNPROCESSABLE_ENTITY, ErrorCode::RpcBudget));
    let service = service();
    let endpoint = crate::http::middleware::Endpoint::local("/budget", "budget", get(budgeted_lookup));
    let routes = endpoint.install(axum::Router::new(), &service).with_state(Arc::clone(&service));
    let response = routes.oneshot(Request::builder().uri("/budget").body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body["error"]["code"], "rpcBudget");
    assert_eq!(service.chain.calls().get_multiple_accounts, 0);
}

async fn budgeted_lookup(State(service): crate::Shared) -> Result<Json<Value>, ServiceError> {
    service.chain.accounts(&[intents_spec::Address([9; 32])], intents_chain::Freshness::Live).await?;

    Ok(Json(serde_json::json!({})))
}

pub(crate) async fn post_json(service: &Arc<Service>, uri: &str, body: Value) -> (StatusCode, Value) {
    let request = Request::builder()
        .method("POST")
        .uri(uri)
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let response = router(Arc::clone(service)).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20).await.unwrap();

    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

/// Each read of a batch answers in its place, and the batch reads every index in one call.
#[tokio::test]
async fn a_batch_answers_each_read_in_order_from_one_index_call() {
    let absent = serde_json::json!({ "context": { "slot": 5 }, "value": vec![Value::Null; 30] });
    let service =
        service_with([(solana_rpc_client_api::request::RpcRequest::GetMultipleAccounts, absent)].into_iter().collect());
    let reads: Vec<Value> = (0..30)
        .map(|at| serde_json::json!({ "interface": format!("acme.org/r{at}@^1"), "inputs": {} }))
        .chain([serde_json::json!({ "interface": "not an id", "inputs": {} })])
        .collect();

    let (status, body) = post_json(&service, "/v1/reads", serde_json::json!({ "reads": reads })).await;

    assert_eq!(status, StatusCode::OK);
    let answers = body["reads"].as_array().unwrap();
    assert_eq!(answers.len(), 31);
    assert!(answers.iter().take(30).all(|answer| answer["error"]["code"] == "unknownInterface"));
    assert_eq!(answers[30]["error"]["code"], "invalidRequest");
    assert_eq!(body["rpcCalls"]["getMultipleAccounts"], 1);
    assert_eq!(service.chain.calls().get_multiple_accounts, 1);
}

/// A batch holds at most 100 reads.
#[tokio::test]
async fn a_batch_of_more_than_100_reads_is_refused() {
    let reads: Vec<Value> =
        (0..101).map(|_| serde_json::json!({ "interface": "acme.org/r@^1", "inputs": {} })).collect();

    let (status, body) = post_json(&service(), "/v1/reads", serde_json::json!({ "reads": reads })).await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalidRequest");
}

/// A page can send a `text/plain` body without a preflight, so a route reads only a JSON body.
#[tokio::test]
async fn a_body_without_the_json_content_type_is_refused() {
    let request = Request::builder()
        .method("POST")
        .uri("/v1/vector-wallets/relay")
        .header("content-type", "text/plain")
        .body(Body::from(r#"{"messageBytes":"","signatures":[]}"#))
        .unwrap();

    let response = router(service()).oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body["error"]["code"], "invalidRequest");
}
