use super::{
    DiscoveredSession, HandoffContext, Provider, SessionIdHint, discovery, is_non_task_prompt,
};
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Utc};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde_json::Value;
use std::{
    collections::{HashSet, VecDeque},
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::Command,
};

pub struct Agy;

fn root() -> Result<PathBuf> {
    Ok(dirs::home_dir()
        .context("no home directory")?
        .join(".gemini/antigravity-cli"))
}

fn valid_id(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}

fn transcript(id: &str) -> Result<PathBuf> {
    ensure!(valid_id(id), "invalid Antigravity conversation ID");
    Ok(root()?
        .join("brain")
        .join(id)
        .join(".system_generated/logs/transcript.jsonl"))
}

fn summaries() -> Result<Connection> {
    let path = root()?.join("conversation_summaries.db");
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY;
    // Avoid recreating SQLite sidecar files for a closed WAL database. Never
    // use immutable mode when a writer's WAL may contain newer conversations.
    let wal = path.with_extension("db-wal");
    let db = if wal.try_exists()? {
        Connection::open_with_flags(&path, flags)
    } else {
        let escaped = path
            .to_str()
            .context("invalid Antigravity path")?
            .replace('%', "%25")
            .replace('?', "%3F")
            .replace('#', "%23");
        Connection::open_with_flags(
            format!("file:{escaped}?immutable=1"),
            flags | OpenFlags::SQLITE_OPEN_URI,
        )
    }
    .context("could not read Antigravity conversation summaries")?;
    db.busy_timeout(std::time::Duration::from_millis(100))?;
    Ok(db)
}

fn workspace(json: &str) -> Result<PathBuf> {
    let uris: Vec<String> = serde_json::from_str(json)?;
    let [uri] = uris.as_slice() else {
        anyhow::bail!("expected one local Antigravity workspace")
    };
    let path = uri
        .strip_prefix("file://")
        .filter(|s| s.starts_with('/'))
        .context("expected a local file URI")?;
    let mut bytes = path.bytes();
    let mut decoded = Vec::new();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let mut digit = || {
                bytes
                    .next()
                    .and_then(|b| (b as char).to_digit(16))
                    .context("bad workspace URI escape")
            };
            decoded.push((digit()? * 16 + digit()?) as u8);
        } else {
            decoded.push(b);
        }
    }
    Ok(PathBuf::from(String::from_utf8(decoded)?))
}

fn request(record: &Value) -> Option<&str> {
    if record["type"] != "USER_INPUT" || record["source"] != "USER_EXPLICIT" {
        return None;
    }
    let text = record["content"].as_str()?;
    let (_, body) = text.split_once("<USER_REQUEST>")?;
    let (body, _) = body.split_once("</USER_REQUEST>")?;
    let body = body.trim();
    (!is_non_task_prompt(body)).then_some(body)
}

