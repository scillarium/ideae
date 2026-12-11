//! Addresses of this machine (a dev server's): where they are reached, where
//! their port is written.

/// The port of an address on this machine, and where it is written in
/// `url`: its digits, or, not written (the scheme's), the empty place at
/// the end of the host where `:port` would go (the flag false).
#[cfg_attr(not(unix), allow(dead_code))]
pub fn port_place(url: &str) -> Option<(u16, std::ops::Range<usize>, bool)> {
    let port = local_address(url)?.rsplit_once(':')?.1.parse().ok()?;
    let start = url.find("://")? + 3;
    let rest = url.get(start..)?;
    let authority_end = start + rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = url.get(start..authority_end)?;
    match authority.rfind(':').filter(|&at| authority.get(at..).is_some_and(|tail| !tail.contains(']'))) {
        Some(colon) => Some((port, start + colon + 1..authority_end, true)),
        None => Some((port, authority_end..authority_end, false)),
    }
}

/// `host:port` of an address on this machine, for waiting until something
/// listens there.
pub fn local_address(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let authority = authority.rsplit_once('@').map_or(authority, |(_, a)| a);
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) if !port.contains(']') => (host, port.parse::<u16>().ok()?),
        _ => (authority, if scheme == "https" { 443 } else { 80 }),
    };
    let host = match host {
        "localhost" | "127.0.0.1" | "[::1]" => host,
        "0.0.0.0" => "127.0.0.1",
        h if h.ends_with(".localhost") => "localhost",
        _ => return None,
    };
    Some(format!("{host}:{port}"))
}

#[cfg(test)]
mod tests;
