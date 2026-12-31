//! Exercise the real CLI with isolated stores; never launch an AI provider.
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use chrono::{Duration, Utc};
use serde_json::{Value, json};

struct Fixture {
    directory: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let this = Self {
            directory: tempfile::tempdir().unwrap(),
        };
        fs::create_dir_all(this.home().join(".ark")).unwrap();
        fs::write(
            this.home().join(".ark/config.toml"),
            "auto_mode = true\nauto_silent = true\n",
        )
        .unwrap();
        this
    }

    fn home(&self) -> &Path {
        self.directory.path()
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ark"));
        command
            .env("HOME", self.home())
            .env("CODEX_HOME", self.home().join(".codex"))
            .env("CLAUDE_CONFIG_DIR", self.home().join(".claude"))
            .env("ARK_AUTO_DEBUG", "1")
            .current_dir(self.home());
        command
    }

    fn run(&self, arguments: &[&str]) -> Output {
        let output = self.command().args(arguments).output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        output
    }

    fn pending(&self, pid: &str) -> PathBuf {
        self.home().join(format!(".ark/pending/{pid}.json"))
    }

    fn pre(&self, provider: &str, pid: &str) {
        self.run(&[
            "_hook",
            "pre",
            "--provider",
            provider,
            "--cwd",
            self.home().to_str().unwrap(),
            "--pid",
            pid,
        ]);
    }

    fn post(&self, pid: &str) -> Output {
        self.run(&["_hook", "post", "--pid", pid])
    }

    fn edit_pending(&self, pid: &str, edit: impl FnOnce(&mut Value)) {
        let path = self.pending(pid);
        let mut entries: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        edit(&mut entries[0]);
        fs::write(path, serde_json::to_vec(&entries).unwrap()).unwrap();
    }

    fn rollout(&self, id: &str, timestamp: chrono::DateTime<Utc>, tail: &str) -> PathBuf {
        let directory = self
            .home()
            .join(".codex/sessions")
            .join(timestamp.format("%Y/%m/%d").to_string());
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join(format!("rollout-test-{id}.jsonl"));
        let metadata = json!({"type": "session_meta", "payload": {
            "id": id, "cwd": self.home(), "timestamp": timestamp, "source": "cli"
        }});
        fs::write(&path, format!("{metadata}\n{tail}")).unwrap();
        path
    }
}

#[test]
fn cleanup_previews_and_protects_stars() {
    use std::{io::Write, process::Stdio};
    let f = Fixture::new();
    let path = f.home().join(".ark/ark.db");
    let preview = |args: &[&str]| String::from_utf8(f.run(args).stdout).unwrap();
    preview(&["prune", "-p"]);
    assert!(!path.exists());
    f.run(&["ls"]);
    let db = rusqlite::Connection::open(path).unwrap();
    let old = (Utc::now() - Duration::days(40)).to_rfc3339();
    let recent = (Utc::now() - Duration::days(16)).to_rfc3339();
    db.execute_batch(&format!(
        "INSERT INTO sessions(id,session_id,provider,cwd,starred,created_at,last_opened_at) VALUES
        ('old','one','codex','/',0,'{old}',NULL),
        ('keep','two','codex','/',1,'{old}',NULL),
        ('opened','three','codex','/',0,'{old}','{recent}'),
        ('four','four','claude','/',0,'{recent}',NULL);"
    ))
    .unwrap();
    assert!(preview(&["prune", "-p"]).contains("1 eligible"));
    assert!(preview(&["prune", "--days", "14", "--preview"]).contains("3 eligible"));
    assert!(preview(&["purge"]).contains("No sessions removed"));
    assert!(preview(&["purge", "-p"]).contains("3 eligible"));
    assert!(preview(&["prune", "--missing", "-p"]).contains("0 eligible"));
    let archive = f.home().join(".codex/archived_sessions");
    fs::create_dir_all(&archive).unwrap();
    fs::write(archive.join("rollout-test-three.jsonl"), "partial").unwrap();
    f.rollout("one", Utc::now(), "");
    fs::create_dir_all(f.home().join(".claude/projects")).unwrap();
    let missing = preview(&["prune", "--missing", "-p"]);
    assert!(missing.contains("four ") && missing.contains("1 eligible"));
    for args in [vec!["prune", "--missing"], vec!["prune"], vec!["purge"]] {
        let mut child = f
            .command()
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(b"yes\n").unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(
            out.status.success() && String::from_utf8_lossy(&out.stdout).contains("Removed 1 of 1")
        );
    }
    assert_eq!(preview(&["_complete", "aliases"]), "keep\n");
}

