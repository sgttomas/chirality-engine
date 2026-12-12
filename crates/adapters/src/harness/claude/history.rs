//! Read the known native session under Claude Code's own project directory.
//! The CLI resumes the session. Its JSONL transcript supplies the visible
//! history because stream-json replays only newly sent user messages.
use crate::harness::{invalid, user_message};
use sidechain::{Agent, Kept};
use crate::{Item, ItemBody, ItemId, Result, ToolCallStatus, Turn, TurnId, TurnState};
use serde::Deserialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, BufRead, BufReader};
use std::path::Path;

/// The message each turn's reply ends with, by turn: where a fork through that turn is cut.
pub type Cuts = HashMap<TurnId, String>;

pub(super) fn read(project: &Path, id: &str) -> Result<(Vec<Turn>, Cuts)> {
    let uuid = uuid::Uuid::try_parse(id).map_err(|_| invalid("Invalid Claude Code session ID."))?;
    if !uuid.hyphenated().to_string().eq_ignore_ascii_case(id) {
        return Err(invalid("Invalid Claude Code session ID."));
    }
    let configured = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|p| !p.is_empty());
    let custom_key = configured
        .as_ref()
        .and_then(|_| std::env::var("CLAUDE_CODE_PROJECT_DIR_NAME").ok())
        .filter(|s| valid_key(s));
    let profile = configured
        .map(|dir| project.join(dir))
        .or_else(|| std::env::home_dir().map(|p| p.join(".claude")))
        .ok_or_else(|| invalid("Cannot locate the Claude Code profile."))?;
    let project_name = project.to_str().ok_or_else(|| invalid("Claude Code needs a UTF-8 project path."))?;
    let project_name = normalized(project_name);
    let key = custom_key.unwrap_or_else(|| project_key(&project_name));
    read_in(&profile, &key, &project_name, id)
}

/// The session `id` Claude Code keeps under `profile` for the project `key`,
/// with its subagents' own files beside it; a fork keeps none of its own of
/// those it holds from its source, so theirs are found beside another session's.
fn read_in(profile: &Path, key: &str, project_name: &str, id: &str) -> Result<(Vec<Turn>, Cuts)> {
    let file = open_in(profile, &["projects", key, &format!("{id}.jsonl")]).map_err(|e| invalid(format!("Cannot read the Claude Code conversation: {e}")))?;
    let folder = ["projects", key, id, "subagents"];
    let open = |name: &str| open_in(profile, &[&folder[..], &[name]].concat());
    let calls = sidechain::calls(list_in(profile, &folder), open);
    let sessions = list_in(profile, &["projects", key]);
    // Elsewhere, only the subagent whose own files say the call started it.
    let elsewhere = |agent: &str, call: &str| {
        sessions.iter().filter(|s| *s != id && !s.contains('.')).find_map(|s| {
            let open = |name: &str| open_in(profile, &["projects", key, s.as_str(), "subagents", name]);
            (sidechain::call_of(agent, open).as_deref() == Some(call)).then(|| sidechain::read(agent, open)).flatten()
        })
    };
    let agent_of = |call: &str| calls.get(call).cloned();
    let read = |agent: &str, call: &str| sidechain::read(agent, open).or_else(|| elsewhere(agent, call));
    project_rows(BufReader::new(file), project_name, id, &Kept { agent_of: &agent_of, read: &read })
}

#[cfg(target_os = "macos")]
fn normalized(path: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    path.nfc().collect()
}
#[cfg(not(target_os = "macos"))]
fn normalized(path: &str) -> String {
    path.to_string()
}

fn valid_key(name: &str) -> bool {
    if name.is_empty() || name.len() > 64 || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return false;
    }
    let lower = name.to_ascii_lowercase();
    !matches!(lower.as_str(), "con" | "prn" | "aux" | "nul")
        && !(lower.len() == 4 && (lower.starts_with("com") || lower.starts_with("lpt")) && lower.as_bytes()[3].is_ascii_digit())
}

