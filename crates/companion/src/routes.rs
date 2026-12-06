//! Axum HTTP/JSON/PNG/SSE router and static frontend serving.

use std::convert::Infallible;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::stream::{self, Stream};
use serde::Deserialize;
use tokio::sync::{oneshot, watch};

use crate::dto::*;
use crate::query::{CompanionQuery, CompanionReply, CompanionRequest};

const EMBED_HTML: &str = include_str!("../../../companion/index.html");
const EMBED_CSS: &str = include_str!("../../../companion/style.css");
const EMBED_JS: &str = include_str!("../../../companion/app.js");

/// Callback sending a [`CompanionRequest`] to the simulation thread.
pub type DispatchFn = Arc<dyn Fn(CompanionRequest) -> Result<(), String> + Send + Sync>;

/// Shared router state.
#[derive(Clone)]
pub struct AppState {
    dispatch: DispatchFn,
    events_rx: watch::Receiver<Option<StateDto>>,
    dev_assets_dir: Option<PathBuf>,
}

impl AppState {
    pub fn new(
        dispatch: DispatchFn,
        events_rx: watch::Receiver<Option<StateDto>>,
        dev_assets_dir: Option<PathBuf>,
    ) -> Self {
        Self { dispatch, events_rx, dev_assets_dir }
    }

    async fn ask(&self, query: CompanionQuery) -> Result<CompanionReply, (StatusCode, Json<ApiError>)> {
        let (tx, rx) = oneshot::channel();
        (self.dispatch)(CompanionRequest { query, reply: tx }).map_err(|e| {
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(ApiError::bad_request("sim_unavailable", e)),
            )
        })?;
        match tokio::time::timeout(Duration::from_secs(5), rx).await {
            Ok(Ok(reply)) => Ok(reply),
            Ok(Err(_)) => Err((
                StatusCode::SERVICE_UNAVAILABLE,
                Json(ApiError::bad_request("sim_dropped", "simulation thread dropped reply")),
            )),
            Err(_) => Err((
                StatusCode::GATEWAY_TIMEOUT,
                Json(ApiError::bad_request("sim_timeout", "simulation thread timed out")),
            )),
        }
    }
}

/// Build the complete Axum [`Router`] for the companion API and frontend.
pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/", get(index_html))
        .route("/style.css", get(style_css))
        .route("/app.js", get(app_js))
        .route("/api/state", get(get_state))
        .route("/api/encyclopedia/search", get(search_encyclopedia))
        .route("/api/encyclopedia/index", get(get_index))
        .route("/api/encyclopedia/topic/{kind}/{id}", get(get_topic))
        .route("/api/encyclopedia/plate/{file}", get(get_plate))
        .route("/api/tree", get(get_tree))
        .route("/api/knobs", get(get_knobs).post(post_knob))
        .route("/api/command", post(post_command))
        .route("/api/events", get(get_events))
        .with_state(state)
}

fn load_asset(dev_dir: Option<&Path>, filename: &str, embedded: &'static str) -> String {
    if let Some(dir) = dev_dir
        && let Ok(text) = std::fs::read_to_string(dir.join(filename))
    {
        return text;
    }
    embedded.to_string()
}

async fn index_html(State(st): State<AppState>) -> Html<String> {
    Html(load_asset(st.dev_assets_dir.as_deref(), "index.html", EMBED_HTML))
}

async fn style_css(State(st): State<AppState>) -> Response {
    let body = load_asset(st.dev_assets_dir.as_deref(), "style.css", EMBED_CSS);
    (
        [(header::CONTENT_TYPE, HeaderValue::from_static("text/css; charset=utf-8"))],
        body,
    )
        .into_response()
}

async fn app_js(State(st): State<AppState>) -> Response {
    let body = load_asset(st.dev_assets_dir.as_deref(), "app.js", EMBED_JS);
    (
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/javascript; charset=utf-8"),
        )],
        body,
    )
        .into_response()
}

fn reply_err(reply: CompanionReply) -> Response {
    match reply {
        CompanionReply::BadRequest(e) => (StatusCode::BAD_REQUEST, Json(e)).into_response(),
        CompanionReply::NotFound(e) => (StatusCode::NOT_FOUND, Json(e)).into_response(),
        _ => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ApiError::bad_request("unexpected_reply", "unexpected sim reply variant")),
        )
            .into_response(),
    }
}

