//! A commit message written by the agent for quick questions.

use std::path::Path;

use crate::git;

/// A commit message for what would be committed (the staged changes, or
/// all of them), written by the agent for quick questions (`claude -p`…)
/// in the style of the latest commits.
pub fn suggest(root: &Path, staged_only: bool) -> Result<String, String> {
    let Some(profile) = crate::state::with_settings(|s| s.quick_profile().cloned()) else {
        return Err("No agent to write it: add one in Settings → Agents".into());
    };
    let Some(asked) = profile.adapter().one_shot(&profile, &crate::agents::Ask::Quick) else {
        return Err(format!("{} cannot answer one question: choose another agent for quick questions in Settings → Agents", profile.name));
    };
    const MAX_DIFF: usize = 60_000;
    let mut diff = if staged_only { git::staged_patch(root) } else { git::working_patch(root) };
    if diff.trim().is_empty() {
        return Err("Nothing to describe".into());
    }
    if diff.len() > MAX_DIFF {
        let mut cut = MAX_DIFF;
        while !diff.is_char_boundary(cut) {
            cut -= 1;
        }
        diff.truncate(cut);
        diff.push_str("\n[… the rest of the diff is left out]\n");
    }
    let examples = git::recent_messages(root, 12);
    let prompt = format!(
        "Write the git commit message for the diff below. Match the recent commits of this \
         repository: language, length and form of the subject, whether there is a body and how it \
         reads. Leave out trailers such as Co-Authored-By. Answer with the message only, no quotes, \
         no code fences.\n\nRecent commits, separated by ---:\n{}\n\nThe diff:\n{diff}",
        examples.join("\n---\n")
    );
    let name = profile.name.clone();
    let (out, err) = asked.ask(&prompt, Some(root), std::time::Duration::from_secs(180)).map_err(|e| format!("{name}: {e}"))?;
    let text = asked.read_answer(&out).0.trim_matches('`').trim().to_string();
    if !text.is_empty() {
        Ok(text)
    } else {
        let err = err.trim();
        Err(if err.is_empty() { format!("{name} gave no message") } else { err.to_string() })
    }
}
