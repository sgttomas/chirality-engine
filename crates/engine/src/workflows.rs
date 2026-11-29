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

/// A workflow found in a root, with its `WORKFLOW.md` as read when it was found if it was the one wanted.
struct Found {
    workflow: Workflow,
    text: Option<String>,
}

/// The workflows in `roots` and then the project's own, each sorted by name.
pub(crate) fn list(roots: &[PathBuf], project: &Path) -> Vec<Workflow> {
    found(roots, project, None).into_iter().map(|f| f.workflow).collect()
}

/// Reads a workflow picked by id, if it is one of those available: its name and summary taken from
/// the same read as its text.
pub(crate) fn document(id: &WorkflowId, roots: &[PathBuf], project: &Path) -> Result<WorkflowDocument> {
    found(roots, project, Some(id))
        .into_iter()
        .find_map(|f| Some(WorkflowDocument { body: f.text?, workflow: f.workflow }))
        .ok_or_else(|| EngineError::NotFound { what: format!("workflow {}", id.0) })
}

/// A workflow picked by id for a message, if it is one of those available.
pub(crate) fn pick(id: &WorkflowId, roots: &[PathBuf], project: &Path) -> Result<PickedWorkflow> {
    let WorkflowDocument { workflow, body } = document(id, roots, project)?;
    Ok(PickedWorkflow { id: workflow.id, name: workflow.name, body })
}

/// The workflows found; with `wanted`, only that one, its text kept.
fn found(roots: &[PathBuf], project: &Path, wanted: Option<&WorkflowId>) -> Vec<Found> {
    let mut all = Vec::new();
    for root in roots {
        if let Ok(within) = std::fs::canonicalize(root) {
            all.extend(in_root(root, &within, &root.display().to_string(), wanted));
        }
    }
    // The project's own folder only while it, links resolved, is inside the project as it was
    // added: `project` is the path resolved then (see `projects::project_for`), not resolved again,
    // so a project folder since replaced by a link elsewhere shows nothing from there.
    let own = project.join(PROJECT_FOLDER);
    if let Ok(within) = std::fs::canonicalize(&own) {
        if within.starts_with(project) {
            all.extend(in_root(&own, &within, PROJECT_SOURCE, wanted));
        }
    }
    all
}

/// The workflows in `root`, whose resolved path is `within`: each `WORKFLOW.md` read from its
/// resolved path, and only when that is a `WORKFLOW.md` inside `within`. With `wanted`, only that
/// workflow is read, and its text kept; otherwise each text is let go once its name and summary are
/// taken.
fn in_root(root: &Path, within: &Path, source: &str, wanted: Option<&WorkflowId>) -> Vec<Found> {
    let Ok(entries) = std::fs::read_dir(root) else { return Vec::new() };
    let mut found: Vec<Found> = entries
        .filter_map(|entry| {
            let folder = entry.ok()?.path();
            let path = folder.join(FILE);
            let id = WorkflowId(path.display().to_string());
            if wanted.is_some_and(|w| w != &id) {
                return None;
            }
            let text = read(&path, within)?;
            let (name, summary) = front_matter(&text);
            let folder_name = folder.file_name()?.to_string_lossy().into_owned();
            let workflow = Workflow { id, name: name.unwrap_or(folder_name), summary: summary.unwrap_or_default(), source: source.to_string(), path };
            Some(Found { workflow, text: wanted.map(|_| text) })
        })
        .collect();
    found.sort_by(|a, b| a.workflow.name.cmp(&b.workflow.name));
    found
}

/// The text of the `WORKFLOW.md` at `path`, read only when, links resolved, it is a regular file
/// named `WORKFLOW.md` inside `within` (the check `projects::read_file` makes), and read from the
/// file then opened. Anything else is not opened, as a named pipe would wait on its writer.
/// Containment is checked through symlinks only; it does not defend against hard links or a
/// concurrent local writer.
fn read(path: &Path, within: &Path) -> Option<String> {
    let resolved = std::fs::canonicalize(path).ok()?;
    if !resolved.starts_with(within) || resolved.file_name() != Some(std::ffi::OsStr::new(FILE)) {
        return None;
    }
    if !std::fs::metadata(&resolved).ok()?.is_file() {
        return None;
    }
    let mut file = std::fs::File::open(&resolved).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut text = String::new();
    std::io::Read::read_to_string(&mut file, &mut text).ok()?;
    Some(text)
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
        let value = unquote(value.trim());
        match key {
            "name" if !value.is_empty() => name = Some(value),
            "description" if !value.is_empty() => description = Some(value),
            _ => {}
        }
    }
    (name, description)
}

