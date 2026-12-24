use axum::{extract::State, routing::post, Json};

use crate::http::{middleware::Endpoint, Body};
use crate::{vectors, ServiceError, Shared};

type Answer<T> = Result<Json<T>, ServiceError>;

pub(super) fn routes() -> Vec<Endpoint> {
    vec![
        Endpoint::plan("/v1/vector-wallets/create", "create_vector_wallet_in_scope", post(create)),
        Endpoint::plan("/v1/vector-wallets/setup", "create_scoped_vector_wallet", post(setup)),
        Endpoint::lookup("/v1/vector-wallets/discover", "discover_vector_wallets", post(discover)),
        Endpoint::plan("/v1/vector-wallets/prepare", "prepare_vector_intent", post(prepare)),
        Endpoint::plan("/v1/vector-wallets/submit", "submit_vector_intent", post(submit)),
        Endpoint::plan("/v1/vector-wallets/cancel", "cancel_vector_texts", post(cancel)),
        Endpoint::plan("/v1/vector-wallets/relay", "relay_vector_intent", post(relay)),
    ]
}

async fn create(State(service): Shared, Body(request): Body<vectors::Create>) -> Answer<vectors::Created> {
    vectors::create(&service, request).await.map(Json)
}

async fn discover(State(service): Shared, Body(request): Body<vectors::Discovery>) -> Answer<vectors::Discovered> {
    vectors::discover(&service, request).await.map(Json)
}

async fn prepare(State(service): Shared, Body(request): Body<vectors::Prepare>) -> Answer<vectors::Prepared> {
    vectors::prepare(&service, request).await.map(Json)
}

async fn submit(State(service): Shared, Body(request): Body<vectors::Submit>) -> Answer<vectors::Submitted> {
    vectors::submit(&service, request).await.map(Json)
}

async fn setup(State(service): Shared, Body(request): Body<vectors::Setup>) -> Answer<vectors::ScopeSetupMessages> {
    vectors::setup(&service, request).await.map(Json)
}

async fn cancel(State(service): Shared, Body(request): Body<vectors::Cancel>) -> Answer<vectors::PreparedCancel> {
    vectors::cancel(&service, request).await.map(Json)
}

async fn relay(State(service): Shared, Body(request): Body<vectors::Relay>) -> Answer<vectors::Relayed> {
    vectors::relay(&service, request).await.map(Json)
}
