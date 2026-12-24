use std::sync::Arc;
use std::time::Instant;

use axum::{
    extract::{Request, State},
    middleware::{self, Next},
    response::Response,
    routing::MethodRouter,
    Router,
};
use intents_chain::RpcBudget;

use crate::{ErrorCode, Service};

pub(crate) struct Endpoint {
    path: &'static str,
    method: MethodRouter<Arc<Service>>,
    policy: Policy,
}

#[derive(Clone, Copy)]
struct Policy {
    name: &'static str,
    budget: RpcBudget,
}

#[derive(Clone)]
struct Observation {
    service: Arc<Service>,
    policy: Policy,
}

impl Endpoint {
    pub fn lookup(path: &'static str, name: &'static str, method: MethodRouter<Arc<Service>>) -> Self {
        Self::new(path, method, Policy { name, budget: RpcBudget::calls(20) })
    }

    pub fn plan(path: &'static str, name: &'static str, method: MethodRouter<Arc<Service>>) -> Self {
        Self::new(path, method, Policy { name, budget: RpcBudget::calls(200) })
    }

    pub fn read(path: &'static str, name: &'static str, method: MethodRouter<Arc<Service>>) -> Self {
        Self::new(path, method, Policy { name, budget: RpcBudget::calls(60) })
    }

    /// A batch of up to 100 reads. Its rounds merge the fetches of every read, so most batches take a
    /// few calls, and a batch that names many accounts takes one call for each 100 of them.
    pub fn read_batch(path: &'static str, name: &'static str, method: MethodRouter<Arc<Service>>) -> Self {
        Self::new(path, method, Policy { name, budget: RpcBudget::calls(200) })
    }

    #[cfg(test)]
    pub fn local(path: &'static str, name: &'static str, method: MethodRouter<Arc<Service>>) -> Self {
        Self::new(path, method, Policy { name, budget: RpcBudget::calls(0) })
    }

    fn new(path: &'static str, method: MethodRouter<Arc<Service>>, policy: Policy) -> Self {
        Self { path, method, policy }
    }

    pub fn install(self, router: Router<Arc<Service>>, service: &Arc<Service>) -> Router<Arc<Service>> {
        let observation = Observation { service: Arc::clone(service), policy: self.policy };
        let method = self.method.layer(middleware::from_fn_with_state(observation, observe));

        router.route(self.path, method)
    }
}

async fn observe(State(observation): State<Observation>, request: Request, next: Next) -> Response {
    let started = Instant::now();
    let counted = intents_chain::counted(observation.policy.budget, next.run(request)).await;
    let response = counted.output;
    let refused = response.extensions().get::<ErrorCode>().copied();
    let outcome = refused.or((!response.status().is_success()).then_some(ErrorCode::InvalidRequest));
    observation.service.metrics.observe(observation.policy.name, outcome, started.elapsed());

    response
}
