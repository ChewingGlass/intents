use crate::http::middleware::Endpoint;
use crate::labels::LabelList;
use crate::requests::wire::WireAddress;
use crate::{labels, ServiceError, Shared};
use axum::{
    extract::{rejection::PathRejection, Path, State},
    routing::get,
    Json,
};
type Answer = Result<Json<LabelList>, ServiceError>;

pub(super) fn routes() -> Vec<Endpoint> {
    vec![
        Endpoint::lookup("/v1/labels/book/{owner}", "labels", get(labels_book)),
        Endpoint::lookup("/v1/labels/{organization}/{name}", "labels", get(labels_list)),
    ]
}

async fn labels_list(State(service): Shared, Path((organization, name)): Path<(String, String)>) -> Answer {
    labels::list(&service, &organization, &name).await.map(Json)
}

async fn labels_book(State(service): Shared, owner: Result<Path<WireAddress>, PathRejection>) -> Answer {
    let Path(WireAddress(owner)) = owner?;

    labels::book(&service, &owner).await.map(Json)
}
