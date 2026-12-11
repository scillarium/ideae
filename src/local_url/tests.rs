use super::*;

#[test]
fn the_port_of_an_address_and_where_it_is_written() {
    let place = |url: &str| port_place(url).map(|(port, at, written)| (port, url.get(at).unwrap_or_default().to_string(), written));
    assert_eq!(place("http://localhost:3000/a?b"), Some((3000, "3000".into(), true)));
    assert_eq!(place("http://[::1]:8443"), Some((8443, "8443".into(), true)));
    assert_eq!(place("http://localhost/x"), Some((80, String::new(), false)), "the scheme's own, where it would be written");
    assert_eq!(port_place("http://localhost/x").unwrap().1, 16..16);
    assert_eq!(place("https://example.com:3000/"), None, "not of this machine");
}

#[test]
fn addresses_of_this_machine() {
    assert_eq!(local_address("http://localhost:3000/a?b").as_deref(), Some("localhost:3000"));
    assert_eq!(local_address("http://0.0.0.0:8080").as_deref(), Some("127.0.0.1:8080"));
    assert_eq!(local_address("http://app.localhost/").as_deref(), Some("localhost:80"));
    assert_eq!(local_address("https://[::1]:8443/").as_deref(), Some("[::1]:8443"));
    assert_eq!(local_address("https://example.com/"), None);
}
