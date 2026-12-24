use axum::{
    extract::{rejection::QueryRejection, Path, Query, State},
    routing::get,
    Json,
};
use serde_json::Value;

use crate::history::PageQuery;
use crate::http::middleware::Endpoint;
use crate::{history, ServiceError, Shared};

pub(super) fn routes() -> Vec<Endpoint> {
    vec![Endpoint::read("/v1/wallets/{address}/history", "wallet_history", get(history_of))]
}

async fn history_of(
    State(service): Shared,
    Path(address): Path<String>,
    query: Result<Query<PageQuery>, QueryRejection>,
) -> Result<Json<Value>, ServiceError> {
    let Query(query) = query?;

    history::history(&service, &address, query).await.map(Json)
}
