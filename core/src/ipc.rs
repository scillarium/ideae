//! A place on this machine where one process listens for others: a unix
//! socket, or on Windows a loopback port, which any program can reach, so
//! there a token the listener gave out comes first on each connection.

use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

pub trait Stream: Read + Write + Send {
    fn set_timeout(&self, after: Option<Duration>);
}

#[cfg(unix)]
impl Stream for std::os::unix::net::UnixStream {
    fn set_timeout(&self, after: Option<Duration>) {
        let _ = self.set_read_timeout(after);
        let _ = self.set_write_timeout(after);
    }
}

impl Stream for std::net::TcpStream {
    fn set_timeout(&self, after: Option<Duration>) {
        let _ = self.set_read_timeout(after);
        let _ = self.set_write_timeout(after);
    }
}

pub type Incoming = Box<dyn Iterator<Item = Box<dyn Stream>> + Send>;

/// Listens at `socket` (a stale one taken away first); on Windows at a
/// loopback port, connections that do not begin with `token`'s line
/// dropped. What a client connects to ([`connect`]): the socket's path, or
/// `127.0.0.1:port` with `/token` after it when there is one.
pub fn listen(socket: &Path, token: Option<String>) -> std::io::Result<(String, Incoming)> {
    #[cfg(unix)]
    {
        let _ = token;
        if let Some(dir) = socket.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let _ = std::fs::remove_file(socket);
        let listener = std::os::unix::net::UnixListener::bind(socket)?;
        let incoming = std::iter::from_fn(move || listener.accept().ok().map(|(s, _)| Box::new(s) as Box<dyn Stream>));
        Ok((socket.display().to_string(), Box::new(incoming)))
    }
    #[cfg(not(unix))]
    {
        let _ = socket;
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
        let at = listener.local_addr()?;
        let address = match &token {
            Some(token) => format!("{at}/{token}"),
            None => at.to_string(),
        };
        let incoming = std::iter::from_fn(move || {
            loop {
                let (mut stream, _) = listener.accept().ok()?;
                let Some(token) = &token else { return Some(Box::new(stream) as Box<dyn Stream>) };
                stream.set_timeout(Some(Duration::from_secs(2)));
                if first_line(&mut stream).as_deref() == Some(token.as_str()) {
                    stream.set_timeout(None);
                    return Some(Box::new(stream) as Box<dyn Stream>);
                }
            }
        });
        Ok((address, Box::new(incoming)))
    }
}

/// The first line, read a byte at a time so that nothing after it is taken.
#[cfg_attr(unix, allow(dead_code))]
fn first_line(stream: &mut impl Read) -> Option<String> {
    let mut line = Vec::new();
    let mut byte = [0u8];
    while line.len() < 128 {
        stream.read_exact(&mut byte).ok()?;
        if byte[0] == b'\n' {
            return String::from_utf8(line).ok();
        }
        line.push(byte[0]);
    }
    None
}

/// Reaches what [`listen`] gave as `address`, the token sent first when it has one.
pub fn connect(address: &str, within: Duration) -> std::io::Result<Box<dyn Stream>> {
    #[cfg(unix)]
    {
        let _ = within;
        Ok(Box::new(std::os::unix::net::UnixStream::connect(address)?))
    }
    #[cfg(not(unix))]
    {
        let (at, token) = match address.split_once('/') {
            Some((at, token)) => (at, Some(token)),
            None => (address, None),
        };
        let at = at.trim().parse::<std::net::SocketAddr>().map_err(std::io::Error::other)?;
        let mut stream = std::net::TcpStream::connect_timeout(&at, within)?;
        if let Some(token) = token {
            stream.set_timeout(Some(within));
            writeln!(stream, "{token}")?;
            stream.set_timeout(None);
        }
        Ok(Box::new(stream))
    }
}

/// A line to `address`, given a second to go: a report nobody waits on.
pub fn send_line(address: &str, line: &str) -> bool {
    let Ok(mut stream) = connect(address, Duration::from_secs(1)) else { return false };
    stream.set_timeout(Some(Duration::from_secs(1)));
    writeln!(stream, "{line}").is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufRead as _;

    #[test]
    fn a_line_comes_through_and_a_stranger_is_not_heard() {
        let socket = std::env::temp_dir().join(format!("ideae-ipc-{}.sock", std::process::id()));
        let (address, incoming) = listen(&socket, Some("0123456789abcdef".into())).unwrap();
        let heard = std::thread::spawn(move || {
            let mut lines = Vec::new();
            for stream in incoming.take(1) {
                lines.extend(std::io::BufReader::new(stream).lines().map_while(Result::ok));
            }
            lines
        });
        if cfg!(windows) {
            // Without the token: dropped, and the next one is heard.
            let plain = address.split_once('/').map(|(at, _)| at.to_string()).unwrap();
            assert!(send_line(&plain, "not heard"));
        }
        assert!(send_line(&address, "hello"));
        assert_eq!(heard.join().unwrap(), vec!["hello".to_string()]);
        let _ = std::fs::remove_file(&socket);
    }
}
