use crate::http::middleware::Endpoint;
use crate::{proposals, ServiceError, Shared};
use axum::{
    extract::{Path, State},
    routing::get,
    Json,
};
use serde_json::Value;

type Answer = Result<Json<Value>, ServiceError>;

pub(super) fn routes() -> Vec<Endpoint> {
    vec![Endpoint::lookup("/v1/multisigs/{multisig}/transactions/{index}/intent", "multisigs", get(stored_intent))]
}

async fn stored_intent(State(service): Shared, Path((multisig, index)): Path<(String, String)>) -> Answer {
    proposals::stored_intent(&service, &multisig, &index).await.map(Json)
}
