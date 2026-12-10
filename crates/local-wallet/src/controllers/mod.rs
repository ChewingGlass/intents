mod ring;
mod transactions;

use std::sync::Arc;

use axum::{extract::State, routing::get, Json, Router};
use serde_json::Value;

use crate::{state::SigningPolicy, Wallet};

pub fn router(wallet: Arc<Wallet>) -> Router {
    let transactions = match wallet.signing_policy {
        SigningPolicy::Verified => transactions::routes(),
        SigningPolicy::Development => transactions::routes().merge(transactions::development_routes()),
    };

    Router::new()
        .route("/health", get(health))
        .route("/wallets", get(wallets))
        .merge(transactions)
        .merge(ring::routes())
        .layer(axum::middleware::from_fn(crate::loopback::refuse_foreign_host))
        .with_state(wallet)
}

async fn health() -> &'static str {
    "ok"
}

async fn wallets(State(wallet): State<Arc<Wallet>>) -> Json<Value> {
    Json(wallet.keys.json())
}
