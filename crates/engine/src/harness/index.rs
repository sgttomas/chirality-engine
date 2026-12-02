//! Only the routing information and display metadata survive the process. Conversation
//! history is loaded from the supplier every time a session is reopened.
use super::invalid;
use crate::api::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Record {
    pub harness: Harness,
    pub native: String,
    pub project: ProjectId,
    pub title: Option<String>,
    pub updated_at: i64,
    pub settings: HarnessSettings,
}

impl Record {
    pub fn summary(&self, id: ThreadId) -> ThreadSummary {
        ThreadSummary {
            harness: Some(self.harness),
            harness_settings: Some(self.settings.clone()),
            id,
            project: self.project.clone(),
            title: self.title.clone(),
            status: ThreadStatus::Idle,
            unread: false,
            forked_from: None,
            subagent: None,
            assigned_by: None,
            updated_at: self.updated_at,
            settings: None,
        }
    }
}

pub(super) struct Index {
    path: PathBuf,
    records: Mutex<BTreeMap<ThreadId, Record>>,
}

impl Index {
    pub fn new(dir: &Path) -> Result<Self> {
        let path = dir.join("harness-threads.json");
        let records = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| invalid(format!("Cannot read harness thread index: {e}")))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Err(e) => return Err(invalid(format!("Cannot read harness thread index: {e}"))),
        };
        Ok(Self {
            path,
            records: Mutex::new(records),
        })
    }

    pub fn get(&self, id: &ThreadId) -> Option<Record> {
        self.records.lock().unwrap().get(id).cloned()
    }

    pub fn summaries(&self, project: &ProjectId) -> Vec<ThreadSummary> {
        self.records
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, r)| &r.project == project)
            .map(|(id, r)| r.summary(id.clone()))
            .collect()
    }

    pub fn put(&self, id: &ThreadId, record: Record) -> Result<()> {
        let mut records = self.records.lock().unwrap();
        let mut updated = records.clone();
        updated.insert(id.clone(), record);
        let bytes = serde_json::to_vec(&updated).map_err(invalid)?;
        std::fs::create_dir_all(self.path.parent().unwrap()).map_err(invalid)?;
        let temp = self.path.with_extension("tmp");
        std::fs::write(&temp, bytes)
            .and_then(|_| std::fs::rename(temp, &self.path))
            .map_err(invalid)?;
        *records = updated;
        Ok(())
    }
}
