//! `canvas integrate <host>`: install the one canonical skill (embedded in this binary, so it always
//! matches this version) for Claude Code, Codex, or OpenClaw, plus host-specific permission setup.
use crate::err::{Code, Error, Result};
use std::path::{Path, PathBuf};

/// The canonical skill, compiled in.
pub const SKILL_FILES: &[(&str, &str)] = &[("SKILL.md", include_str!("../skills/canvas-lms/SKILL.md")), ("references/writes.md", include_str!("../skills/canvas-lms/references/writes.md")), ("references/deliverables.md", include_str!("../skills/canvas-lms/references/deliverables.md")), ("agents/openai.yaml", include_str!("../skills/canvas-lms/agents/openai.yaml"))];

/// Read commands run outside Codex's sandbox (network + cache); anything that changes Canvas or
/// local configuration prompts. Subcommands must come first for prefix rules to match.
pub const CODEX_RULES: &str = r#"# Canvas for Agents (written by `canvas integrate codex`)
# Reads run without prompting (outside the sandbox, so they can reach Canvas and save the cache).
prefix_rule(pattern=["canvas", ["brief", "due", "grades", "changes", "show", "find", "course", "get", "sync", "guide", "doctor", "history", "prepare"]], decision="allow", justification="Canvas for Agents read-only commands")
# Changing Canvas, credentials, or settings always asks the user.
prefix_rule(pattern=["canvas", ["commit", "auth", "config", "integrate", "api"]], decision="prompt", justification="Changes the student's Canvas account or local Canvas settings")
"#;

pub const CLAUDE_PERMISSIONS: &str = r#"{
  "permissions": {
    "allow": ["Bash(canvas brief *)", "Bash(canvas due *)", "Bash(canvas grades *)", "Bash(canvas changes *)", "Bash(canvas show *)", "Bash(canvas find *)", "Bash(canvas course *)", "Bash(canvas get *)", "Bash(canvas guide *)", "Bash(canvas prepare *)", "Bash(canvas history *)"],
    "ask": ["Bash(canvas commit *)", "Bash(canvas auth *)", "Bash(canvas config *)", "Bash(canvas integrate *)"]
  }
}"#;

pub const OPENCLAW_APPROVALS: &str = r#"Allowlist reads, so commits go to /approve (needs tools.exec.mode "allowlist" or "ask"; the default "full" never asks):
  {"pattern": "canvas", "argPattern": "^(brief|due|grades|changes|show|find|course|get|sync|guide|doctor|history|prepare)( [^;&|`$]*)?$"}
Do not add a path-only entry for canvas, or commit would be allowed too.
Morning brief with no model call (prints NO_REPLY when nothing changed):
  openclaw automations create "0 7 * * 1-5" --name "Canvas brief" --command-argv '["canvas","brief","--consumer","morning","--quiet-unless-new","NO_REPLY"]' --announce --channel telegram --to <chat>"#;

fn home() -> Result<PathBuf> {
    #[allow(deprecated)]
    std::env::home_dir().ok_or_else(|| Error::internal("No home folder."))
}

fn skill_dir(host: &str) -> Result<PathBuf> {
    let home = home()?;
    Ok(match host {
        "claude" => home.join(".claude/skills/canvas-lms"),
        "codex" => home.join(".agents/skills/canvas-lms"),
        "openclaw" => std::env::var("OPENCLAW_STATE_DIR").map(PathBuf::from).unwrap_or_else(|_| home.join(".openclaw")).join("skills/canvas-lms"),
        other => return Err(Error::usage(format!("Unknown host \"{other}\"; use claude, codex, or openclaw."))),
    })
}

fn codex_rules_path() -> Result<PathBuf> {
    let base = crate::config::non_empty_env("CODEX_HOME").map(PathBuf::from).map_or_else(|| home().map(|h| h.join(".codex")), Ok)?;
    Ok(base.join("rules/canvas.rules"))
}

fn write_file(path: &Path, text: &str, dry_run: bool, done: &mut Vec<String>) -> Result<()> {
    if !dry_run {
        std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
        std::fs::write(path, text)?;
    }
    done.push(format!("{} {}", if dry_run { "would write" } else { "wrote" }, path.display()));
    Ok(())
}

