use axum::{
    extract::{Path, RawQuery, State},
    routing::get,
    Json,
};
use serde_json::Value;

use crate::http::middleware::Endpoint;
use crate::{history, ServiceError, Shared};

pub(super) fn routes() -> Vec<Endpoint> {
    vec![Endpoint::read("/v1/wallets/{address}/history", "wallet_history", get(history_of))]
}

async fn history_of(
    State(service): Shared,
    Path(address): Path<String>,
    RawQuery(query): RawQuery,
) -> Result<Json<Value>, ServiceError> {
    history::history(&service, &address, query.as_deref()).await.map(Json)
}
