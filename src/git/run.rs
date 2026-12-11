//! Git run where the repository is, under one policy.

use super::*;

/// git, run where the repository is (this machine or another, through
/// [`crate::hostfs`]) under one policy: no prompt on a terminal (asked
/// through SSH_ASKPASS or failed), no stdin, a session of its own unless a
/// look; what else it needs said by its builder.
pub(crate) struct Git<'a> {
    root: &'a Path,
    args: Vec<&'a str>,
    env: Vec<(&'a str, &'a str)>,
    input: Option<&'a [u8]>,
    within: Option<std::time::Duration>,
    read_only: bool,
}

impl<'a> Git<'a> {
    pub(crate) fn new(root: &'a Path, args: &[&'a str]) -> Self {
        Self { root, args: args.to_vec(), env: vec![("GIT_TERMINAL_PROMPT", "0")], input: None, within: None, read_only: false }
    }

    /// A look that changes nothing: no optional locks, or the file watcher
    /// would see the index rewritten by a refresh and refresh again for good;
    /// names as they are, not quoted (`b/\303\251.rs`) as the rest of the app
    /// does not know them; exit 1 (`diff --no-index` that differs) no failure.
    pub(crate) fn read_only(mut self) -> Self {
        self.read_only = true;
        self.args.splice(0..0, ["-c", "core.quotePath=false"]);
        self.env.push(("GIT_OPTIONAL_LOCKS", "0"));
        self
    }

    /// Nobody to ask for a password or a key: it fails instead (a fetch in the background).
    pub(crate) fn unasked(mut self) -> Self {
        self.env.extend([("SSH_ASKPASS_REQUIRE", "never"), ("GCM_INTERACTIVE", "never")]);
        self
    }

    /// Given up after `within`: an error then, and git ended with what it started.
    pub(crate) fn within(mut self, within: std::time::Duration) -> Self {
        self.within = Some(within);
        self
    }

    pub(crate) fn env(mut self, key: &'a str, value: &'a str) -> Self {
        self.env.push((key, value));
        self
    }

    pub(crate) fn input(mut self, input: &'a [u8]) -> Self {
        self.input = Some(input);
        self
    }

    pub(crate) fn out(self) -> std::io::Result<crate::hostfs::Out> {
        // A look stays on posix_spawn (a session of its own needs a fork of this whole process): it asks no one.
        let how = crate::hostfs::Running { within: self.within, detached: !self.read_only };
        crate::hostfs::run_with(self.root, "git", &self.args, &self.env, self.input, how)
    }

    /// Its output, untrimmed; its error output, trimmed, when it fails.
    pub(crate) fn text(self) -> Result<String, String> {
        let read_only = self.read_only;
        let out = self.out().map_err(failed)?;
        if out.success() || (read_only && out.code == Some(1)) {
            Ok(lossy(out.stdout))
        } else {
            Err(out.stderr.trim().to_string())
        }
    }

    /// What it said, trimmed, for a person: its output, or its error
    /// output when it printed none; the error output (else the output) when it fails.
    pub(crate) fn said(self) -> Result<String, String> {
        let out = self.out().map_err(failed)?;
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let stderr = out.stderr.trim().to_string();
        if out.success() { Ok(if stdout.is_empty() { stderr } else { stdout }) } else { Err(if stderr.is_empty() { stdout } else { stderr }) }
    }
}

/// One file in Latin-1 is no reason to show nothing of all the others:
/// what is not UTF-8 shows as U+FFFD.
/// Why git could not be run: a deadline missed already names it.
pub(super) fn failed(e: std::io::Error) -> String {
    if e.kind() == std::io::ErrorKind::TimedOut { e.to_string() } else { format!("git: {e}") }
}

pub(super) fn lossy(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

/// A look at the repository ([`Git::read_only`]); None when git fails.
pub(super) fn git(root: &Path, args: &[&str]) -> Option<String> {
    Git::new(root, args).read_only().text().ok()
}

/// git that may change the repository: its output, or its error.
pub(crate) fn git_ok(root: &Path, args: &[&str]) -> Result<String, String> {
    Git::new(root, args).text()
}

/// git for an action of the user's: what it said ([`Git::said`]).
pub fn git_said(root: &Path, args: &[&str]) -> Result<String, String> {
    Git::new(root, args).said()
}
