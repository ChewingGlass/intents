use crate::{Service, ServiceError};
use axum::{
    extract::{FromRequest, FromRequestParts, Request},
    http::request::Parts,
};
use serde::de::DeserializeOwned;
use std::{convert::Infallible, sync::Arc};

/// A JSON body, which `axum::Json` reads, refused with the service's error body.
pub(crate) struct Body<T>(pub T);

impl<S: Send + Sync, T: DeserializeOwned> FromRequest<S> for Body<T> {
    type Rejection = ServiceError;

    async fn from_request(request: Request, state: &S) -> Result<Self, Self::Rejection> {
        let axum::Json(body) = axum::Json::from_request(request, state).await?;

        Ok(Self(body))
    }
}

pub(crate) struct RequestContext {
    pub service: Arc<Service>,
    pub tamper: bool,
}

impl FromRequestParts<Arc<Service>> for RequestContext {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, service: &Arc<Service>) -> Result<Self, Self::Rejection> {
        Ok(Self {
            service: Arc::clone(service),
            tamper: service.allow_tamper && parts.headers.get("x-intents-tamper").is_some_and(|value| value == "1"),
        })
    }
}