/// A YAML scalar without one matched pair of outer quotes: `"..."`, or
/// `'...'` with its doubled `''` read as one `'`.
fn unquote(value: &str) -> String {
    if let Some(inner) = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')) {
        return inner.to_string();
    }
    if let Some(inner) = value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')) {
        return inner.replace("''", "'");
    }
    value.to_string()
}

fn first_heading(text: &str) -> Option<String> {
    text.lines().find_map(|l| l.strip_prefix("# ")).map(|h| h.trim().to_string())
}

impl crate::session::Inner {
    pub(crate) fn workflows(&self, project: &ProjectId) -> Result<Vec<Workflow>> {
        let project = self.project(project)?;
        Ok(crate::workflows::list(&self.config.workflow_roots, &project.path))
    }

    /// A workflow and its `WORKFLOW.md` from one read, if it is one of the project's workflows.
    pub(crate) fn read_workflow(&self, project: &ProjectId, workflow: &WorkflowId) -> Result<WorkflowDocument> {
        let project = self.project(project)?;
        crate::workflows::document(workflow, &self.config.workflow_roots, &project.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        /// An empty folder named for `name`, its path resolved as `projects::project_for` resolves
        /// a project's.
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            TempDir(std::fs::canonicalize(&path).unwrap())
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_library_and_a_projects_own_workflows_are_listed() {
        let temp = TempDir::new("chirality-workflows");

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
        assert_eq!(document(&local.id, &roots, &project).unwrap(), WorkflowDocument { workflow: local.clone(), body: own_body.into() });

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
            // Every summary without the quotes around it in its front matter.
            for w in &from_library {
                let quoted = |q: char| w.summary.len() > 1 && w.summary.starts_with(q) && w.summary.ends_with(q);
                assert!(!quoted('\'') && !quoted('"'), "{}: {}", w.name, w.summary);
            }
        }

        assert!(pick(&WorkflowId("/etc/passwd".into()), &roots, &project).is_err());
        assert!(pick(&WorkflowId(outside.display().to_string()), &roots, &project).is_err());
        std::fs::remove_dir_all(&temp.0).unwrap();
    }

    /// Links that lead out of a root, or out of the project, list nothing and read nothing.
    #[cfg(unix)]
    #[test]
    fn links_out_of_a_root_or_the_project_are_not_followed() {
        use std::os::unix::fs::symlink;

        let temp = TempDir::new("chirality-workflow-links");
        let write = |folder: &Path, name: &str| {
            std::fs::create_dir_all(folder).unwrap();
            std::fs::write(folder.join(FILE), format!("---\nname: {name}\n---\n# {name}\n")).unwrap();
        };

        let outside = temp.0.join("outside");
        write(&outside.join("secret"), "secret");
        write(&outside.join("workflows").join("elsewhere"), "elsewhere");

        let library = temp.0.join("library");
        write(&library.join("kept"), "kept");
        // A WORKFLOW.md linked to a file outside the root.
        std::fs::create_dir_all(library.join("linked-file")).unwrap();
        symlink(outside.join("secret").join(FILE), library.join("linked-file").join(FILE)).unwrap();
        // A workflow folder linked to a folder outside the root.
        symlink(outside.join("secret"), library.join("linked-folder")).unwrap();
        // A link that stays inside the root is followed.
        symlink(library.join("kept"), library.join("alias")).unwrap();

        // The project's workflows folder linked outside the project.
        let project = temp.0.join("project");
        std::fs::create_dir_all(project.join(".chirality")).unwrap();
        symlink(outside.join("workflows"), project.join(PROJECT_FOLDER)).unwrap();
        // And a project whose `.chirality` is itself a link outside it.
        let other = temp.0.join("other-project");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::create_dir_all(outside.join("dot").join("workflows")).unwrap();
        write(&outside.join("dot").join("workflows").join("dotted"), "dotted");
        symlink(outside.join("dot"), other.join(".chirality")).unwrap();

        let roots = vec![library.clone()];
        let id = |folder: &Path| WorkflowId(folder.join(FILE).display().to_string());
        for project in [&project, &other] {
            let mut names: Vec<String> = list(&roots, project).into_iter().map(|w| w.name).collect();
            names.sort();
            assert_eq!(names, ["kept", "kept"]);
            assert!(pick(&id(&library.join("kept")), &roots, project).is_ok());
            assert!(pick(&id(&library.join("alias")), &roots, project).is_ok());
            assert!(pick(&id(&library.join("linked-file")), &roots, project).is_err());
            assert!(pick(&id(&library.join("linked-folder")), &roots, project).is_err());
            assert!(pick(&id(&outside.join("secret")), &roots, project).is_err());
        }
        assert!(pick(&id(&project.join(PROJECT_FOLDER).join("elsewhere")), &roots, &project).is_err());
        assert!(pick(&id(&other.join(PROJECT_FOLDER).join("dotted")), &roots, &other).is_err());

        // A root that is itself a link is read where it leads.
        let linked_root = temp.0.join("linked-library");
        symlink(&library, &linked_root).unwrap();
        let mut names: Vec<String> = list(&[linked_root.clone()], &project).into_iter().map(|w| w.name).collect();
        names.sort();
        assert_eq!(names, ["kept", "kept"]);
        assert!(pick(&id(&linked_root.join("linked-file")), &[linked_root], &project).is_err());
    }

    /// A `WORKFLOW.md` linked to another file in the same root is not a workflow: neither listed
    /// nor read.
    #[cfg(unix)]
    #[test]
    fn a_workflow_md_linked_to_another_file_in_its_root_is_not_read() {
        use std::os::unix::fs::symlink;

        let temp = TempDir::new("chirality-workflow-other-file");
        let library = temp.0.join("library");
        let kept = library.join("kept");
        std::fs::create_dir_all(&kept).unwrap();
        std::fs::write(kept.join(FILE), "---\nname: kept\n---\n# kept\n").unwrap();
        std::fs::write(library.join("catalog.yaml"), "---\nname: catalog\n---\n# catalog\n").unwrap();
        std::fs::write(kept.join("secret.txt"), "---\nname: secret\n---\n# secret\n").unwrap();
        for (folder, target) in [("to-catalog", library.join("catalog.yaml")), ("to-secret", kept.join("secret.txt"))] {
            std::fs::create_dir_all(library.join(folder)).unwrap();
            symlink(target, library.join(folder).join(FILE)).unwrap();
        }
        // A WORKFLOW.md that is a folder.
        std::fs::create_dir_all(library.join("folder").join(FILE)).unwrap();

        // The same in the project's own workflows.
        let project = temp.0.join("project");
        let own = project.join(PROJECT_FOLDER);
        std::fs::create_dir_all(own.join("linked")).unwrap();
        std::fs::write(project.join("notes.md"), "---\nname: notes\n---\n# notes\n").unwrap();
        symlink(project.join("notes.md"), own.join("linked").join(FILE)).unwrap();

        let roots = vec![library.clone()];
        let names: Vec<String> = list(&roots, &project).into_iter().map(|w| w.name).collect();
        assert_eq!(names, ["kept"]);
        let id = |folder: &Path| WorkflowId(folder.join(FILE).display().to_string());
        assert!(pick(&id(&kept), &roots, &project).is_ok());
        for folder in [library.join("to-catalog"), library.join("to-secret"), library.join("folder"), own.join("linked")] {
            assert!(pick(&id(&folder), &roots, &project).is_err(), "{}", folder.display());
        }
    }

    /// A `WORKFLOW.md` that is a named pipe is neither listed nor read, and nothing waits on it.
    #[cfg(unix)]
    #[test]
    fn a_workflow_md_that_is_a_named_pipe_is_not_opened() {
        let temp = TempDir::new("chirality-workflow-fifo");
        let library = temp.0.join("library");
        let kept = library.join("kept");
        std::fs::create_dir_all(&kept).unwrap();
        std::fs::write(kept.join(FILE), "---\nname: kept\n---\n# kept\n").unwrap();
        let piped = library.join("piped");
        std::fs::create_dir_all(&piped).unwrap();
        let status = std::process::Command::new("mkfifo").arg(piped.join(FILE)).status().unwrap();
        assert!(status.success());
        let project = temp.0.join("project");
        std::fs::create_dir_all(&project).unwrap();

        // On another thread, so a wait on the pipe fails the test instead of hanging it.
        let (send, receive) = std::sync::mpsc::channel();
        let (roots, id) = (vec![library.clone()], WorkflowId(piped.join(FILE).display().to_string()));
        std::thread::spawn(move || {
            let names: Vec<String> = list(&roots, &project).into_iter().map(|w| w.name).collect();
            let _ = send.send((names, pick(&id, &roots, &project).err()));
        });
        let (names, refused) = receive.recv_timeout(std::time::Duration::from_secs(10)).expect("waited on the named pipe");
        assert_eq!(names, ["kept"]);
        assert!(matches!(refused, Some(EngineError::NotFound { .. })), "{refused:?}");
    }

    /// A project folder replaced, after it was added, by a link to another folder: that folder's
    /// workflows are not the project's.
    #[cfg(unix)]
    #[test]
    fn a_project_replaced_by_a_link_shows_none_of_where_it_leads() {
        use std::os::unix::fs::symlink;

        let temp = TempDir::new("chirality-workflow-moved-project");
        let project = temp.0.join("project");
        let write = |root: &Path, name: &str| {
            let folder = root.join(PROJECT_FOLDER).join(name);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join(FILE), format!("---\nname: {name}\n---\n# {name}\n")).unwrap();
        };
        write(&project, "own");
        let added = crate::projects::project_for(&project).unwrap().path;
        assert_eq!(added, project);
        let id = WorkflowId(added.join(PROJECT_FOLDER).join("own").join(FILE).display().to_string());
        assert_eq!(list(&[], &added).into_iter().map(|w| w.name).collect::<Vec<_>>(), ["own"]);
        assert!(pick(&id, &[], &added).is_ok());

        let elsewhere = temp.0.join("elsewhere");
        write(&elsewhere, "own");
        write(&elsewhere, "other");
        std::fs::remove_dir_all(&project).unwrap();
        symlink(&elsewhere, &project).unwrap();

        assert!(list(&[], &added).is_empty());
        assert!(pick(&id, &[], &added).is_err());
        let other = WorkflowId(added.join(PROJECT_FOLDER).join("other").join(FILE).display().to_string());
        assert!(pick(&other, &[], &added).is_err());
    }

