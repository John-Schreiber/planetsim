//! Second-window Companion HTTP/JSON/PNG/SSE server (`DESIGN 19` / `U2`).
//!
//! Powered by `axum` + `tokio`, strictly bound to `127.0.0.1:<port>`, and
//! talking to the simulation solely through a [`CompanionRequest`] channel so
//! `sim::World` is never read or mutated off the simulation thread.

pub mod dto;
pub mod query;
pub mod routes;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use tokio::sync::{oneshot, watch};

pub use dto::StateDto;
pub type EventsSender = watch::Sender<Option<StateDto>>;
pub use query::{
    CompanionEffect, CompanionQuery, CompanionReply, CompanionRequest, SimMeta, build_state_dto, execute_query,
};
pub use routes::{AppState, DispatchFn, router};

/// Default port when `PLANETSIM_COMPANION=1` or `--companion` without a port.
pub const DEFAULT_PORT: u16 = 7373;

/// Configuration for starting the Companion HTTP server.
#[derive(Clone, Debug)]
pub struct CompanionConfig {
    /// Local port to bind on `127.0.0.1` (`0` picks an ephemeral port).
    pub port: u16,
    /// Optional path to `companion/` on disk for live dev-mode reloading.
    pub dev_assets_dir: Option<PathBuf>,
}

/// Running Companion server handle. Dropping shuts the server down.
pub struct CompanionServer {
    addr: SocketAddr,
    events_tx: watch::Sender<Option<StateDto>>,
    shutdown_tx: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl CompanionServer {
    /// Bound localhost socket address (e.g. `127.0.0.1:7373`).
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// HTTP URL to open in a browser (`http://127.0.0.1:<port>`).
    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// Broadcast channel for pushing [`StateDto`] ticks to SSE subscribers.
    pub fn events_sender(&self) -> watch::Sender<Option<StateDto>> {
        self.events_tx.clone()
    }

    /// Publish a fresh [`StateDto`] snapshot to all connected SSE clients.
    pub fn publish_state(&self, state: StateDto) {
        let _ = self.events_tx.send(Some(state));
    }

    /// Stop the server and join its background thread.
    pub fn shutdown(mut self) {
        self.stop_inner();
    }

    fn stop_inner(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for CompanionServer {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

/// Bind `127.0.0.1:<port>` and start the Axum server on a dedicated Tokio thread.
pub fn start_server(
    config: CompanionConfig,
    dispatch: DispatchFn,
    initial_state: Option<StateDto>,
) -> Result<CompanionServer, std::io::Error> {
    let std_listener = std::net::TcpListener::bind(("127.0.0.1", config.port))?;
    std_listener.set_nonblocking(true)?;
    let addr = std_listener.local_addr()?;

    let (events_tx, events_rx) = watch::channel(initial_state);
    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let state = AppState::new(dispatch, events_rx, config.dev_assets_dir);

    let thread = thread::Builder::new()
        .name("planetsim-companion".to_string())
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("companion tokio runtime");
            rt.block_on(async move {
                let listener = tokio::net::TcpListener::from_std(std_listener)
                    .expect("adopt companion tcp listener");
                let app = router(state);
                let _ = axum::serve(listener, app)
                    .with_graceful_shutdown(async {
                        let _ = shutdown_rx.await;
                    })
                    .await;
            });
        })?;

    Ok(CompanionServer {
        addr,
        events_tx,
        shutdown_tx: Some(shutdown_tx),
        thread: Some(thread),
    })
}

/// Helper to spawn a [`CompanionServer`] backed by a local headless `sim::World`
/// loop (used by integration tests and standalone previews).
pub fn start_headless(config: CompanionConfig, mut world: sim::World) -> Result<CompanionServer, std::io::Error> {
    let (req_tx, req_rx) = std::sync::mpsc::channel::<CompanionRequest>();
    let mut meta = SimMeta::default();
    let initial = build_state_dto(&world, &meta);

    let dispatch: DispatchFn = Arc::new(move |req| {
        req_tx.send(req).map_err(|_| "headless world stopped".to_string())
    });

    let server = start_server(config, dispatch, Some(initial))?;
    let events_tx = server.events_sender();

    thread::Builder::new()
        .name("planetsim-companion-headless".to_string())
        .spawn(move || {
            while let Ok(req) = req_rx.recv() {
                let (reply, effect) = execute_query(&mut world, &meta, req.query);
                match effect {
                    CompanionEffect::SetPaused(p) => meta.paused = p,
                    CompanionEffect::AdjustSpeed(f) => meta.pace_bias = (meta.pace_bias * f).clamp(1.0 / 64.0, 64.0),
                    CompanionEffect::SetRange(r) => meta.highlighted_lineage_id = r,
                    CompanionEffect::SelectTopic(t) => meta.selected_topic = Some(t),
                    CompanionEffect::None | CompanionEffect::FocusDir(_) | CompanionEffect::KnobChanged => {}
                }
                let _ = events_tx.send(Some(build_state_dto(&world, &meta)));
                let _ = req.reply.send(reply);
            }
        })?;

    Ok(server)
}
