//! The Whirlpools of each mint pair, which one listing finds and the service keeps for
//! [`LIST_LIFETIME`]. A pool's state changes each slot, so the route reads each pool again. Only
//! the list of addresses outlives the request.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use sdp_intents_spec::Address;

pub(super) const LIST_LIFETIME: Duration = Duration::from_secs(60);
/// A request can add a pair, so the lists have a fixed capacity.
const MAX_PAIRS: usize = 1_024;

/// Two different mints in either order. A pool of the pair holds one as mint A and the other as
/// mint B.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Pair {
    lower: Address,
    higher: Address,
}

impl Pair {
    pub fn of(one: Address, other: Address) -> Option<Self> {
        match one.0.cmp(&other.0) {
            core::cmp::Ordering::Less => Some(Self { lower: one, higher: other }),
            core::cmp::Ordering::Greater => Some(Self { lower: other, higher: one }),
            core::cmp::Ordering::Equal => None,
        }
    }

    /// The two orders of (mint A, mint B) that a pool of the pair can hold.
    pub fn orders(&self) -> [[Address; 2]; 2] {
        [[self.lower, self.higher], [self.higher, self.lower]]
    }
}

struct Listed {
    at: Instant,
    pools: Arc<[Address]>,
}

/// Two requests that miss at once both list the pair. The later list replaces the earlier one.
#[derive(Default)]
pub struct OrcaPools {
    lists: Mutex<HashMap<Pair, Listed>>,
}

impl OrcaPools {
    pub(super) fn cached(&self, pair: &Pair, now: Instant) -> Option<Arc<[Address]>> {
        let lists = self.lists.lock().unwrap_or_else(PoisonError::into_inner);

        lists.get(pair).filter(|listed| is_fresh(listed, now)).map(|listed| Arc::clone(&listed.pools))
    }

    /// A full set drops its stale lists first, then its oldest list.
    pub(super) fn store(&self, pair: Pair, pools: Arc<[Address]>, now: Instant) {
        let mut lists = self.lists.lock().unwrap_or_else(PoisonError::into_inner);

        if lists.len() >= MAX_PAIRS && !lists.contains_key(&pair) {
            lists.retain(|_, listed| is_fresh(listed, now));
        }

        if lists.len() >= MAX_PAIRS && !lists.contains_key(&pair) {
            if let Some(oldest) = lists.iter().min_by_key(|(_, listed)| listed.at).map(|(pair, _)| *pair) {
                lists.remove(&oldest);
            }
        }

        lists.insert(pair, Listed { at: now, pools });
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.lists.lock().unwrap_or_else(PoisonError::into_inner).len()
    }
}

fn is_fresh(listed: &Listed, now: Instant) -> bool {
    now.saturating_duration_since(listed.at) < LIST_LIFETIME
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mint(byte: u8) -> Address {
        Address([byte; 32])
    }

    fn pools(byte: u8) -> Arc<[Address]> {
        Arc::from(vec![mint(byte)])
    }

    #[test]
    fn a_pair_is_the_same_in_either_order() {
        assert_eq!(Pair::of(mint(1), mint(2)), Pair::of(mint(2), mint(1)));
        assert_eq!(Pair::of(mint(1), mint(1)), None);
        assert_eq!(Pair::of(mint(2), mint(1)).unwrap().orders(), [[mint(1), mint(2)], [mint(2), mint(1)]]);
    }

    #[test]
    fn the_cache_does_not_serve_another_pair() {
        let cache = OrcaPools::default();
        let now = Instant::now();
        let sol_usdc = Pair::of(mint(1), mint(2)).unwrap();
        let sol_usdt = Pair::of(mint(1), mint(3)).unwrap();
        cache.store(sol_usdc, pools(9), now);

        assert_eq!(cache.cached(&sol_usdc, now).as_deref(), Some(&[mint(9)][..]));
        assert_eq!(cache.cached(&sol_usdt, now), None);
    }

    #[test]
    fn a_list_serves_for_sixty_seconds() {
        let cache = OrcaPools::default();
        let now = Instant::now();
        let pair = Pair::of(mint(1), mint(2)).unwrap();
        cache.store(pair, pools(9), now);

        assert!(cache.cached(&pair, now + Duration::from_secs(59)).is_some());
        assert_eq!(cache.cached(&pair, now + LIST_LIFETIME), None);
    }

    #[test]
    fn a_full_cache_drops_its_oldest_list() {
        let cache = OrcaPools::default();
        let now = Instant::now();
        let pair = |index: usize| {
            let mut bytes = [0; 32];
            bytes[..8].copy_from_slice(&index.to_le_bytes());
            Pair::of(Address(bytes), mint(255)).unwrap()
        };

        for index in 0..MAX_PAIRS {
            cache.store(pair(index), pools(9), now + Duration::from_millis(u64::try_from(index).unwrap()));
        }

        cache.store(pair(MAX_PAIRS), pools(9), now + Duration::from_secs(1));

        assert_eq!(cache.len(), MAX_PAIRS);
        assert_eq!(cache.cached(&pair(0), now + Duration::from_secs(1)), None);
        assert!(cache.cached(&pair(1), now + Duration::from_secs(1)).is_some());
        assert!(cache.cached(&pair(MAX_PAIRS), now + Duration::from_secs(1)).is_some());
    }
}
