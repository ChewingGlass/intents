use axum::{
    extract::{
        rejection::{PathRejection, QueryRejection},
        Path, Query, State,
    },
    routing::get,
    Json,
};
use serde_json::Value;

use crate::history::PageQuery;
use crate::http::middleware::Endpoint;
use crate::requests::wire::WireAddress;
use crate::{history, ServiceError, Shared};

pub(super) fn routes() -> Vec<Endpoint> {
    vec![Endpoint::read("/v1/wallets/{address}/history", "wallet_history", get(history_of))]
}

async fn history_of(
    State(service): Shared,
    wallet: Result<Path<WireAddress>, PathRejection>,
    query: Result<Query<PageQuery>, QueryRejection>,
) -> Result<Json<Value>, ServiceError> {
    let (Path(WireAddress(wallet)), Query(query)) = (wallet?, query?);

    history::history(&service, wallet, query).await.map(Json)
}