#[test]
fn codex_saves_after_a_long_session_even_with_an_incomplete_tail() {
    let f = Fixture::new();
    f.pre("codex", "100");
    f.edit_pending("100", |entry| {
        entry["started_at"] = json!(Utc::now() - Duration::hours(3))
    });
    f.rollout(
        "long-session",
        Utc::now() - Duration::hours(2),
        "{\"type\":",
    );
    let output = f.post("100");
    assert!(String::from_utf8_lossy(&output.stdout).contains("Ark: saved"));
    assert!(!f.pending("100").exists());
    assert!(String::from_utf8_lossy(&f.run(&["ls"]).stdout).contains("long-session"));
    assert!(f.post("100").stdout.is_empty());
}

#[test]
fn delayed_flush_retries_without_reparsing_unchanged_files() {
    let f = Fixture::new();
    f.pre("codex", "100");
    // A recently modified, older session is not this invocation's session.
    f.rollout("old-session", Utc::now() - Duration::hours(1), "");
    let first = f.post("100");
    assert!(first.stdout.is_empty());
    assert!(String::from_utf8_lossy(&first.stderr).contains("1 changed file(s) parsed"));
    f.edit_pending("100", |entry| entry["next_attempt_at"] = Value::Null);
    let second = f.post("100");
    assert!(String::from_utf8_lossy(&second.stderr).contains("0 changed file(s) parsed"));

    let entries: Value = serde_json::from_slice(&fs::read(f.pending("100")).unwrap()).unwrap();
    let start = chrono::DateTime::parse_from_rfc3339(entries[0]["started_at"].as_str().unwrap())
        .unwrap()
        .with_timezone(&Utc);
    f.rollout("delayed-session", start, "");
    f.edit_pending("100", |entry| entry["next_attempt_at"] = Value::Null);
    let third = f.post("100");
    assert!(String::from_utf8_lossy(&third.stdout).contains("Ark: saved"));
    assert!(String::from_utf8_lossy(&third.stderr).contains("1 changed file(s) parsed"));
    let list = f.run(&["ls"]);
    let list = String::from_utf8_lossy(&list.stdout);
    assert!(list.contains("delayed-session"));
    assert!(!list.contains("old-session"));
}

#[test]
fn does_not_choose_newest_of_multiple_sessions() {
    let f = Fixture::new();
    f.pre("codex", "100");
    f.rollout("session-one", Utc::now(), "");
    f.rollout("session-two", Utc::now(), "");
    let output = f.post("100");
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("multiple codex sessions"));
    assert!(!f.pending("100").exists());
    assert!(!f.home().join(".ark/ark.db").exists());
}

#[test]
fn incomplete_metadata_is_reparsed_only_when_the_file_changes() {
    let f = Fixture::new();
    f.pre("codex", "100");
    let created = Utc::now();
    let path = f.rollout("partial-session", created, "");
    fs::write(&path, "{\"type\":\"session_meta\",\"payload\":").unwrap();
    assert!(f.post("100").stdout.is_empty());
    f.edit_pending("100", |entry| entry["next_attempt_at"] = Value::Null);
    assert!(String::from_utf8_lossy(&f.post("100").stderr).contains("0 changed file(s) parsed"));
    f.rollout("partial-session", created, "");
    f.edit_pending("100", |entry| entry["next_attempt_at"] = Value::Null);
    assert!(String::from_utf8_lossy(&f.post("100").stdout).contains("Ark: saved"));
}

