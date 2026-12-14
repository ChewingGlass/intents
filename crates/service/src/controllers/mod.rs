mod endpoints;
mod history;
mod intents;
mod labels;
mod planning;
#[cfg(feature = "private-bunker")]
mod private_bunker;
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
    #[cfg(feature = "private-bunker")]
    let routes = routes.chain(private_bunker::routes());

    routes.collect()
}
