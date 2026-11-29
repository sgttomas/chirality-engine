//! Workflows: folders holding a `WORKFLOW.md`, found in the configured roots
//! and in a project's own `.chirality/workflows`.
//!
//! A picked workflow is read here and sent with the message, so the agent has
//! it in that conversation (see `mapping::message_input`).

use std::path::{Path, PathBuf};

use crate::api::*;
use crate::mapping::PickedWorkflow;

const FILE: &str = "WORKFLOW.md";
pub(crate) const PROJECT_FOLDER: &str = ".chirality/workflows";
pub(crate) const PROJECT_SOURCE: &str = "project";

/// The workflows in `roots` and then the project's own, each sorted by name.
pub(crate) fn list(roots: &[PathBuf], project: &Path) -> Vec<Workflow> {
    let mut all = Vec::new();
    for root in roots {
        all.extend(in_root(root, &root.display().to_string()));
    }
    all.extend(in_root(&project.join(PROJECT_FOLDER), PROJECT_SOURCE));
    all
}

/// Reads a workflow picked by id, if it is one of those available.
pub(crate) fn pick(id: &WorkflowId, roots: &[PathBuf], project: &Path) -> Result<PickedWorkflow> {
    let workflow = list(roots, project).into_iter().find(|w| &w.id == id).ok_or_else(|| EngineError::NotFound { what: format!("workflow {}", id.0) })?;
    let text = std::fs::read_to_string(&workflow.path).map_err(|e| EngineError::Invalid { message: format!("{}: {e}", workflow.path.display()) })?;
    Ok(PickedWorkflow { id: workflow.id, name: workflow.name, body: text })
}

fn in_root(root: &Path, source: &str) -> Vec<Workflow> {
    let Ok(entries) = std::fs::read_dir(root) else { return Vec::new() };
    let mut found: Vec<Workflow> = entries
        .filter_map(|entry| {
            let folder = entry.ok()?.path();
            let path = folder.join(FILE);
            let text = std::fs::read_to_string(&path).ok()?;
            let (name, summary) = front_matter(&text);
            let folder_name = folder.file_name()?.to_string_lossy().into_owned();
            Some(Workflow {
                id: WorkflowId(path.display().to_string()),
                name: name.unwrap_or(folder_name),
                summary: summary.unwrap_or_default(),
                source: source.to_string(),
                path,
            })
        })
        .collect();
    found.sort_by(|a, b| a.name.cmp(&b.name));
    found
}

/// `name` and `description` from a `---` front matter block of single-line
/// `key: value` entries.
fn front_matter(text: &str) -> (Option<String>, Option<String>) {
    let mut lines = text.lines();
    if lines.next().map(str::trim) != Some("---") {
        return (None, first_heading(text));
    }
    let (mut name, mut description) = (None, None);
    for line in lines {
        if line.trim() == "---" {
            break;
        }
        let Some((key, value)) = line.split_once(':') else { continue };
        let value = value.trim().trim_matches('"').to_string();
        match key {
            "name" if !value.is_empty() => name = Some(value),
            "description" if !value.is_empty() => description = Some(value),
            _ => {}
        }
    }
    (name, description)
}

fn first_heading(text: &str) -> Option<String> {
    text.lines().find_map(|l| l.strip_prefix("# ")).map(|h| h.trim().to_string())
}

impl crate::session::Inner {
    pub(crate) fn workflows(&self, project: &ProjectId) -> Result<Vec<Workflow>> {
        let project = self.project(project)?;
        Ok(crate::workflows::list(&self.config.workflow_roots, &project.path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_library_and_a_projects_own_workflows_are_listed() {
        let temp = TempDir(std::env::temp_dir().join(format!("chirality-workflows-{}", std::process::id())));
        let _ = std::fs::remove_dir_all(&temp.0);

        let project = temp.0.join("project");
        let own = project.join(PROJECT_FOLDER).join("estimate");
        std::fs::create_dir_all(&own).unwrap();
        let own_body = "# Estimate\nSteps.\n";
        std::fs::write(own.join(FILE), own_body).unwrap();

        let fixture_library = temp.0.join("library");
        let sample = fixture_library.join("sample");
        std::fs::create_dir_all(&sample).unwrap();
        let sample_body = "---\nname: sample-review\ndescription: Check a deliverable before handoff.\n---\n# Sample review\nSteps.\n";
        std::fs::write(sample.join(FILE), sample_body).unwrap();

        let unconfigured_root = temp.0.join("unconfigured-library").join("hidden");
        std::fs::create_dir_all(&unconfigured_root).unwrap();
        let outside = unconfigured_root.join(FILE);
        std::fs::write(&outside, "---\nname: hidden-workflow\ndescription: Outside configured roots.\n---\n# Hidden\nDo not serve.\n").unwrap();

        // A Library edition when `CHIRALITY_TEST_LIBRARY` names one.
        let library = crate::testkit::harness::library();
        let mut roots = vec![fixture_library.clone()];
        if let Some(library) = &library {
            roots.push(library.clone());
        }

        let all = list(&roots, &project);

        let local = all.iter().find(|w| w.source == PROJECT_SOURCE).unwrap();
        assert_eq!((local.name.as_str(), local.summary.as_str()), ("estimate", "Estimate"));
        assert_eq!(pick(&local.id, &roots, &project).unwrap().body, own_body);

        let fixture_source = fixture_library.display().to_string();
        let fixture = all.iter().find(|w| w.source == fixture_source).unwrap();
        assert_eq!((fixture.name.as_str(), fixture.summary.as_str()), ("sample-review", "Check a deliverable before handoff."));
        assert_eq!(pick(&fixture.id, &roots, &project).unwrap().body, sample_body);

        if let Some(library) = &library {
            let library_source = library.display().to_string();
            let from_library: Vec<&Workflow> = all.iter().filter(|w| w.source == library_source).collect();
            assert!(!from_library.is_empty());
            for workflow in &from_library {
                assert!(!workflow.name.is_empty());
            }
            let picked = pick(&from_library[0].id, &roots, &project).unwrap();
            assert!(!picked.body.is_empty());
        }

        assert!(pick(&WorkflowId("/etc/passwd".into()), &roots, &project).is_err());
        assert!(pick(&WorkflowId(outside.display().to_string()), &roots, &project).is_err());
        std::fs::remove_dir_all(&temp.0).unwrap();
    }
}
