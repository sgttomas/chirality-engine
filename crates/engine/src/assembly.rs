//! The engine as a desktop application has it: the core, with each harness's
//! adapter beneath it. The Codex adapter holds the managed installs and the
//! session harnesses' manager it shuts down with.

use std::sync::Arc;

use crate::engine::Core;
use crate::session::Inner;

pub(crate) struct Assembly {
    pub core: Core,
    /// The Codex adapter: one app-server for every Codex thread.
    pub codex: Arc<Inner>,
}

#[cfg(test)]
mod reach {
    //! Tests reach the Codex adapter's own state through the assembly.

    use std::ops::Deref;
    use std::sync::Arc;

    use tokio::sync::mpsc;

    use super::Assembly;
    use crate::api::*;
    use crate::harness::install::Launchable;
    use crate::rpc::Incoming;
    use crate::session::{Inner, Session};

    impl Deref for Assembly {
        type Target = Inner;
        fn deref(&self) -> &Inner {
            &self.codex
        }
    }

    impl Assembly {
        pub async fn connect(&self) -> Result<()> {
            self.codex.connect().await
        }

        pub async fn notice_codex(&self) {
            self.codex.notice_codex().await
        }

        pub fn restart_when_idle(&self) {
            self.codex.restart_when_idle()
        }

        pub async fn open(&self, prepared: Option<Launchable>) -> Result<(Arc<Session>, mpsc::UnboundedReceiver<Incoming>)> {
            self.codex.open(prepared).await
        }

        pub async fn run(self: Arc<Self>, session: Arc<Session>, incoming: mpsc::UnboundedReceiver<Incoming>) {
            self.codex.clone().run(session, incoming).await
        }
    }
}