/// Claude's project key uses JavaScript UTF-16 code units. Its truncated key
/// includes a base-36 hash of the unsanitized path.
fn project_key(project: &str) -> String {
    let mut key = String::new();
    let mut hash = 0i32;
    let mut units = 0;
    for code in project.encode_utf16() {
        if units < 200 {
            key.push(
                u8::try_from(code)
                    .ok()
                    .filter(u8::is_ascii_alphanumeric)
                    .map(char::from)
                    .unwrap_or('-'),
            );
        }
        units += 1;
        hash = hash.wrapping_mul(31).wrapping_add(i32::from(code));
    }
    if units > 200 {
        let mut value = hash.unsigned_abs();
        let mut suffix = Vec::new();
        loop {
            suffix.push(char::from_digit(value % 36, 36).unwrap());
            value /= 36;
            if value == 0 {
                break;
            }
        }
        key.push('-');
        key.extend(suffix.into_iter().rev());
    }
    key
}

/// The names in the folder at `path` under the profile, none where it cannot be read.
#[cfg(unix)]
fn list_in(profile: &Path, path: &[&str]) -> Vec<String> {
    use rustix::fs::{Dir, Mode, OFlags, open, openat};
    let dir = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
    let opened = open(profile, dir, Mode::empty()).and_then(|base| path.iter().try_fold(base, |at, folder| openat(&at, *folder, dir | OFlags::NOFOLLOW, Mode::empty())));
    let Ok(Ok(entries)) = opened.map(Dir::new) else { return Vec::new() };
    entries.filter_map(|e| e.ok()?.file_name().to_str().ok().map(String::from)).collect()
}
#[cfg(not(unix))]
fn list_in(profile: &Path, path: &[&str]) -> Vec<String> {
    let folder = path.iter().fold(profile.to_path_buf(), |at, part| at.join(part));
    std::fs::read_dir(folder).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok()).collect()
}