async fn get_state(State(st): State<AppState>) -> Response {
    match st.ask(CompanionQuery::GetState).await {
        Ok(CompanionReply::State(dto)) => Json(*dto).into_response(),
        Ok(other) => reply_err(other),
        Err(e) => e.into_response(),
    }
}

#[derive(Deserialize)]
struct SearchParams {
    #[serde(default)]
    q: String,
    limit: Option<usize>,
}

async fn search_encyclopedia(State(st): State<AppState>, Query(params): Query<SearchParams>) -> Response {
    let limit = params.limit.unwrap_or(24);
    match st
        .ask(CompanionQuery::Search { query: params.q, limit })
        .await
    {
        Ok(CompanionReply::Search(dto)) => Json(dto).into_response(),
        Ok(other) => reply_err(other),
        Err(e) => e.into_response(),
    }
}

async fn get_index(State(st): State<AppState>) -> Response {
    match st.ask(CompanionQuery::GetIndex).await {
        Ok(CompanionReply::Index(dto)) => Json(dto).into_response(),
        Ok(other) => reply_err(other),
        Err(e) => e.into_response(),
    }
}

async fn get_topic(State(st): State<AppState>, AxumPath((kind, id)): AxumPath<(String, String)>) -> Response {
    match st.ask(CompanionQuery::GetTopic { kind, id }).await {
        Ok(CompanionReply::Page(dto)) => Json(dto).into_response(),
        Ok(other) => reply_err(other),
        Err(e) => e.into_response(),
    }
}

#[derive(Deserialize)]
struct PlateParams {
    size: Option<usize>,
}

async fn get_plate(
    State(st): State<AppState>,
    AxumPath(file): AxumPath<String>,
    Query(params): Query<PlateParams>,
) -> Response {
    let raw_id = file.strip_suffix(".png").unwrap_or(&file);
    let Ok(lineage_id) = raw_id.parse::<u32>() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(ApiError::bad_request("invalid_lineage_id", format!("invalid plate id {file:?}"))),
        )
            .into_response();
    };
    let size = params.size.unwrap_or(256);
    match st.ask(CompanionQuery::GetPlate { lineage_id, size }).await {
        Ok(CompanionReply::PlatePng(bytes)) => (
            [
                (header::CONTENT_TYPE, HeaderValue::from_static("image/png")),
                (header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=120")),
            ],
            bytes,
        )
            .into_response(),
        Ok(other) => reply_err(other),
        Err(e) => e.into_response(),
    }
}

async fn get_tree(State(st): State<AppState>) -> Response {
    match st.ask(CompanionQuery::GetTree).await {
        Ok(CompanionReply::Tree(dto)) => Json(dto).into_response(),
        Ok(other) => reply_err(other),
        Err(e) => e.into_response(),
    }
}

async fn get_knobs(State(st): State<AppState>) -> Response {
    match st.ask(CompanionQuery::GetKnobs).await {
        Ok(CompanionReply::Knobs(dto)) => Json(dto).into_response(),
        Ok(other) => reply_err(other),
        Err(e) => e.into_response(),
    }
}

async fn post_knob(State(st): State<AppState>, Json(req): Json<KnobUpdateReq>) -> Response {
    match st.ask(CompanionQuery::SetKnob(req)).await {
        Ok(CompanionReply::KnobUpdated(res)) => Json(res).into_response(),
        Ok(other) => reply_err(other),
        Err(e) => e.into_response(),
    }
}

async fn post_command(State(st): State<AppState>, Json(req): Json<CommandReq>) -> Response {
    match st.ask(CompanionQuery::RunCommand(req)).await {
        Ok(CompanionReply::CommandDone(res)) => Json(res).into_response(),
        Ok(other) => reply_err(other),
        Err(e) => e.into_response(),
    }
}

async fn get_events(State(st): State<AppState>) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let rx = st.events_rx.clone();
    let stream = stream::unfold((rx, true), |(mut rx, first)| async move {
        if first {
            let initial = rx.borrow_and_update().clone();
            if let Some(dto) = initial
                && let Ok(json) = serde_json::to_string(&dto)
            {
                return Some((Ok(Event::default().event("state").data(json)), (rx, false)));
            }
        }
        loop {
            if rx.changed().await.is_err() {
                return None;
            }
            let next = rx.borrow_and_update().clone();
            if let Some(dto) = next
                && let Ok(json) = serde_json::to_string(&dto)
            {
                return Some((Ok(Event::default().event("state").data(json)), (rx, false)));
            }
        }
    });
    Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)).text("keepalive"))
}
