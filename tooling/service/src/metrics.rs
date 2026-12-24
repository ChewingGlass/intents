//! Request and RPC counters in the Prometheus text format, at `GET /metrics`.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use intents_chain::{Footprint, RpcCalls};

use crate::ErrorCode;

#[derive(Default)]
pub struct Metrics {
    routes: Mutex<BTreeMap<RouteOutcome, RouteTotals>>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct RouteOutcome {
    route: &'static str,
    refused: Option<ErrorCode>,
}

#[derive(Clone, Copy, Default)]
struct RouteTotals {
    requests: u64,
    microseconds: u64,
}

impl Metrics {
    /// `refused` is the error code of a refusal, and `None` for an answer.
    pub fn observe(&self, route: &'static str, refused: Option<ErrorCode>, elapsed: Duration) {
        let mut routes = self.routes.lock().unwrap_or_else(PoisonError::into_inner);
        let totals = routes.entry(RouteOutcome { route, refused }).or_default();
        let microseconds = u64::try_from(elapsed.as_micros()).unwrap_or(u64::MAX);

        totals.requests = totals.requests.saturating_add(1);
        totals.microseconds = totals.microseconds.saturating_add(microseconds);
    }

    pub fn render(&self, calls: RpcCalls, footprint: Footprint) -> String {
        let routes = self.routes.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let mut text = String::from("# TYPE intents_requests_total counter\n");

        for (key, totals) in &routes {
            let outcome = key.refused.map_or_else(|| "ok".to_owned(), |code| code.to_string());
            let labels = format!("route=\"{}\",outcome=\"{outcome}\"", key.route);
            let _ = writeln!(text, "intents_requests_total{{{labels}}} {}", totals.requests);
            let _ = writeln!(text, "intents_request_microseconds_total{{{labels}}} {}", totals.microseconds);
        }

        let rpc = [
            ("getMultipleAccounts", calls.get_multiple_accounts),
            ("simulateTransaction", calls.simulate_transaction),
            ("getLatestBlockhash", calls.get_latest_blockhash),
            ("getProgramAccounts", calls.get_program_accounts),
            ("sendTransaction", calls.send_transaction),
            ("getBlockHeight", calls.get_block_height),
            ("getSignatureStatuses", calls.get_signature_statuses),
            ("getSignaturesForAddress", calls.get_signatures_for_address),
            ("getTransaction", calls.get_transaction),
            ("getGenesisHash", calls.get_genesis_hash),
        ];
        text.push_str("# TYPE intents_rpc_calls_total counter\n");
        rpc.iter().for_each(|(method, count)| {
            let _ = writeln!(text, "intents_rpc_calls_total{{method=\"{method}\"}} {count}");
        });

        let _ = writeln!(text, "intents_cache_reads_total{{result=\"hit\"}} {}", calls.cache_hits);
        let _ = writeln!(text, "intents_cache_reads_total{{result=\"miss\"}} {}", calls.cache_misses);
        let _ = writeln!(text, "intents_subscription_restarts_total {}", calls.subscription_restarts);
        let _ = writeln!(text, "intents_rpc_budget_exceeded_total {}", calls.budget_exceeded);

        let held = [
            ("entries", footprint.entries),
            ("entryBytes", footprint.entry_bytes),
            ("pending", footprint.pending),
            ("followedAccounts", footprint.follows.accounts),
            ("followedPrograms", footprint.follows.programs),
            ("pinned", footprint.follows.pinned),
            ("live", footprint.follows.live),
        ];
        text.push_str("# TYPE intents_cache_held gauge\n");
        held.iter().for_each(|(kind, count)| {
            let _ = writeln!(text, "intents_cache_held{{kind=\"{kind}\"}} {count}");
        });

        text
    }
}