pub fn integrate(host: &str, dry_run: bool, remove: bool) -> Result<String> {
    let installed = |h: &&str| skill_dir(h).ok().and_then(|d| d.parent().and_then(Path::parent).map(Path::exists)).unwrap_or(false);
    let hosts: Vec<&str> = if host == "all" { ["claude", "codex", "openclaw"].into_iter().filter(installed).collect() } else { vec![host] };
    if hosts.is_empty() {
        return Err(Error::new(Code::NotFound, "No Claude Code, Codex, or OpenClaw folder found in your home folder.").fix("Install an agent first, or name the host: canvas integrate claude|codex|openclaw."));
    }
    let mut out = String::new();
    for host in hosts {
        let dir = skill_dir(host)?;
        let mut done = Vec::new();
        if remove {
            if dir.join("SKILL.md").exists() && !dry_run {
                std::fs::remove_dir_all(&dir)?;
            }
            done.push(format!("removed {}", dir.display()));
            if host == "codex" {
                let rules = codex_rules_path()?;
                if rules.exists() && !dry_run {
                    std::fs::remove_file(&rules)?;
                }
                done.push(format!("removed {}", rules.display()));
            }
        } else {
            for (name, text) in SKILL_FILES {
                write_file(&dir.join(name), text, dry_run, &mut done)?;
            }
            if host == "codex" {
                write_file(&codex_rules_path()?, CODEX_RULES, dry_run, &mut done)?;
            }
        }
        out.push_str(&format!("{}\n", host.to_uppercase()));
        for line in done {
            out.push_str(&format!("  {line}\n"));
        }
        if !remove {
            match host {
                "claude" => out.push_str(&format!("  The plugin is the better install (it adds /canvas-lms:brief and a hook that asks before writes):\n    /plugin marketplace add austinintelligence/Canvas-For-Agents\n    /plugin install canvas-lms@canvas-for-agents\n  To skip prompts for reads, add this to ~/.claude/settings.json:\n{CLAUDE_PERMISSIONS}\n")),
                "codex" => out.push_str("  Restart Codex. Check with: codex execpolicy check --rules ~/.codex/rules/canvas.rules -- canvas brief\n"),
                "openclaw" => out.push_str(&format!("  {OPENCLAW_APPROVALS}\n")),
                _ => {}
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    /// Every `canvas …` command written in the skill must exist in this binary, with real flags.
    #[test]
    fn skill_commands_match_the_cli() {
        let cli = crate::cli::Cli::command();
        let globals: Vec<String> = cli.get_arguments().filter_map(|a| a.get_long().map(|l| format!("--{l}"))).collect();
        let mut checked = 0;
        for (name, text) in SKILL_FILES.iter().chain([("rules", CODEX_RULES), ("claude", CLAUDE_PERMISSIONS)].iter()) {
            for snippet in text.split('`').skip(1).step_by(2).chain(text.split('"').skip(1).step_by(2).filter(|s| s.starts_with("Bash(canvas ")).map(|s| s.trim_start_matches("Bash("))) {
                let words: Vec<&str> = snippet.split_whitespace().collect();
                if words.first() != Some(&"canvas") || words.len() < 2 {
                    continue;
                }
                let verb = words[1].trim_end_matches(')');
                let Some(sub) = cli.find_subcommand(verb) else { panic!("{name}: `{snippet}` uses unknown command {verb}") };
                checked += 1;
                let mut scope = sub;
                if let Some(next) = words.get(2).filter(|w| w.chars().all(|c| c.is_ascii_lowercase())) {
                    if let Some(nested) = sub.find_subcommand(next) {
                        scope = nested;
                    } else if sub.has_subcommands() {
                        panic!("{name}: `{snippet}` uses unknown subcommand {next}");
                    }
                }
                for flag in words.iter().filter(|w| w.starts_with("--")) {
                    let flag = flag.trim_end_matches([')', ',', '.', '`']);
                    let known = scope.get_arguments().any(|a| a.get_long().is_some_and(|l| format!("--{l}") == flag)) || globals.iter().any(|g| g == flag);
                    assert!(known, "{name}: `{snippet}` uses unknown flag {flag} for {verb}");
                }
            }
        }
        assert!(checked > 15, "checked {checked} commands");
        for verb in ["brief", "due", "grades", "changes", "show", "find", "course", "get", "sync", "guide", "doctor", "history", "prepare", "commit", "auth", "config", "integrate", "api"] {
            assert!(CODEX_RULES.contains(&format!("\"{verb}\"")), "codex rules cover {verb}");
        }
    }
}
