use std::sync::Arc;

use axum::{extract::State, response::Response, routing::post, Router};

use crate::{
    http::{blocking, Body, Operation},
    requests::{BuildRequest, SendRequest},
    Wallet,
};

pub(super) fn routes() -> Router<Arc<Wallet>> {
    Router::new().route("/send", post(send)).route("/shielded/build", post(build))
}

pub(super) fn development_routes() -> Router<Arc<Wallet>> {
    Router::new().route("/development/send-unverified", post(development_send))
}

async fn send(State(wallet): State<Arc<Wallet>>, Body(request): Body<SendRequest>) -> Response {
    blocking(wallet, Operation::Send(request)).await
}

async fn development_send(State(wallet): State<Arc<Wallet>>, Body(request): Body<SendRequest>) -> Response {
    blocking(wallet, Operation::DevelopmentSend(request)).await
}

async fn build(State(wallet): State<Arc<Wallet>>, Body(request): Body<BuildRequest>) -> Response {
    blocking(wallet, Operation::Build(request)).await
}
