mod endpoints;
mod history;
mod intents;
mod labels;
mod planning;
mod registry;
mod vectors;

use crate::http::middleware::Endpoint;

pub(crate) fn routes() -> Vec<Endpoint> {
    let routes = registry::routes()
        .into_iter()
        .chain(intents::routes())
        .chain(planning::routes())
        .chain(history::routes())
        .chain(vectors::routes())
        .chain(labels::routes())
        .chain(endpoints::routes());

    routes.collect()
}