#[test]
fn old_history_is_not_opened_and_retry_backoff_does_not_scan() {
    let f = Fixture::new();
    f.pre("codex", "100");
    let ancient = f.rollout("ancient", Utc::now() - Duration::days(60), "");
    // Invalid but recently modified: the old date directory must not be scanned.
    fs::write(ancient, "invalid JSON\n").unwrap();
    let output = f.post("100");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("0 changed file(s) parsed, 0 error(s)")
    );
    f.edit_pending("100", |entry| {
        entry["next_attempt_at"] = json!(Utc::now() + Duration::minutes(1))
    });
    assert!(f.post("100").stderr.is_empty());
}

#[test]
fn turning_auto_off_clears_pending_without_saving() {
    let f = Fixture::new();
    f.pre("codex", "100");
    f.rollout("ignored", Utc::now(), "");
    fs::write(f.home().join(".ark/config.toml"), "auto_mode = false\n").unwrap();
    assert!(f.post("100").stdout.is_empty());
    assert!(!f.pending("100").exists());
    assert!(!f.home().join(".ark/ark.db").exists());
    f.pre("codex", "100");
    assert!(!f.pending("100").exists());
}

#[test]
fn overlapping_hooked_terminals_do_not_claim_each_others_session() {
    let f = Fixture::new();
    f.pre("codex", "100");
    f.pre("codex", "200");
    f.rollout("other-terminal", Utc::now(), "");
    for pid in ["100", "200"] {
        let output = f.post(pid);
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8_lossy(&output.stderr).contains("overlapping codex commands"));
    }
    assert!(!f.home().join(".ark/ark.db").exists());
}

#[test]
fn claude_uses_project_directory_and_ignores_other_projects_and_subagents() {
    let f = Fixture::new();
    f.pre("claude", "100");
    let encoded: String = f
        .home()
        .to_str()
        .unwrap()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let project = f.home().join(".claude/projects").join(encoded);
    fs::create_dir_all(project.join("parent/subagents")).unwrap();
    fs::write(
        project.join("parent/subagents/child.jsonl"),
        "invalid JSON\n",
    )
    .unwrap();
    let unrelated = f.home().join(".claude/projects/unrelated");
    fs::create_dir_all(&unrelated).unwrap();
    fs::write(unrelated.join("bad.jsonl"), "invalid JSON\n").unwrap();
    let record = json!({"type": "user", "sessionId": "claude-session", "cwd": f.home(), "timestamp": Utc::now(), "message": {"role": "user", "content": "Implement reliable autosave"}});
    fs::write(project.join("claude-session.jsonl"), format!("{record}\n")).unwrap();
    let output = f.post("100");
    assert!(
        String::from_utf8_lossy(&output.stdout)
            .contains("Ark: saved `implement-reliable` (claude)")
    );
    assert!(String::from_utf8_lossy(&output.stderr).contains("1 changed file(s) parsed"));
}

#[test]
fn retry_window_excludes_sessions_created_after_command_exit() {
    let f = Fixture::new();
    f.pre("codex", "100");
    f.post("100");
    f.rollout("later-terminal", Utc::now() + Duration::seconds(1), "");
    f.edit_pending("100", |entry| entry["next_attempt_at"] = Value::Null);
    let output = f.post("100");
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("0 candidate(s)"));
    assert!(f.pending("100").exists());
}