/// The file at `path` under the profile, its last part a file and the others folders.
#[cfg(unix)]
fn open_in(profile: &Path, path: &[&str]) -> io::Result<File> {
    use rustix::fs::{Mode, OFlags, open, openat};
    let dir = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
    // The selected profile may itself be a symlink. Open its descendants
    // relative to directory descriptors so replacing a path cannot redirect
    // this read to another file or a pipe.
    let (name, folders) = path.split_last().ok_or_else(|| io::Error::other("No file named."))?;
    let mut at = open(profile, dir, Mode::empty())?;
    for folder in folders {
        at = openat(&at, *folder, dir | OFlags::NOFOLLOW, Mode::empty())?;
    }
    let file = File::from(openat(&at, *name, OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK, Mode::empty())?);
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("The Claude Code transcript is not a regular file."));
    }
    Ok(file)
}
#[cfg(not(unix))]
fn open_in(profile: &Path, path: &[&str]) -> io::Result<File> {
    let base = profile.canonicalize()?;
    let path = path.iter().fold(base, |at, part| at.join(part));
    if path.canonicalize()? != path || !path.metadata()?.is_file() {
        return Err(io::Error::other("The Claude Code transcript is outside its project directory."));
    }
    File::open(path)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    #[serde(rename = "type")]
    kind: String,
    uuid: Option<String>,
    parent_uuid: Option<String>,
    session_id: Option<String>,
    cwd: Option<String>,
    #[serde(default)]
    is_sidechain: bool,
    team_name: Option<String>,
    #[serde(default)]
    is_meta: bool,
    #[serde(default)]
    is_api_error_message: bool,
    #[serde(default)]
    is_aborted_mid_stream: bool,
    row_source: Option<String>,
    subtype: Option<String>,
    /// A tool's result as Claude Code itself keeps it, beside its text.
    #[serde(default)]
    tool_use_result: Value,
    /// What a message the person did not send came from (`task-notification`).
    #[serde(default)]
    origin: Value,
    /// What Claude Code attached to the conversation: a notification it took into a turn already running.
    #[serde(default)]
    attachment: Value,
    compact_metadata: Option<Compact>,
    message: Option<Message>,
}
#[derive(Deserialize)]
struct Message {
    id: Option<String>,
    model: Option<String>,
    stop_reason: Option<String>,
    #[serde(default)]
    content: Value,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Compact {
    preserved_messages: Option<Preserved>,
    preserved_segment: Option<Segment>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Preserved {
    anchor_uuid: String,
    uuids: Vec<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Segment {
    anchor_uuid: String,
    head_uuid: String,
    tail_uuid: String,
}

/// The conversation's turns, each subagent's read by `subagent` from its id.
fn project_rows(mut reader: impl BufRead, project: &str, session: &str, kept: &Kept) -> Result<(Vec<Turn>, Cuts)> {
    let mut rows = Vec::new();
    let mut positions = HashMap::new();
    let mut initial_project_seen = false;
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        if reader.read_until(b'\n', &mut bytes).map_err(invalid)? == 0 {
            break;
        }
        let Ok(row) = serde_json::from_slice::<Row>(&bytes) else { continue };
        let Some(id) = &row.uuid else { continue };
        if row.is_sidechain
            || row.team_name.is_some()
            || !matches!(row.kind.as_str(), "user" | "assistant" | "system" | "attachment" | "progress")
        {
            continue;
        }
        if row.session_id.as_deref() != Some(session) {
            return Err(invalid("Claude Code history belongs to another session."));
        }
        // Bash can change cwd for subsequent Claude messages, including later
        // turns. The launch project belongs to the original user row.
        if !initial_project_seen && row.kind == "user" && !row.is_meta {
            if !row.cwd.as_deref().is_some_and(|cwd| normalized(cwd) == project) {
                return Err(invalid("Claude Code history belongs to another project."));
            }
            initial_project_seen = true;
        }
        positions.insert(id.clone(), rows.len());
        rows.push(row);
    }

    if !initial_project_seen {
        return Err(invalid("Claude Code has no saved user conversation in this project."));
    }

    let parents = relink(&rows, &positions);
    let main = active_branch(&rows, &parents)?;
    let mut projection = visible_turns(&rows, main);
    sidechain::place(&mut projection.turns, std::mem::take(&mut projection.agents), kept);
    Ok((projection.turns, projection.cuts))
}

fn relink(rows: &[Row], positions: &HashMap<String, usize>) -> Vec<Option<usize>> {
    // Compaction preserves selected rows by linking them back under an
    // anchor. Both row-list and older contiguous-segment metadata occur.
    let mut parents: Vec<_> = rows
        .iter()
        .map(|r| r.parent_uuid.as_ref().and_then(|p| positions.get(p)).copied())
        .collect();
    for row in rows {
        if row.subtype.as_deref() != Some("compact_boundary") {
            continue;
        }
        let Some(compact) = &row.compact_metadata else {
            continue;
        };
        if let Some(p) = &compact.preserved_messages {
            if let Some(&anchor) = positions.get(&p.anchor_uuid)
                && let Some(kept) = p.uuids.iter().map(|id| positions.get(id).copied()).collect::<Option<Vec<_>>>()
                && !kept.is_empty()
            {
                let children: Vec<_> = parents
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| **p == Some(anchor))
                    .map(|(n, _)| n)
                    .collect();
                let mut parent = anchor;
                for &n in &kept {
                    parents[n] = Some(parent);
                    parent = n;
                }
                for n in children {
                    if !kept.contains(&n) {
                        parents[n] = Some(parent);
                    }
                }
            }
        } else if let Some(p) = &compact.preserved_segment
            && let (Some(&anchor), Some(&head), Some(&tail)) = (
                positions.get(&p.anchor_uuid),
                positions.get(&p.head_uuid),
                positions.get(&p.tail_uuid),
            )
        {
            for (n, parent) in parents.iter_mut().enumerate() {
                if *parent == Some(anchor) && n != head {
                    *parent = Some(tail);
                }
            }
            parents[head] = Some(anchor);
        }
    }
    parents
}

fn active_branch(rows: &[Row], parents: &[Option<usize>]) -> Result<Vec<usize>> {
    // Choose the last mainline leaf with a conversation ancestor. Rows for
    // tools, attachments and internal messages can connect visible messages.
    let used: HashSet<_> = rows
        .iter()
        .enumerate()
        .filter(|(_, r)| r.kind != "progress")
        .filter_map(|(n, _)| parents[n])
        .collect();
    let mut main = Vec::new();
    for leaf in (0..rows.len()).rev().filter(|n| !used.contains(n) && rows[*n].kind != "progress") {
        let mut seen = HashSet::new();
        let mut next = Some(leaf);
        while let Some(n) = next {
            if !seen.insert(n) {
                return Err(invalid("Claude Code history contains a cycle."));
            }
            main.push(n);
            next = parents[n];
        }
        if main.iter().any(|&n| matches!(rows[n].kind.as_str(), "user" | "assistant")) {
            break;
        }
        main.clear();
    }
    main.reverse();
    Ok(main)
}

fn visible_turns(rows: &[Row], main: Vec<usize>) -> Projection {
    let main_ids: HashSet<_> = main.iter().copied().collect();

    // Parallel tools can produce siblings, not ancestors. Include other
    // blocks of this same assistant message and their distinct tool results.
    let mut sibling_blocks: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut tool_ids = HashSet::new();
    let anchors: HashMap<_, _> = main
        .iter()
        .filter(|&&n| rows[n].kind == "assistant")
        .filter_map(|&n| Some((rows[n].message.as_ref()?.id.as_deref()?, n)))
        .collect();
    for (n, row) in rows.iter().enumerate().filter(|(_, r)| r.kind == "assistant") {
        let Some(message) = &row.message else { continue };
        let Some(&anchor) = message.id.as_deref().and_then(|id| anchors.get(id)) else {
            continue;
        };
        if !main_ids.contains(&n) {
            sibling_blocks.entry(anchor).or_default().push(n);
        }
        if let Some(blocks) = message.content.as_array() {
            tool_ids.extend(blocks.iter().filter(|b| b["type"] == "tool_use").filter_map(|b| b["id"].as_str()));
        }
    }
    let mut projection = Projection::default();
    for n in main {
        projection.row(&rows[n], true);
        if let Some(siblings) = sibling_blocks.remove(&n) {
            for sibling in siblings {
                projection.row(&rows[sibling], false);
            }
        }
    }
    for (n, row) in rows.iter().enumerate().filter(|(_, r)| r.kind == "user") {
        if !main_ids.contains(&n) && !row.is_meta {
            projection.finish_results(row, &tool_ids);
        }
    }
    // A subagent that ended while its parent's turn ran is told in that turn, as a command Claude Code queued, on the branch resumed.
    for (_, row) in rows.iter().enumerate().filter(|(n, r)| main_ids.contains(n) && r.attachment["type"] == "queued_command") {
        sidechain::notified(&mut projection.agents, row.attachment["prompt"].as_str().unwrap_or_default());
    }
    projection
}

#[derive(Default)]
struct Projection {
    turns: Vec<Turn>,
    tool_items: HashMap<String, (usize, usize)>,
    cuts: Cuts,
    /// The calls that started subagents.
    agents: HashMap<String, Agent>,
    /// The turn's reply has ended: a notification after it begins a turn of Claude Code's own.
    ended: bool,
}

impl Projection {
    fn finish_results(&mut self, row: &Row, allowed: &HashSet<&str>) {
        let Some(blocks) = row.message.as_ref().and_then(|m| m.content.as_array()) else {
            return;
        };
        for b in blocks.iter().filter(|b| b["type"] == "tool_result") {
            if let Some(agent) = b["tool_use_id"].as_str().filter(|id| allowed.contains(id)).and_then(|id| self.agents.get_mut(id)) {
                agent.resulted(b, &row.tool_use_result);
            }
            if let Some(id) = b["tool_use_id"].as_str().filter(|id| allowed.contains(id))
                && let Some((t, i)) = self.tool_items.remove(id)
            {
                super::projection::finish_tool(&mut self.turns[t].items[i], b);
            }
        }
    }
    /// Projects `row`; one on the `main` branch, as Claude Code resumes it, may end its turn's reply.
    fn row(&mut self, row: &Row, main: bool) {
        let Some(m) = &row.message else {
            return;
        };
        if row.is_meta {
            return;
        }
        let id = row.uuid.as_deref().expect("retained transcript row has an ID");
        if row.kind == "user" && row.origin["kind"] == "task-notification" {
            sidechain::notified(&mut self.agents, &text(&m.content));
            if std::mem::take(&mut self.ended) {
                self.turns.push(Turn { id: TurnId(id.into()), state: TurnState::Completed, items: Vec::new() });
            }
            return;
        }
        if row.kind == "user" {
            if let Some(blocks) = m.content.as_array() {
                let ids = blocks.iter().filter_map(|b| b["tool_use_id"].as_str()).collect();
                self.finish_results(row, &ids);
            }
            let body = text(&m.content);
            if body.is_empty() {
                return;
            }
            if row.row_source.as_deref() == Some("harness")
                && matches!(
                    body.as_str(),
                    "[Request interrupted by user]" | "[Request interrupted by user for tool use]"
                )
            {
                if let Some(turn) = self.turns.last_mut() {
                    turn.state = TurnState::Interrupted;
                }
                return;
            }
            self.turns.push(Turn {
                id: TurnId(id.into()),
                state: TurnState::Completed,
                items: vec![Item {
                    id: ItemId(id.into()),
                    done: true,
                    body: user_message(&body),
                }],
            });
            // Its reply has not begun: a notification before it is told in it.
            self.ended = false;
        } else if row.kind == "assistant" {
            let Some(turn) = self.turns.last_mut() else {
                return;
            };
            let blocks = m.content.as_array().map(Vec::as_slice).unwrap_or_default();
            if row.is_api_error_message {
                turn.state = TurnState::Failed { message: text(&m.content) };
            } else if m.model.as_deref() == Some("<synthetic>") {
                return;
            }
            if main {
                self.cuts.insert(turn.id.clone(), id.to_owned());
                self.ended = m.stop_reason.as_deref() == Some("end_turn");
            }
            if row.is_aborted_mid_stream {
                turn.state = TurnState::Interrupted;
            }
            let turn_index = self.turns.len() - 1;
            let turn = &mut self.turns[turn_index];
            for (n, b) in blocks.iter().enumerate() {
                let item = match b["type"].as_str() {
                    Some("text") => ItemBody::AgentMessage {
                        text: b["text"].as_str().unwrap_or_default().into(),
                        phase: None,
                    },
                    Some("thinking") => ItemBody::Reasoning {
                        summary: b["thinking"].as_str().unwrap_or_default().into(),
                    },
                    Some("tool_use") => {
                        if let Some(mut item) = super::projection::tool_item(b) {
                            let tool_id = b["id"].as_str().unwrap();
                            if super::subagents::AGENT_TOOLS.contains(&b["name"].as_str().unwrap_or_default()) {
                                self.agents.insert(tool_id.to_owned(), Agent::new(b, (turn_index, turn.items.len())));
                            }
                            self.tool_items.insert(tool_id.to_owned(), (turn_index, turn.items.len()));
                            // A historical tool with no recorded result ended with the old process.
                            if let ItemBody::ToolCall { status, .. } = &mut item.body {
                                *status = ToolCallStatus::Failed;
                            }
                            item.done = true;
                            turn.items.push(item);
                        }
                        continue;
                    }
                    _ => continue,
                };
                turn.items.push(Item {
                    id: ItemId(format!("{id}-{n}")),
                    done: true,
                    body: item,
                });
            }
        }
    }
}

fn text(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter(|p| p["type"] == "text")
            .filter_map(|p| p["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

mod sidechain;

#[cfg(test)]
mod tests;