    #[test]
    fn a_description_loses_one_pair_of_outer_quotes() {
        let summary = |value: &str| front_matter(&format!("---\nname: n\ndescription: {value}\n---\n")).1;
        assert_eq!(summary("'Bounded intake (workflow: scope-change).'").as_deref(), Some("Bounded intake (workflow: scope-change)."));
        assert_eq!(summary("\"Check a deliverable.\"").as_deref(), Some("Check a deliverable."));
        assert_eq!(summary("Check a deliverable.").as_deref(), Some("Check a deliverable."));
        assert_eq!(summary("'It''s bounded.'").as_deref(), Some("It's bounded."));
        assert_eq!(summary("\"Say 'this'.\"").as_deref(), Some("Say 'this'."));
        assert_eq!(summary("'The \"draft\" stage.'").as_deref(), Some("The \"draft\" stage."));
        // Unmatched or inner quotes stay.
        assert_eq!(summary("'Half quoted.").as_deref(), Some("'Half quoted."));
        assert_eq!(summary("Ends with a quote\"").as_deref(), Some("Ends with a quote\""));
        assert_eq!(summary("\"Mixed.'").as_deref(), Some("\"Mixed.'"));
        assert_eq!(summary("'").as_deref(), Some("'"));
        assert_eq!(front_matter("---\nname: 'quoted-name'\n---\n").0.as_deref(), Some("quoted-name"));
        // Quotes around nothing: no description.
        assert_eq!(summary("''"), None);
    }
}
