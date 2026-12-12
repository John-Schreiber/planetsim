//! Simulation thread bridge: background sim runner, lock-free mailboxes,
//! per-frame GPU preparation, and temporal surface smoothing.

pub(crate) mod mailbox;
pub(crate) mod prep;
pub(crate) mod simthread;
pub(crate) mod smooth;

use bevy::prelude::*;

/// Spawns the simulation and preparation worker threads and wires their
/// channels/mailboxes into Bevy, syncing frames into the world during
/// [`crate::AppSet::SimSync`].
pub(crate) struct SimBridgePlugin {
    pub(crate) start: simthread::Start,
    pub(crate) level: u32,
}

impl Plugin for SimBridgePlugin {
    fn build(&self, app: &mut App) {
        // sim thread ─▶ prep thread ─▶ render thread, each hand-off a one-slot
        // mailbox; rendering never waits on either (see prep.rs).
        let mailbox = mailbox::SimMailbox::new();
        let sim = simthread::spawn(self.start.clone(), mailbox.clone());
        let t0 = std::time::Instant::now();
        let (topology, refined, lookup) = crate::render::globe::render_mesh_for(self.level, self.start.space_seed());
        info!("space copy built (level {}, {} leaves) in {:.0} ms", self.level, topology.len(), t0.elapsed().as_secs_f64() * 1e3);
        let prep_link = prep::spawn(topology.clone(), sim.frame);

        app.insert_resource(sim.link)
            .insert_resource(mailbox)
            .insert_resource(crate::render::globe::PrepLinkRes(prep_link))
            .insert_resource(crate::render::globe::RenderMesh(Some((topology, refined))))
            .insert_resource(crate::render::tiles::InitialLookup(Some(lookup)))
            .add_systems(Update, crate::render::globe::apply_frame.in_set(crate::AppSet::SimSync));
    }
}
