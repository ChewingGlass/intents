//! Each entry of a table appears once.

/// Whether an entry after `position` has the same key as the entry at `position`.
pub(crate) fn repeated_after<T, K: PartialEq>(entries: &[T], position: usize, key: impl Fn(&T) -> K) -> bool {
    let Some(entry) = entries.get(position) else {
        return false;
    };
    let held = key(entry);

    entries.iter().skip(position.saturating_add(1)).any(|other| key(other) == held)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_only_a_later_entry_with_the_same_key() {
        let entries = [(1, 'a'), (2, 'b'), (1, 'c')];

        assert!(repeated_after(&entries, 0, |entry| entry.0));
        assert!(!repeated_after(&entries, 1, |entry| entry.0));
        assert!(!repeated_after(&entries, 2, |entry| entry.0));
        assert!(!repeated_after(&entries, 0, |entry| entry.1));
        assert!(!repeated_after(&entries, 3, |entry| entry.0));
    }
}