impl Provider for Agy {
    fn name(&self) -> &'static str {
        "agy"
    }
    fn is_available(&self) -> bool {
        super::binary_on_path(self.name())
    }
    fn id_hint_priority(&self, hint: SessionIdHint) -> u8 {
        if hint == SessionIdHint::UuidV4 { 0 } else { 2 }
    }

    fn find_session_by_id(&self, id: &str) -> Result<Option<DiscoveredSession>> {
        if !valid_id(id) {
            return Ok(None);
        }
        let file = root()?.join("conversations").join(format!("{id}.db"));
        if !file.try_exists()? {
            return Ok(None);
        }
        let row = summaries()?.query_row(
            "SELECT workspace_uris, title, preview, last_modified_time FROM conversation_summaries WHERE conversation_id=?1",
            [id], |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?))
        ).optional()?;
        let Some((uris, title, preview, modified)) = row else {
            return Ok(None);
        };
        Ok(Some(DiscoveredSession {
            provider: self.name(),
            session_id: id.to_owned(),
            cwd: workspace(&uris)?,
            modified_at: DateTime::parse_from_str(&modified, "%Y-%m-%d %H:%M:%S%.f%:z")
                .map(|d| d.with_timezone(&Utc))
                .or_else(|_| modified.parse::<DateTime<Utc>>())
                .or_else(|_| {
                    chrono::NaiveDateTime::parse_from_str(&modified, "%Y-%m-%d %H:%M:%S%.f")
                        .map(|d| d.and_utc())
                })?,
            preview: [title, preview]
                .into_iter()
                .find(|s| !is_non_task_prompt(s) && s != "(untitled)"),
        }))
    }

    fn auto_session_files(
        &self,
        cwd: &Path,
        start: DateTime<Utc>,
        _end: DateTime<Utc>,
    ) -> Result<Vec<PathBuf>> {
        let db = summaries()?;
        let mut query = db.prepare(
            "SELECT conversation_id, workspace_uris FROM conversation_summaries
            WHERE non_top_level=0 AND julianday(last_modified_time) >= julianday(?1)",
        )?;
        let mut rows = query.query([(start - chrono::Duration::seconds(1)).to_rfc3339()])?;
        let mut files = Vec::new();
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            if valid_id(&id)
                && let Ok(dir) = workspace(&row.get::<_, String>(1)?)
                && discovery::same_directory(cwd, &dir)
            {
                files.push(transcript(&id)?);
            }
        }
        Ok(files)
    }

    fn read_auto_session(&self, path: &Path) -> Result<Option<discovery::AutoSession>> {
        let id = path
            .ancestors()
            .nth(3)
            .and_then(Path::file_name)
            .and_then(|s| s.to_str())
            .context("invalid Antigravity transcript path")?;
        let Some(session) = self.find_session_by_id(id)? else {
            return Ok(None);
        };
        let records = discovery::records(path)?;
        let Some(first) = records.first().filter(|r| r["step_index"] == 0) else {
            return Ok(None);
        };
        let mut created_at = first["created_at"]
            .as_str()
            .context("missing Antigravity timestamp")?
            .parse::<DateTime<Utc>>()?;
        // The transcript can be flushed after exit. Prefer the conversation's
        // creation time when the first step only has whole-second precision.
        let conversation = root()?.join("conversations").join(format!("{id}.db"));
        if let Ok(birth) = fs::metadata(conversation)?.created() {
            let birth: DateTime<Utc> = birth.into();
            if birth.timestamp() == created_at.timestamp()
                && created_at.timestamp_subsec_nanos() == 0
            {
                created_at = birth;
            }
        }
        Ok(Some(discovery::AutoSession {
            session_id: id.to_owned(),
            cwd: session.cwd,
            created_at,
            preview: session
                .preview
                .or_else(|| records.iter().find_map(request).map(str::to_owned)),
        }))
    }

    fn find_recent_session(
        &self,
        cwd: &Path,
        start: DateTime<Utc>,
    ) -> Result<Option<DiscoveredSession>> {
        let mut scan = discovery::scan(self, cwd, start, Utc::now(), &mut Default::default())?;
        Ok(if scan.errors.is_empty() && scan.sessions.len() == 1 {
            scan.sessions.pop()
        } else {
            None
        })
    }

    fn missing_sessions(&self, ids: &mut HashSet<String>) -> Result<()> {
        let directory = root()?.join("conversations");
        let db = summaries()?;
        let mut query =
            db.prepare("SELECT 1 FROM conversation_summaries WHERE conversation_id=?1")?;
        ensure!(
            directory.is_dir(),
            "Antigravity conversation directory unavailable"
        );
        for id in ids.clone() {
            if !valid_id(&id)
                || directory.join(format!("{id}.db")).try_exists()?
                || transcript(&id)?.try_exists()?
                || query.exists([&id])?
            {
                ids.remove(&id);
            }
        }
        Ok(())
    }

    fn extract_handoff(&self, id: &str) -> Result<Option<HandoffContext>> {
        let Some(session) = self.find_session_by_id(id)? else {
            return Ok(None);
        };
        let file = fs::File::open(transcript(id)?).context("Antigravity transcript unavailable")?;
        let mut requests = VecDeque::new();
        for line in BufReader::new(file).lines() {
            let line = line?;
            let Ok(record) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if let Some(body) = request(&record) {
                if requests.len() == 5 {
                    requests.pop_front();
                }
                requests.push_back(body.to_owned());
            }
        }
        ensure!(
            !requests.is_empty(),
            "no explicit user requests found in Antigravity transcript"
        );
        Ok(Some(HandoffContext {
            title: session.preview,
            summary: None,
            recent_user_requests: requests.into(),
        }))
    }

    fn resume_command(&self, id: &str) -> Command {
        let mut cmd = Command::new("agy");
        cmd.args(["--conversation", id]);
        cmd
    }
    fn new_session_command(&self, prompt: &str) -> Command {
        let mut cmd = Command::new("agy");
        cmd.args(["--prompt-interactive", prompt]);
        cmd
    }
}
