//! The service's own remote recipes. An endpoint answers a refusal as `{ "error", "code" }`, the
//! form that a remote recipe's caller reads.

use axum::response::{IntoResponse, Response};
use axum::{extract::State, routing::post, Json};
use serde_json::{json, Value};

use crate::http::{middleware::Endpoint, Body, ErrorCode};
use crate::requests::endpoints::{OrcaQuoteRequest, OrcaRouteRequest};
use crate::{orca_route, ServiceError, Shared};

pub(super) fn routes() -> Vec<Endpoint> {
    vec![
        Endpoint::read("/v1/endpoints/orca/whirlpools/route", "orcaRoute", post(orca_whirlpools_route)),
        Endpoint::read("/v1/endpoints/orca/whirlpools/quote", "orcaQuote", post(orca_whirlpools_quote)),
    ]
}

async fn orca_whirlpools_route(
    State(service): Shared,
    Body(body): Body<OrcaRouteRequest>,
) -> Result<Json<Value>, EndpointRefusal> {
    orca_route::route(&service, &body.inputs).await.map(Json).map_err(EndpointRefusal)
}

async fn orca_whirlpools_quote(
    State(service): Shared,
    Body(body): Body<OrcaQuoteRequest>,
) -> Result<Json<Value>, EndpointRefusal> {
    orca_route::quote(&service, &body.inputs).await.map(Json).map_err(EndpointRefusal)
}

struct EndpointRefusal(ServiceError);

impl IntoResponse for EndpointRefusal {
    fn into_response(self) -> Response {
        let ServiceError { status, code, message, .. } = self.0;
        let mut response = (status, Json(json!({ "error": message, "code": code }))).into_response();
        response.extensions_mut().insert(ErrorCode(code));

        response
    }
}
