//! `switch-use upgrade` and the daily "new version" notice, per the use-family
//! convention (leeguooooo/plugins docs/upgrade.md). Network calls go through
//! curl so the binary carries no TLS stack.

use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;

const NAME: &str = "switch-use";
const REPO: &str = "leeguooooo/switch-use";
const CURRENT: &str = env!("CARGO_PKG_VERSION");
const DAY: u64 = 24 * 3600;

fn parse(v: &str) -> Option<(u64, u64, u64)> {
    let mut it = v.trim().trim_start_matches('v').split('.').map(|p| p.parse::<u64>().ok());
    Some((it.next()??, it.next()??, it.next()??))
}

fn newer(latest: &str, current: &str) -> bool {
    matches!((parse(latest), parse(current)), (Some(l), Some(c)) if l > c)
}

/// The newest non-prerelease release tag, without the leading v.
fn latest(timeout_s: u32) -> Result<String> {
    let mut cmd = Command::new("curl");
    cmd.args(["-fsSL", "-m", &timeout_s.to_string(), "-H", "Accept: application/vnd.github+json"]);
    if let Ok(token) = std::env::var("GITHUB_TOKEN") {
        cmd.args(["-H", &format!("Authorization: Bearer {token}")]);
    }
    let out = cmd
        .arg(format!("https://api.github.com/repos/{REPO}/releases/latest"))
        .output()
        .context("run curl")?;
    if !out.status.success() {
        bail!("GitHub release check failed: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    let v: Value = serde_json::from_slice(&out.stdout).context("parse GitHub reply")?;
    let tag = v["tag_name"].as_str().context("no tag_name in the latest release")?;
    Ok(tag.trim_start_matches('v').to_string())
}

fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
}

fn cache_file() -> PathBuf {
    let base = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".cache"));
    base.join(NAME).join("update-check.json")
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Any of these turns the daily check and its notice off.
fn checks_disabled(is_set: impl Fn(&str) -> bool) -> bool {
    ["CI", "SWITCH_USE_NO_UPDATE_CHECK", "USE_NO_UPDATE_CHECK", "USE_NO_AUTOUPDATE"].into_iter().any(is_set)
}

/// At most once a day, one stderr line when a newer release exists. Silent on any failure.
pub fn notice() {
    if checks_disabled(|k| std::env::var_os(k).is_some()) {
        return;
    }
    let path = cache_file();
    let cached: Option<Value> = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok());
    let fresh = cached.as_ref().and_then(|c| c["checked_at"].as_u64()).is_some_and(|t| now().saturating_sub(t) < DAY);
    let latest = if fresh {
        cached.and_then(|c| c["latest"].as_str().map(String::from))
    } else {
        let l = latest(2).ok();
        // Record the attempt even when offline, so the next call does not retry.
        let _ = std::fs::create_dir_all(path.parent().unwrap());
        let _ = std::fs::write(&path, json!({ "checked_at": now(), "latest": l }).to_string());
        l
    };
    if let Some(l) = latest.filter(|l| newer(l, CURRENT)) {
        eprintln!("{NAME} {l} is available (you have {CURRENT}). Upgrade: {NAME} upgrade");
    }
}

struct Skill {
    channel: &'static str,
    path: PathBuf,
    update: String,
}

fn git_root(p: &Path) -> Option<PathBuf> {
    let out = Command::new("git").arg("-C").arg(p).args(["rev-parse", "--show-toplevel"]).output().ok()?;
    out.status.success().then(|| PathBuf::from(String::from_utf8_lossy(&out.stdout).trim()))
}

fn git_refresh_command(path: &Path) -> Command {
    let mut command = Command::new("git");
    command.arg("-C").arg(path).args(["pull", "--ff-only"]);
    command
}

fn git_update_instruction(path: &Path) -> String {
    format!("git -C '{}' pull --ff-only", path.to_string_lossy().replace('\'', "'\\''"))
}

fn find_skills() -> Vec<Skill> {
    let mut found = Vec::new();
    let plugins = home().join(".claude/plugins/installed_plugins.json");
    if std::fs::read_to_string(&plugins).is_ok_and(|s| s.contains(&format!("\"{NAME}@"))) {
        found.push(Skill {
            channel: "claude-plugin",
            path: plugins,
            update: format!("claude plugin update {NAME}@leeguooooo-plugins"),
        });
    }
    for dir in [".agents/skills", ".claude/skills", ".codex/skills"] {
        let p = home().join(dir).join(NAME);
        let Ok(real) = p.canonicalize() else { continue };
        if !real.join("SKILL.md").exists() || found.iter().any(|s| s.path == real) {
            continue;
        }
        let skill = match git_root(&real) {
            Some(root) => Skill { channel: "git", update: git_update_instruction(&root), path: real },
            None => Skill { channel: "copy", update: format!("npx skills update {NAME}"), path: real },
        };
        if !found.iter().any(|s: &Skill| s.update == skill.update) {
            found.push(skill);
        }
    }
    found
}

