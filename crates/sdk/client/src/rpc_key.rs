//! The key of a private RPC. `RPC_URL` names the RPC. `RPC_KEY`, when it is set, is the Helius
//! `api-key` query of that URL. The key attaches only to the URL that `RPC_URL` names, so an `--rpc`
//! to another host never sends it.

/// `url` with `RPC_KEY` as its `api-key` query, when `url` is the value of `RPC_URL` and holds no
/// `api-key=` query.
pub fn with_env_key(url: &str) -> String {
    with_key(url, std::env::var("RPC_URL").ok().as_deref(), std::env::var("RPC_KEY").ok().as_deref())
}

fn with_key(url: &str, rpc_url: Option<&str>, rpc_key: Option<&str>) -> String {
    let (Some(rpc_url), Some(key)) = (rpc_url, rpc_key) else { return url.to_owned() };
    if url != rpc_url || key.is_empty() || url.contains("api-key=") {
        return url.to_owned();
    }

    let has_path = url.split_once("://").is_some_and(|(_, rest)| rest.contains('/'));
    let separator = match (url.contains('?'), has_path) {
        (true, _) => "&",
        (false, true) => "?",
        (false, false) => "/?",
    };

    format!("{url}{separator}api-key={key}")
}

#[cfg(test)]
mod tests {
    use super::with_key;

    const URL: &str = "https://devnet.helius-rpc.com/";

    #[test]
    fn the_key_attaches_to_the_url_in_rpc_url() {
        assert_eq!(with_key(URL, Some(URL), Some("k")), "https://devnet.helius-rpc.com/?api-key=k");
        assert_eq!(
            with_key("https://rpc.example", Some("https://rpc.example"), Some("k")),
            "https://rpc.example/?api-key=k"
        );
        assert_eq!(
            with_key("https://rpc.example/?a=1", Some("https://rpc.example/?a=1"), Some("k")),
            "https://rpc.example/?a=1&api-key=k"
        );
    }

    #[test]
    fn the_key_never_attaches_to_another_url() {
        assert_eq!(with_key("http://127.0.0.1:8899", Some(URL), Some("k")), "http://127.0.0.1:8899");
        assert_eq!(with_key(URL, None, Some("k")), URL);
        assert_eq!(with_key(URL, Some(URL), None), URL);
    }

    #[test]
    fn a_url_with_a_key_keeps_it() {
        let keyed = "https://devnet.helius-rpc.com/?api-key=mine";
        assert_eq!(with_key(keyed, Some(keyed), Some("other")), keyed);
    }
}
