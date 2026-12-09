use std::sync::{Arc, Mutex};

use chirality_engine_adapters::frames::Frames;
use chirality_engine_adapters::harness::start::*;
use chirality_engine_adapters::harness::supplied::Suppliers;
use chirality_engine_adapters::harness::invalid;
use chirality_engine_adapters::installed::Launchable;
use crate::api::*;
use crate::testkit::frames::stand_in;

/// Notes each harness whose launched frames it was given.
#[derive(Default)]
struct Watching(Mutex<Vec<Harness>>);

impl Suppliers for Watching {
    fn instead(&self, _: Harness) -> Option<Frames> {
        None
    }
    fn launched(&self, harness: Harness, frames: Frames) -> Frames {
        self.0.lock().unwrap().push(harness);
        frames
    }
    fn new_session(&self) -> Option<String> {
        None
    }
}

#[tokio::test]
async fn a_watched_launch_is_the_adapter_s_own_and_its_frames_are_seen() {
    let dir = std::env::temp_dir().join(format!("chirality-start-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = crate::testkit::script_exe::script_exe(&dir.join("supplier"), "exit 0");
    let executable = || Launchable { anchor: chirality_engine_anchor::Anchor::open(&path, None).unwrap(), path: path.clone(), lease: None, entry: None };

    let plain = Start::launch(executable());
    assert_eq!(plain.new_session(), None);
    let mut launched = None;
    assert!(plain.frames(|e| {
        launched = Some(e.path.clone());
        Ok(stand_in().0)
    }).is_ok());
    assert_eq!(launched.as_ref(), Some(&path));
    let refused = Start::launch(executable()).frames(|_| Err(invalid("cannot start")));
    assert!(refused.is_err(), "a launch that fails is the start's failure");

    let watching = Arc::new(Watching::default());
    let seen = watching.clone();
    let watched = Start::through(Some(executable()), Box::new(move |frames| seen.launched(Harness::ClaudeCode, frames.unwrap())), None);
    assert!(watched.frames(|_| Ok(stand_in().0)).is_ok());
    assert_eq!(*watching.0.lock().unwrap(), [Harness::ClaudeCode]);

    let (recorded, _supplier) = stand_in();
    let instead = Start::through(None, Box::new(move |_| recorded), Some("chosen".into()));
    assert_eq!(instead.new_session().as_deref(), Some("chosen"));
    assert!(instead.frames(|_| panic!("recorded frames launch nothing")).is_ok());

    let nothing = Start { launch: None, through: None, session: None };
    assert!(nothing.frames(|_| panic!("nothing to launch")).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

/// With no recorded frames, the supplier is launched and its frames watched as they pass.
#[tokio::test]
async fn suppliers_without_recorded_frames_watch_a_launched_supplier() {
    let dir = std::env::temp_dir().join(format!("chirality-start-watched-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = crate::testkit::script_exe::script_exe(&dir.join("supplier"), "exit 0");
    let executable = Launchable { anchor: chirality_engine_anchor::Anchor::open(&path, None).unwrap(), path: path.clone(), lease: None, entry: None };
    let watching = Arc::new(Watching::default());
    let start = chirality_engine_adapters::harness::supplied::start(watching.clone(), Harness::Antigravity, async { Ok(executable) }).await.unwrap();
    assert_eq!(start.new_session(), None);
    let mut launched = None;
    assert!(start.frames(|e| {
        launched = Some(e.path.clone());
        Ok(stand_in().0)
    }).is_ok());
    assert_eq!(launched.as_ref(), Some(&path));
    assert_eq!(*watching.0.lock().unwrap(), [Harness::Antigravity]);
    std::fs::remove_dir_all(dir).unwrap();
}

/// Codex's threads are never opened as a session here: its own adapter starts, resumes and forks them.
#[tokio::test]
async fn no_codex_session_is_opened_by_the_session_manager() {
    let dir = std::env::temp_dir().join(format!("chirality-start-codex-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("project")).unwrap();
    let project = crate::projects::project_for(&dir.join("project")).unwrap();
    let (_observed, native) = super::native_store::detached();
    native.set_projects(vec![project.clone()]);
    let installs = super::install::Installs::alone(&crate::testkit::harness::harnesses(&dir, None, None, None));
    installs.mark_checked(Harness::Codex);
    let hub = super::over_installs(installs, Default::default(), None, native);
    let watching = Arc::new(Watching::default());
    let _ = hub.suppliers.set(watching.clone());
    assert_eq!(hub.options(&project.id, Harness::Codex, None, None).await, Err(invalid("Use the Codex thread settings.")));
    assert!(watching.0.lock().unwrap().is_empty(), "nothing is launched");
    hub.close(None).await;
    std::fs::remove_dir_all(dir).unwrap();
}