fn refresh(skill: &Skill) {
    let ran = match skill.channel {
        "claude-plugin" if which("claude") => {
            Command::new("claude").args(["plugin", "update", &format!("{NAME}@leeguooooo-plugins")]).status()
        }
        "git" => git_refresh_command(&skill.path).status(),
        _ => {
            println!("skill ({}) {}: update it with `{}`", skill.channel, skill.path.display(), skill.update);
            return;
        }
    };
    match ran {
        Ok(s) if s.success() => println!("skill ({}) {}: updated", skill.channel, skill.path.display()),
        _ => println!("skill ({}) {}: not updated; run `{}`", skill.channel, skill.path.display(), skill.update),
    }
}

fn which(bin: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(bin).is_file()))
}

fn installer_command(dir: Option<&Path>, latest: &str) -> Command {
    let mut command = Command::new("sh");
    // Keep download and execution sequential: a pipeline would hide curl's
    // failure behind an empty (or partially downloaded) script's exit status.
    command.args(["-c", "set -eu; t=$(mktemp); trap 'rm -f \"$t\"' EXIT; curl -fsSL \"$1\" -o \"$t\"; sh \"$t\"",
        "switch-use-installer", &format!("https://raw.githubusercontent.com/{REPO}/main/install.sh")]);
    if let Some(dir) = dir { command.env("SWITCH_USE_INSTALL_DIR", dir); }
    command.env("SWITCH_USE_VERSION", format!("v{latest}"));
    command
}

/// Exit code: 0 done or checked, 2 the check or download failed.
pub fn run(check: bool, json_out: bool) -> i32 {
    let latest = match latest(10) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("{NAME}: {e:#}");
            return 2;
        }
    };
    let available = newer(&latest, CURRENT);
    let skills = find_skills();
    if json_out {
        let list: Vec<_> = skills
            .iter()
            .map(|s| json!({ "channel": s.channel, "path": s.path, "update": s.update }))
            .collect();
        println!(
            "{}",
            json!({ "name": NAME, "current": CURRENT, "latest": latest, "update_available": available, "skills": list })
        );
        return 0;
    }
    if check {
        if available {
            println!("{NAME} {CURRENT} -> {latest}");
        } else {
            println!("{NAME} {CURRENT} is up to date");
        }
        return 0;
    }
    if available {
        // Same route as the original install: the release installer, into this binary's directory.
        let dir = std::env::current_exe().ok().and_then(|p| p.canonicalize().ok()).and_then(|p| p.parent().map(Path::to_path_buf));
        match installer_command(dir.as_deref(), &latest).status() {
            Ok(s) if s.success() => println!("{NAME} {CURRENT} -> {latest}"),
            _ => {
                eprintln!("{NAME}: install of {latest} failed");
                return 2;
            }
        }
    } else {
        println!("{NAME} {CURRENT} is up to date");
    }
    let _ = std::fs::write(cache_file(), json!({ "checked_at": now(), "latest": latest }).to_string());
    for s in &skills {
        refresh(s);
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opt_out_env_vars() {
        for var in ["CI", "SWITCH_USE_NO_UPDATE_CHECK", "USE_NO_UPDATE_CHECK", "USE_NO_AUTOUPDATE"] {
            assert!(checks_disabled(|k| k == var), "{var}");
        }
        assert!(!checks_disabled(|_| false));
    }

    #[cfg(unix)]
    #[test]
    fn git_refresh_preserves_path_as_one_literal_argument() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("switch-upgrade-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
        }
        std::fs::create_dir_all(root.join("bin")).unwrap();
        let _cleanup = Cleanup(root.clone());
        let git = root.join("bin/git");
        std::fs::write(&git, b"#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$SWITCH_USE_TEST_ARGV\"\nexit 7\n").unwrap();
        std::fs::set_permissions(&git, std::fs::Permissions::from_mode(0o700)).unwrap();
        let recorded = root.join("argv");
        for name in ["repo with spaces", "repo 'quoted' ; $(touch injected) `touch backtick`", "中文 repo"] {
            let path = root.join(name);
            let status = git_refresh_command(&path)
                .current_dir(&root)
                .env("PATH", format!("{}:/usr/bin:/bin", root.join("bin").display()))
                .env("SWITCH_USE_TEST_ARGV", &recorded)
                .status().unwrap();
            assert_eq!(status.code(), Some(7));
            assert_eq!(std::fs::read_to_string(&recorded).unwrap(),
                format!("-C\n{}\npull\n--ff-only\n", path.display()));
            assert!(!root.join("injected").exists());
            assert!(!root.join("backtick").exists());
            // The printed fallback can also be copied into a shell unchanged.
            let status = Command::new("sh").args(["-c", &git_update_instruction(&path)])
                .current_dir(&root)
                .env("PATH", format!("{}:/usr/bin:/bin", root.join("bin").display()))
                .env("SWITCH_USE_TEST_ARGV", &recorded).status().unwrap();
            assert_eq!(status.code(), Some(7));
            assert_eq!(std::fs::read_to_string(&recorded).unwrap(),
                format!("-C\n{}\npull\n--ff-only\n", path.display()));
            assert!(!root.join("injected").exists());
            assert!(!root.join("backtick").exists());
        }
    }

    #[test]
    fn compares_versions() {
        assert!(newer("0.2.1", "0.2.0"));
        assert!(newer("v1.0.0", "0.9.9"));
        assert!(!newer("0.2.0", "0.2.0"));
        assert!(!newer("garbage", "0.2.0"));
    }
}
