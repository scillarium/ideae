//! Claude Code: hooks through a `--settings` file (agent.rs), session ids
//! the app chooses, transcripts in `~/.claude/projects` (or the profile's
//! `CLAUDE_CONFIG_DIR`), `claude -p` for one question.

use std::path::{Path, PathBuf};

use super::*;

pub struct Claude;

/// The user's own choice of conversation, which stands.
fn picks_conversation(command: &str) -> bool {
    has_flag(command, &["-c", "--continue", "-r", "--resume", "--session-id"])
}

/// Where Claude Code keeps its sessions for this profile.
pub fn config_dir(profile: &Profile) -> Option<PathBuf> {
    profile.var("CLAUDE_CONFIG_DIR").map(PathBuf::from).or_else(|| std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(|h| PathBuf::from(h).join(".claude")))
}

/// Claude Code's folder name for a working directory: each character that
/// is not a letter or a digit becomes a dash.
pub fn project_dir(path: &Path) -> String {
    path.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

/// The context window of the model that answered, by its id
/// (`claude-opus-4-6`, `us.anthropic.claude-sonnet-4-5-v1`, `claude-3-5-haiku`):
/// a million for every model after the ones listed here, so that a new one
/// needs no change; on some of those listed, `[1m]` in the model chosen
/// (`opus[1m]`, `claude-sonnet-4-6[1m]`) makes it a million. 0: not
/// Claude's, guessed by the caller.
fn window_of(answered: &str, chosen: Option<&str>) -> u64 {
    let Some(at) = answered.find("claude-") else { return 0 };
    let mut words = answered.get(at + "claude-".len()..).unwrap_or_default().split(['-', '@', '.']);
    let family = words.next().unwrap_or_default();
    // The ids of before put the version first: `claude-3-5-sonnet`.
    if family.chars().next().is_some_and(|c| c.is_ascii_digit()) || family == "instant" {
        return 200_000;
    }
    // A date (`20250514`) or a revision (`v1`) is no part of the version.
    let numbers: Vec<u32> = words.take_while(|w| w.len() <= 2).map_while(|w| w.parse().ok()).collect();
    let version = (numbers.first().copied().unwrap_or(0), numbers.get(1).copied().unwrap_or(0));
    let longer = match family {
        "opus" if version < (4, 6) => false,
        "opus" if version == (4, 6) => true,
        "sonnet" if version < (4, 0) => false,
        "sonnet" if version < (5, 0) => true,
        "haiku" if version < (5, 0) => false,
        _ => return 1_000_000,
    };
    // `[1m]` counts for the model it names: a choice of Opus says nothing of a Haiku that answered.
    let named = chosen.and_then(|c| c.trim().to_lowercase().strip_suffix("[1m]").map(str::to_string));
    let named = named.is_some_and(|name| !name.is_empty() && answered.to_lowercase().contains(name.trim_start_matches("claude-")));
    if longer && named { 1_000_000 } else { 200_000 }
}

/// The model the profile starts Claude Code with, as it is named there.
fn started_with(profile: &Profile) -> Option<String> {
    flag_value(&profile.command, &["--model"]).map(String::from).or_else(|| profile.var("ANTHROPIC_MODEL"))
}

/// Claude Code told to keep every model to the smaller window.
fn million_off(profile: &Profile) -> bool {
    profile.var("CLAUDE_CODE_DISABLE_1M_CONTEXT").is_some_and(|v| !matches!(v.trim(), "0" | "false"))
}

/// The answer and the tokens it took, of what `claude -p --output-format
/// json` prints; what is no such thing is the answer itself.
pub fn json_answer(printed: &str) -> (String, u64) {
    let Ok(told) = serde_json::from_str::<serde_json::Value>(printed.trim()) else { return (printed.trim().to_string(), 0) };
    let Some(answer) = told["result"].as_str() else { return (printed.trim().to_string(), 0) };
    let used = |key: &str| told["usage"][key].as_u64().unwrap_or(0);
    (answer.trim().to_string(), used("input_tokens") + used("cache_creation_input_tokens") + used("output_tokens"))
}

impl Adapter for Claude {
    fn chooses_session_id(&self) -> bool {
        true
    }

    fn command(&self, profile: &Profile, start: &Start, unasked: bool, hooks: Option<&Hooks>) -> String {
        let mut cmd = profile.command.trim().to_string();
        if cmd.is_empty() {
            cmd = "claude".into();
        }
        // Variants: the same question in every one of them is what nobody sits through.
        if unasked && !has_flag(&cmd, &["--permission-mode", "--dangerously-skip-permissions"]) {
            cmd.push_str(" --permission-mode auto");
        }
        if let Some(settings) = hooks.and_then(|h| h.claude_settings.as_ref()) {
            cmd = format!("{cmd} --settings {}", quote(&settings.display().to_string()));
        }
        if let Some(mcp) = hooks.and_then(|h| h.claude_mcp.as_ref()) {
            cmd = format!("{cmd} --mcp-config {}", quote(&mcp.display().to_string()));
        }
        if picks_conversation(&cmd) {
            return cmd;
        }
        match start {
            Start::New(Some(id)) => format!("{cmd} --session-id {id}"),
            Start::New(None) => cmd,
            // Never begun (it was quit before a first prompt): begun now, under its id.
            Start::Resume(id) => or_else(&format!("{cmd} --resume {id}"), &format!("{cmd} --session-id {id}")),
            Start::Last => or_else(&format!("{cmd} --continue"), &cmd),
            Start::Fork { from, id: Some(id) } => format!("{cmd} --resume {from} --fork-session --session-id {id}"),
            Start::Fork { from, id: None } => format!("{cmd} --resume {from} --fork-session"),
        }
    }

    fn forks(&self) -> bool {
        true
    }

    fn takes_mcp(&self, hooks: Option<&Hooks>) -> bool {
        hooks.is_some_and(|h| h.claude_mcp.is_some())
    }

    /// It asks before each change, as by default, and is told why.
    fn aside(&self, command: &str) -> String {
        let cmd = if command.trim().is_empty() { "claude" } else { command.trim() };
        format!("{cmd} --append-system-prompt {}", quote(super::ASIDE))
    }

    fn events(&self) -> Events {
        Events::All
    }

    fn reports_ready(&self) -> bool {
        true
    }

    fn tells_usage(&self) -> bool {
        true
    }

    fn transcript(&self, profile: &Profile, root: &Path, session: Option<&str>) -> Option<PathBuf> {
        let dir = config_dir(profile)?.join("projects").join(project_dir(root));
        if let Some(id) = session {
            let file = dir.join(format!("{id}.jsonl"));
            if file.is_file() {
                return Some(file);
            }
        }
        std::fs::read_dir(dir)
            .ok()?
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
            .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
            .max_by_key(|(at, _)| *at)
            .map(|(_, path)| path)
    }

    fn usage(&self, profile: &Profile, transcript: &Path) -> Option<crate::usage::Usage> {
        let mut usage = crate::usage::read(transcript)?;
        let window = window_of(&usage.model, started_with(profile).as_deref());
        // What it holds is more than the smaller window: whatever was said, it is the larger.
        usage.window = match window {
            0 => 0,
            _ if usage.context > 200_000 => 1_000_000,
            _ if million_off(profile) => 200_000,
            window => window,
        };
        Some(usage)
    }

    fn last_answer(&self, transcript: &Path) -> Option<String> {
        crate::usage::last_answer(transcript)
    }

    fn resumes(&self) -> bool {
        true
    }

    /// Its projects folder for the working directory: the transcript is
    /// `<id>.jsonl` there, its subagents' and tools' files in `<id>/`.
    fn session_base(&self, profile: &Profile, root: &Path) -> Option<PathBuf> {
        Some(config_dir(profile)?.join("projects").join(project_dir(root)))
    }

    fn session_files(&self, profile: &Profile, root: &Path, session: Option<&str>) -> Option<SessionFiles> {
        let base = self.session_base(profile, root)?;
        let transcript = self.transcript(profile, root, session)?;
        let id = transcript.file_stem()?.to_string_lossy().into_owned();
        let mut files = vec![PathBuf::from(format!("{id}.jsonl"))];
        files.extend(files_under(&base, &base.join(&id)));
        Some(SessionFiles { base, id: Some(id), files })
    }

    fn one_shot(&self, profile: &Profile, ask: &Ask) -> Option<OneShot> {
        let program = program(&profile.command);
        let program = if program.is_empty() { "claude" } else { program }.to_string();
        let mut args: Vec<String> = vec!["-p".into()];
        let answer = match ask {
            // Quick and on its own: no tools, no MCP servers, no session kept.
            Ask::Quick => {
                args.extend(["--model", "haiku", "--tools", "", "--strict-mcp-config", "--no-session-persistence"].map(String::from));
                Answer::Printed
            }
            // Of the agent command only the program and its model are
            // taken: what lets it act without asking, or go on with an
            // earlier talk, is not for a judge. As JSON: with the answer
            // comes what it took.
            Ask::Read(folders) => {
                args.extend(["--no-session-persistence", "--output-format", "json", "--tools", "Read,Grep,Glob"].map(String::from));
                if let Some(model) = flag_value(&profile.command, &["--model"]) {
                    args.extend(["--model".to_string(), model.to_string()]);
                }
                for folder in folders {
                    args.extend(["--add-dir".to_string(), folder.to_string_lossy().into_owned()]);
                }
                Answer::ClaudeJson
            }
        };
        Some(OneShot { program, args, env: profile.env_vars(), answer })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hooks() -> Hooks {
        Hooks { claude_settings: Some(PathBuf::from("/run/h.json")), ..Default::default() }
    }

    fn command(cmd: &str, start: Start, unasked: bool) -> String {
        let profile = Profile { command: cmd.into(), ..Profile::claude_code() };
        Claude.command(&profile, &start, unasked, Some(&hooks()))
    }

    #[test]
    fn sessions_by_id() {
        assert_eq!(command("claude", Start::New(Some("u-1".into())), false), "claude --settings '/run/h.json' --session-id u-1");
        let resumed = command("claude --model opus", Start::Resume("u-1".into()), false);
        assert!(resumed.starts_with("claude --model opus --settings '/run/h.json' --resume u-1"), "{resumed}");
        assert!(resumed.ends_with("claude --model opus --settings '/run/h.json' --session-id u-1 }") || resumed.ends_with("--settings '/run/h.json' --session-id u-1"), "{resumed}");
        // A task of before: the latest conversation in its folder, else a new one.
        let last = command("claude --model opus", Start::Last, false);
        assert!(last.starts_with("claude --model opus --settings '/run/h.json' --continue"), "{last}");
        assert_eq!(last.matches("claude --model opus --settings '/run/h.json'").count(), 2, "{last}");
        // The user's own choice stands.
        assert_eq!(command("claude --resume abc", Start::New(Some("u".into())), false), "claude --resume abc --settings '/run/h.json'");
    }

    #[test]
    fn it_is_given_ideae_s_mcp_server_by_its_terminal() {
        let given = Hooks { claude_mcp: Some(PathBuf::from("/run/h.mcp.json")), ..hooks() };
        let profile = Profile { command: "claude".into(), ..Default::default() };
        assert_eq!(
            Claude.command(&profile, &Start::New(Some("u".into())), false, Some(&given)),
            "claude --settings '/run/h.json' --mcp-config '/run/h.mcp.json' --session-id u"
        );
        assert!(Claude.takes_mcp(Some(&given)) && !Claude.takes_mcp(Some(&hooks())));
    }

    #[test]
    fn unasked_is_auto_mode_unless_chosen() {
        assert_eq!(command("claude --model opus", Start::New(None), true), "claude --model opus --permission-mode auto --settings '/run/h.json'");
        assert_eq!(command("claude --permission-mode plan", Start::New(None), true), "claude --permission-mode plan --settings '/run/h.json'");
        let profile = Profile::claude_code();
        assert_eq!(Claude.command(&profile, &Start::New(None), false, None), "claude");
    }

    #[test]
    fn one_question() {
        let profile = Profile { command: "/usr/local/bin/claude --continue --model opus --permission-mode bypass".into(), ..Profile::claude_code() };
        let judge = Claude.one_shot(&profile, &Ask::Read(vec!["/w/fix a".into()])).unwrap();
        if cfg!(unix) {
            assert_eq!(judge.line(), "'/usr/local/bin/claude' '-p' '--no-session-persistence' '--output-format' 'json' '--tools' 'Read,Grep,Glob' '--model' 'opus' '--add-dir' '/w/fix a'");
        }
        assert_eq!(judge.read_answer(r#"{"result":" Keep B. ","usage":{"input_tokens":10,"cache_creation_input_tokens":5,"output_tokens":3}}"#), ("Keep B.".to_string(), 18));
        let quick = Claude.one_shot(&Profile::claude_code(), &Ask::Quick).unwrap();
        assert_eq!(quick.args, ["-p", "--model", "haiku", "--tools", "", "--strict-mcp-config", "--no-session-persistence"]);
    }

    #[test]
    fn a_session_is_not_taken_for_the_latest_in_its_folder() {
        let dir = std::env::temp_dir().join(format!("ideae-own-transcript-{}", std::process::id()));
        let root = dir.join("repo");
        let folder = dir.join("config").join("projects").join(project_dir(&root));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("other.jsonl"), "{}\n").unwrap();
        let mut profile = Profile::claude_code();
        profile.env.insert("CLAUDE_CONFIG_DIR".into(), dir.join("config").display().to_string());
        let who = |id: Option<&str>| crate::agents::SessionRef { profile: profile.clone(), id: id.map(str::to_string) };
        assert!(who(Some("mine")).own_transcript(&root).is_none());
        assert!(who(Some("other")).own_transcript(&root).is_some());
        assert!(who(None).own_transcript(&root).is_some(), "no id: the latest, as for a task of before ids");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_conversation_starts_from_another() {
        let fork = Start::Fork { from: "from".into(), id: Some("new".into()) };
        assert!(command("claude", fork, false).ends_with("--resume from --fork-session --session-id new"));
    }

    #[test]
    fn transcripts_by_session() {
        let dir = std::env::temp_dir().join(format!("ideae-claude-tr-{}", std::process::id()));
        let root = Path::new("/w/repo.worktrees/fix");
        let projects = dir.join("projects").join(project_dir(root));
        std::fs::create_dir_all(&projects).unwrap();
        std::fs::write(projects.join("aaa.jsonl"), "{}\n").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(projects.join("bbb.jsonl"), "{}\n").unwrap();
        let mut profile = Profile::claude_code();
        profile.env.insert("CLAUDE_CONFIG_DIR".into(), dir.display().to_string());
        assert_eq!(Claude.transcript(&profile, root, Some("aaa")), Some(projects.join("aaa.jsonl")));
        assert_eq!(Claude.transcript(&profile, root, None), Some(projects.join("bbb.jsonl")), "the latest");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_window_is_the_model_that_answered() {
        assert_eq!(window_of("claude-opus-5-5", None), 1_000_000, "a million of itself, no [1m] needed");
        assert_eq!(window_of("claude-sonnet-5-5", Some("sonnet")), 1_000_000);
        assert_eq!(window_of("claude-haiku-5-5", None), 1_000_000);
        assert_eq!(window_of("claude-fable-5-2", None), 1_000_000);
        assert_eq!(window_of("claude-opus-4-7", None), 1_000_000);
        assert_eq!(window_of("claude-opus-4-6", None), 200_000, "4.6 without [1m]");
        assert_eq!(window_of("claude-opus-4-6", Some("opus[1m]")), 1_000_000, "4.6 with it");
        assert_eq!(window_of("claude-opus-4-6", Some("claude-opus-4-6[1m]")), 1_000_000);
        assert_eq!(window_of("us.anthropic.claude-sonnet-4-6-v1", Some("sonnet[1m]")), 1_000_000, "a cloud's id");
        assert_eq!(window_of("claude-sonnet-4-5-20250929", None), 200_000, "a date is not a version");
        assert_eq!(window_of("claude-haiku-4-5", Some("opus[1m]")), 200_000, "Opus chosen with [1m], Haiku answered");
        assert_eq!(window_of("claude-sonnet-4-6", Some("opus[1m]")), 200_000, "[1m] of another model");
        assert_eq!(window_of("claude-opus-4-5", Some("opus[1m]")), 200_000, "no larger window to have");
        assert_eq!(window_of("claude-3-5-sonnet-20241022", None), 200_000);
        assert_eq!(window_of("glm-4.6", None), 0, "not Claude's: guessed as before");
    }

    #[test]
    fn the_window_of_a_session() {
        let dir = std::env::temp_dir().join(format!("ideae-claude-window-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let answer = |model: &str, context: u64| {
            format!(r#"{{"type":"assistant","message":{{"id":"a","model":"{model}","usage":{{"input_tokens":10,"cache_creation_input_tokens":0,"cache_read_input_tokens":{context},"output_tokens":5}}}}}}"#)
        };
        let mut profile = Profile::claude_code();
        profile.env.insert("ANTHROPIC_MODEL".into(), "sonnet".into());
        // A file each: what was read of one is not read again.
        let window = |profile: &Profile, model: &str, context: u64| {
            let transcript = dir.join(format!("{model}-{context}-{}.jsonl", profile.command.len() + profile.env.len()));
            std::fs::write(&transcript, format!("{}\n", answer(model, context))).unwrap();
            Claude.usage(profile, &transcript).unwrap().window()
        };
        assert_eq!(window(&profile, "claude-opus-5-5", 144_000), 1_000_000);
        profile.command = "claude --model opus[1m]".into();
        assert_eq!(window(&profile, "claude-opus-4-6", 144_000), 1_000_000, "the flag over the variable");
        profile.env.insert("CLAUDE_CODE_DISABLE_1M_CONTEXT".into(), "1".into());
        assert_eq!(window(&profile, "claude-opus-5-5", 144_000), 200_000, "the larger window turned off");
        assert_eq!(window(&profile, "claude-opus-5-5", 300_000), 1_000_000, "more than it would hold");
        assert_eq!(window(&profile, "glm-4.6", 144_000), 200_000, "another's model: the guess of before");
        let _ = std::fs::remove_dir_all(dir);
    }
}
