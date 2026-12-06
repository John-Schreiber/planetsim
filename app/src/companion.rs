//! Thin Bevy plugin wrapper around [`companion`] (`DESIGN 19` / `U2`).
//!
//! Binds `127.0.0.1:<port>` only when enabled via `PLANETSIM_COMPANION` or
//! `--companion [port]`, forwards HTTP queries to the simulation thread via
//! `Command::Companion`, and applies camera-focus requests on the 3D globe.

use std::sync::Arc;

use bevy::prelude::*;
use companion::CompanionConfig;

use crate::input::camera::{Orbit, view_of};
use crate::sim_bridge::mailbox::SimMailbox;
use crate::sim_bridge::simthread::{Command, Link};
use crate::util::config::AppConfig;

#[derive(Resource)]
struct CompanionServerRes(#[allow(dead_code)] companion::CompanionServer);

#[derive(Resource, Clone, Copy)]
struct CompanionPort(u16);

pub(crate) struct CompanionPlugin {
    pub(crate) cli_port: Option<u16>,
}

impl Plugin for CompanionPlugin {
    fn build(&self, app: &mut App) {
        let port = self.cli_port.or(AppConfig::get().companion_port);
        let Some(port) = port else { return };
        app.insert_resource(CompanionPort(port))
            .add_systems(Startup, start_companion_server)
            .add_systems(
                Update,
                apply_companion_camera_focus
                    .in_set(crate::AppSet::Input)
                    .after(crate::input::camera::camera_keys),
            );
    }
}

fn start_companion_server(
    mut commands: Commands,
    port: Res<CompanionPort>,
    link: Res<Link>,
    mailbox: Res<SimMailbox>,
) {
    let tx = link.tx.clone();
    let dispatch: companion::DispatchFn = Arc::new(move |req| {
        tx.send(Command::Companion(req))
            .map_err(|_| "simulation thread disconnected".to_string())
    });

    #[cfg(feature = "dev")]
    let dev_assets_dir = Some(crate::sim_bridge::simthread::repo_dir("companion"));
    #[cfg(not(feature = "dev"))]
    let dev_assets_dir = None;

    let cfg = CompanionConfig { port: port.0, dev_assets_dir };
    match companion::start_server(cfg, dispatch, None) {
        Ok(server) => {
            println!("companion: listening at {} (localhost only)", server.url());
            mailbox.set_companion_events(server.events_sender());
            commands.insert_resource(CompanionServerRes(server));
        }
        Err(e) => {
            eprintln!("companion: failed to bind 127.0.0.1:{}: {e}", port.0);
        }
    }
}

fn apply_companion_camera_focus(mailbox: Res<SimMailbox>, mut orbit: ResMut<Orbit>) {
    let Some(dir) = mailbox.take_camera_focus() else { return };
    let bevy_dir = crate::to_bevy(dir).normalize_or_zero();
    if bevy_dir == Vec3::ZERO {
        return;
    }
    let alt = orbit.target_altitude.min(1.6);
    orbit.flying = Some(view_of(bevy_dir, alt, orbit.heading));
}
