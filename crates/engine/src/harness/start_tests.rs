use std::sync::Mutex;

use super::*;
use crate::testkit::frames::stand_in;

/// Notes each harness whose launched frames it was given.
#[derive(Default)]
struct Watching(Mutex<Vec<Harness>>);

impl super::super::supplied::Suppliers for Watching {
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
    let launch = Launchable { anchor: chirality_engine_anchor::Anchor::open(&path, None).unwrap(), path: path.clone(), lease: None, entry: None };
    let watching = Arc::new(Watching::default());
    let start = Start::Watched(launch, watching.clone(), Harness::ClaudeCode);
    assert_eq!(start.new_session(), None);
    let mut launched = None;
    let frames = start.frames(|executable| {
        launched = Some(executable.path.clone());
        Ok(stand_in().0)
    });
    assert!(frames.is_ok());
    assert_eq!((launched, watching.0.lock().unwrap().clone()), (Some(path), vec![Harness::ClaudeCode]));
    let instead = Start::Instead(stand_in().0, Some("chosen".into()));
    assert_eq!(instead.new_session().as_deref(), Some("chosen"));
    assert!(instead.frames(|_| panic!("recorded frames launch nothing")).is_ok());
    std::fs::remove_dir_all(dir).unwrap();
}