#[test]
fn reserved_aliases_are_safe_for_new_and_existing_sessions() -> anyhow::Result<()> {
    let f = Fixture::new();
    f.run(&["ls"]);
    let db = rusqlite::Connection::open(f.home().join(".ark/ark.db"))?;
    db.execute_batch(
        "INSERT INTO sessions(id,session_id,provider,cwd,created_at)
        VALUES ('purge','legacy-id','codex','/','2026-01-01'),
               ('purge-session','taken','codex','/','2026-01-01')",
    )?;
    assert_eq!(f.run(&["_complete", "session-ids"]).stdout, b"legacy-id\n");
    assert_eq!(f.run(&["_complete", "aliases"]).stdout, b"purge-session\n");
    let rejected = f
        .command()
        .args(["update", "legacy-id", "--alias", "LS!"])
        .output()?;
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("reserved Ark command"));
    f.run(&["update", "legacy-id", "--alias", "recovered"]);
    f.pre("codex", "100");
    f.rollout(
        "new-session",
        Utc::now(),
        r#"{"type":"event_msg","payload":{"type":"user_message","message":"Purge!"}}"#,
    );
    let saved = f.post("100");
    assert!(String::from_utf8_lossy(&saved.stdout).contains("purge-session-2"));
    Ok(())
}

#[test]
fn completion_endpoint_lists_saved_ark_keys() {
    let f = Fixture::new();
    f.pre("codex", "100");
    f.rollout("completion-session", Utc::now(), "");
    f.post("100");
    let output = f.run(&["_complete", "aliases"]);
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "codex-session-completi\n"
    );
}

