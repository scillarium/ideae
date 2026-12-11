//! Downloads, by curl, under one policy: HTTPS only (redirects too), a
//! connect timeout, and an end to a stall (under 1 KB/s for a minute), so a
//! stalled server never holds a thread for good while a slow link still
//! gets a large file; a whole time and a size where the caller sets them.
//! Not for the UI thread.

use std::path::Path;
use std::process::{Command, Stdio};

pub struct Fetch<'a> {
    url: &'a str,
    within_secs: Option<u64>,
    most_bytes: Option<u64>,
    retries: u32,
    resume: bool,
    headers: Vec<&'a str>,
}

impl<'a> Fetch<'a> {
    pub fn new(url: &'a str) -> Self {
        Self { url, within_secs: None, most_bytes: None, retries: 0, resume: false, headers: Vec::new() }
    }

    /// Given up after this long in all.
    pub fn within(mut self, secs: u64) -> Self {
        self.within_secs = Some(secs);
        self
    }

    /// Refused when larger.
    pub fn at_most(mut self, bytes: u64) -> Self {
        self.most_bytes = Some(bytes);
        self
    }

    /// Tried again this many times when it fails on the way.
    pub fn retries(mut self, n: u32) -> Self {
        self.retries = n;
        self
    }

    /// Into a file: what a try before left in it is kept and gone on from.
    pub fn resume(mut self) -> Self {
        self.resume = true;
        self
    }

    pub fn header(mut self, header: &'a str) -> Self {
        self.headers.push(header);
        self
    }

    /// curl with every flag and the address; its output where the caller puts it.
    pub fn command(&self) -> Command {
        let mut curl = crate::procs::command("curl");
        curl.args(["-fsSL", "--proto", "=https", "--proto-redir", "=https", "--connect-timeout", "20", "--speed-limit", "1024", "--speed-time", "60"]);
        if let Some(secs) = self.within_secs {
            curl.args(["--max-time", &secs.to_string()]);
        }
        if let Some(bytes) = self.most_bytes {
            curl.args(["--max-filesize", &bytes.to_string()]);
        }
        if self.retries > 0 {
            curl.args(["--retry", &self.retries.to_string()]);
        }
        if self.resume {
            curl.args(["-C", "-"]);
        }
        for header in &self.headers {
            curl.args(["-H", header]);
        }
        curl.arg(self.url).stdin(Stdio::null());
        curl
    }

    /// What it gives, whole.
    pub fn bytes(&self) -> Result<Vec<u8>, String> {
        let out = self.command().output().map_err(|e| format!("curl: {e}"))?;
        if !out.status.success() {
            return Err(failed(self.url, &out.stderr));
        }
        Ok(out.stdout)
    }

    /// Into `to`; nothing left of it when it fails (unless resumed later).
    pub fn to_file(&self, to: &Path) -> Result<(), String> {
        let out = self.command().arg("-o").arg(to).stdout(Stdio::null()).output().map_err(|e| format!("curl: {e}"))?;
        if !out.status.success() {
            if !self.resume {
                let _ = std::fs::remove_file(to);
            }
            return Err(failed(self.url, &out.stderr));
        }
        Ok(())
    }
}

/// curl's own last words, or what it was asked.
pub fn failed(url: &str, stderr: &[u8]) -> String {
    let said = String::from_utf8_lossy(stderr);
    match said.lines().rev().map(str::trim).find(|l| !l.is_empty()) {
        Some(line) => format!("{url}: {line}"),
        None => format!("could not download {url}"),
    }
}

#[cfg(test)]
mod tests;
