//! How a desktop or other assembly makes an engine: the core over each
//! harness's adapter and the managed installs, every change in one order.

use std::sync::Arc;

use crate::api::*;
use crate::engine::Core;
use crate::ports::{HarnessAdapter, HarnessInstalls};
use crate::routing::Routes;
use crate::sink::Gate;
use crate::Engine;

impl Engine {
    /// The engine over `adapters`, one for each harness, and `installs`,
    /// whose changes all take `gate`'s order, with `projects` as
    /// [`crate::projects::load`] read them from `config.state_dir`, and the
    /// routing index kept there. Each adapter declares what its threads offer,
    /// is told the projects, then each project's threads it has in the
    /// index. `Invalid` when the index cannot be read.
    pub fn assemble(config: EngineConfig, gate: Arc<Gate>, adapters: Vec<Arc<dyn HarnessAdapter>>, installs: Arc<dyn HarnessInstalls>, projects: &[Project]) -> Result<Engine> {
        let store = gate.store().clone();
        store.route_with(Routes::load(&config.state_dir)?);
        for adapter in adapters.iter() {
            store.declare(adapter.harness(), adapter.capabilities());
        }
        store.set_projects(projects.to_vec());
        for adapter in adapters.iter() {
            adapter.projects_changed(projects);
        }
        let engine = Engine::of(Core { store, gate, adapters, installs, config: Arc::new(config), projects: Default::default(), deliverer: Default::default() });
        for project in projects {
            engine.take_recorded(&project.id);
        }
        Ok(engine)
    }
}