#[test]
fn auto_toggles_without_changing_mode_and_on_defaults_to_prompt() -> anyhow::Result<()> {
    let f = Fixture::new();
    assert!(String::from_utf8_lossy(&f.run(&["auto"]).stdout).contains("off"));
    assert!(fs::read_to_string(f.home().join(".ark/config.toml"))?.contains("auto_silent = true"));

    assert!(String::from_utf8_lossy(&f.run(&["auto"]).stdout).contains("on (silent)"));
    assert!(
        String::from_utf8_lossy(&f.run(&["auto", "on"]).stdout).contains("prompting for aliases")
    );
    assert!(fs::read_to_string(f.home().join(".ark/config.toml"))?.contains("auto_silent = false"));
    assert!(
        String::from_utf8_lossy(&f.run(&["auto", "on", "--silent"]).stdout).contains("on (silent)")
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn zsh_does_not_spawn_ark_without_pending_and_filters_headless_commands() {
    use std::os::unix::fs::PermissionsExt;
    if Command::new("zsh").arg("--version").output().is_err() {
        return;
    }
    let f = Fixture::new();
    let script = f.run(&["init", "zsh"]);
    let hooks = f.home().join("hooks.zsh");
    fs::write(&hooks, script.stdout).unwrap();
    let bin = f.home().join("bin");
    fs::create_dir_all(&bin).unwrap();
    let mock = bin.join("ark");
    fs::write(
        &mock,
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$HOME/calls\"\n",
    )
    .unwrap();
    fs::set_permissions(&mock, fs::Permissions::from_mode(0o755)).unwrap();
    let output = Command::new("zsh")
        .args([
            "-f",
            "-i",
            "-c",
            r#"
        source "$HOME/hooks.zsh"
        ark_precmd
        ark_preexec 'echo codex'
        ark_preexec 'codex exec "task"'
        ark_preexec 'claude -p "task"'
        ark_preexec 'agy conversations list'
        ark_preexec 'agy --prompt "task"'
        ark_preexec 'agy -r saved'
        [[ ! -f "$HOME/calls" ]] || exit 1
        ark_preexec 'agy'
        ark_preexec 'codex .'
        mkdir -p "$HOME/.ark/pending"
        print '[]' > "$HOME/.ark/pending/$$.json"
        ark_precmd
        ark_precmd
    "#,
        ])
        .env("HOME", f.home())
        .env("ZDOTDIR", f.home())
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .current_dir(f.home())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let calls = fs::read_to_string(f.home().join("calls")).unwrap();
    let lines: Vec<_> = calls.lines().collect();
    assert_eq!(lines.len(), 3, "{calls}");
    assert!(lines[0].starts_with("_hook pre --provider agy --cwd "));
    assert!(lines[1].starts_with("_hook pre --provider codex --cwd "));
    assert!(lines[2].starts_with("_hook post --pid "));
}

#[cfg(unix)]
#[test]
fn antigravity_local_session_lifecycle() -> anyhow::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new();
    let id = "550e8400-e29b-41d4-a716-446655440000";
    let root = f.home().join(".gemini/antigravity-cli");
    let logs = root.join("brain").join(id).join(".system_generated/logs");
    fs::create_dir_all(&logs)?;
    fs::create_dir_all(root.join("conversations"))?;
    let db = rusqlite::Connection::open(root.join("conversation_summaries.db"))?;
    db.execute_batch("CREATE TABLE conversation_summaries(conversation_id TEXT PRIMARY KEY, workspace_uris TEXT, title TEXT, preview TEXT, last_modified_time TEXT, non_top_level INTEGER DEFAULT 0)")?;
    let bin = f.home().join("bin");
    fs::create_dir(&bin)?;
    for name in ["agy", "claude"] {
        let mock = bin.join(name);
        fs::write(
            &mock,
            "#!/bin/sh\nprintf '%s\\n' \"$PWD\" \"$@\" > \"$HOME/launch\"\n",
        )?;
        fs::set_permissions(mock, fs::Permissions::from_mode(0o755))?;
    }
    let run = |args: &[&str]| {
        let out = f.command().env("PATH", &bin).args(args).output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    f.pre("agy", "100");
    fs::write(root.join(format!("conversations/{id}.db")), "")?;
    let now = Utc::now();
    let uri = format!("file://{}", f.home().display()).replace(' ', "%20");
    db.execute(
        "INSERT INTO conversation_summaries VALUES (?1,?2,'Blue Lantern','Preview',?3,0)",
        rusqlite::params![
            id,
            json!([uri]).to_string(),
            now.format("%Y-%m-%d %H:%M:%S%.6f%:z").to_string()
        ],
    )?;
    let user = json!({"type":"USER_INPUT","source":"USER_EXPLICIT","created_at":now,"step_index":0,"content":"<USER_REQUEST>Build the gateway</USER_REQUEST><ADDITIONAL_METADATA>PRIVATE</ADDITIONAL_METADATA>"});
    #[cfg(target_os = "macos")]
    let user = {
        let mut user = user;
        user["created_at"] = json!(now.to_rfc3339_opts(chrono::SecondsFormat::Secs, true));
        user
    };
    let tool = json!({"type":"GENERIC","source":"MODEL","content":"PRIVATE"});
    fs::write(logs.join("transcript.jsonl"), format!("{user}\n{tool}\n"))?;
    assert!(String::from_utf8(f.post("100").stdout)?.contains("blue-lantern` (gemini)"));
    run(&["rm", "blue-lantern"]);
    f.pre("agy", "101");
    let mut resumed = user.clone();
    resumed["created_at"] = json!(now - Duration::days(1));
    fs::write(
        logs.join("transcript.jsonl"),
        format!("{resumed}\n{tool}\n"),
    )?;
    assert!(f.post("101").stdout.is_empty());
    assert!(run(&["_complete", "aliases"]).is_empty());
    run(&["add", id, "demo"]);
    assert!(run(&["ls"]).contains("Blue Lantern"));
    assert!(run(&["ls"]).contains("gemini"));
    run(&["demo"]);
    let launch = || fs::read_to_string(f.home().join("launch")).unwrap();
    assert!(launch().ends_with(&format!("--conversation\n{id}\n")));
    assert!(run(&["prune", "--missing", "-p"]).contains("0 eligible"));
    run(&["fwd", "demo", "claude"]);
    assert!(launch().contains("Build the gateway") && !launch().contains("PRIVATE"));
    run(&["fwd", "demo", "gemini"]);
    assert!(launch().contains("--prompt-interactive\nYou are taking over"));
    Ok(())
}
