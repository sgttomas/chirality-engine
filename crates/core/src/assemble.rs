//! How a desktop or other assembly makes an engine: the core over each
//! harness's adapter and the managed installs, every change in one order.

use std::sync::Arc;

use crate::api::*;
use crate::engine::Core;
use crate::ports::{HarnessAdapter, HarnessInstalls};
use crate::sink::Gate;
use crate::Engine;

impl Engine {
    /// The engine over `adapters`, one for each harness, and `installs`,
    /// whose changes all take `gate`'s order, with `projects` as
    /// [`crate::projects::load`] read them from `config.state_dir`. Each
    /// adapter declares the actions its threads offer, then is told the projects.
    pub fn assemble(config: EngineConfig, gate: Arc<Gate>, adapters: Vec<Arc<dyn HarnessAdapter>>, installs: Arc<dyn HarnessInstalls>, projects: &[Project]) -> Engine {
        let store = gate.store().clone();
        for adapter in adapters.iter() {
            store.declare(adapter.harness(), adapter.capabilities());
        }
        store.set_projects(projects.to_vec());
        for adapter in adapters.iter() {
            adapter.projects_changed(projects);
        }
        Engine::of(Core { store, gate, adapters, installs, config: Arc::new(config), projects: Default::default() })
    }
}
