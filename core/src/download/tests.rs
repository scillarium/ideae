use super::*;

fn args(fetch: &Fetch) -> Vec<String> {
    fetch.command().get_args().map(|a| a.to_string_lossy().into_owned()).collect()
}

#[test]
fn every_download_is_https_only_and_ends_when_it_stalls() {
    let plain = args(&Fetch::new("https://example.com/a"));
    for flag in ["--proto", "=https", "--proto-redir", "--connect-timeout", "--speed-limit", "--speed-time"] {
        assert!(plain.iter().any(|a| a == flag), "{flag} in {plain:?}");
    }
    assert_eq!(plain.last().map(String::as_str), Some("https://example.com/a"));
    assert!(!plain.iter().any(|a| a == "--max-time" || a == "-C"));
    let all = args(&Fetch::new("https://example.com/a").within(20).at_most(1000).retries(2).resume().header("Accept: x"));
    for pair in [["--max-time", "20"], ["--max-filesize", "1000"], ["--retry", "2"], ["-C", "-"], ["-H", "Accept: x"]] {
        assert!(all.windows(2).any(|w| w == pair), "{pair:?} in {all:?}");
    }
}

#[test]
fn a_failure_says_curl_s_last_words() {
    assert_eq!(failed("https://x", b"curl: (22) The requested URL returned error: 404\n\n"), "https://x: curl: (22) The requested URL returned error: 404");
    assert_eq!(failed("https://x", b""), "could not download https://x");
}
