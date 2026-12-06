//! Telemetry for debugging: once a second the viewer appends one JSON line to
//! `out/viewer.jsonl` (repo root; gitignored) with frame times, how much the
//! viewer rebuilt, the simulation's pace and per-phase cost, the forecast's
//! cost, and the planet's vital signs. Life events are appended as they
//! happen. Read it with any JSON-lines tool, or just `tail`.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::time::Instant;

use bevy::prelude::*;

/// Where the log goes: `<repo>/out/viewer.jsonl`.
fn log_path() -> std::path::PathBuf {
    crate::sim_bridge::simthread::repo_dir("out").join("viewer.jsonl")
}

#[derive(Resource)]
pub struct Telemetry {
    file: Option<File>,
    window_start: Instant,
    frames: u32,
    frame_ms_max: f32,
    /// Counted by the systems that do the work.
    pub reshapes: u32,
    pub reshape_ms: f32,
    pub ui_rebuilds: u32,
    /// Frames over budget (> 20 ms): each one is a visible hitch.
    slow_frames: u32,
    /// Events already written (index into the frame's event list).
    events_seen: usize,
    /// Newest notice id already written.
    notice_seen: u64,
    last_time_myr: f64,
}

impl Default for Telemetry {
    fn default() -> Self {
        let path = log_path();
        let file = std::fs::create_dir_all(path.parent().expect("has parent"))
            .ok()
            .and_then(|_| OpenOptions::new().create(true).append(true).open(&path).ok());
        if let Some(mut f) = file.as_ref() {
            let _ = writeln!(f, "{{\"start\":true,\"pid\":{}}}", std::process::id());
        }
        Telemetry {
            file,
            window_start: Instant::now(),
            frames: 0,
            frame_ms_max: 0.0,
            reshapes: 0,
            reshape_ms: 0.0,
            ui_rebuilds: 0,
            slow_frames: 0,
            events_seen: 0,
            notice_seen: 0,
            last_time_myr: -1.0,
        }
    }
}

fn esc(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

pub fn write_telemetry(mut t: ResMut<Telemetry>, time: Res<Time>, latest: Res<crate::ui::Latest>) {
    t.frames += 1;
    let dt_ms = time.delta_secs() * 1000.0;
    t.frame_ms_max = t.frame_ms_max.max(dt_ms);
    if dt_ms > 20.0 {
        t.slow_frames += 1;
    }
    let Some(f) = &latest.0 else { return };

    // Events as they happen (the frame carries the most recent few; restart
    // detection resets the count).
    if f.time_myr < t.last_time_myr {
        t.events_seen = 0;
    }
    t.last_time_myr = f.time_myr;
    let new_events: Vec<String> = f
        .life
        .events
        .iter()
        .filter(|(time_myr, ..)| *time_myr > 0.0)
        .skip(t.events_seen.min(f.life.events.len()))
        .map(|(time_myr, kind, text, _)| format!("{{\"event\":\"{}\",\"kind\":\"{kind:?}\",\"t_myr\":{time_myr:.2}}}", esc(text)))
        .collect();
    t.events_seen = f.life.events.len();

    let elapsed = t.window_start.elapsed().as_secs_f32();
    let mut lines = new_events;
    for (id, text) in &f.notices {
        if *id > t.notice_seen {
            lines.push(format!("{{\"notice\":\"{}\",\"t_myr\":{:.2}}}", esc(&text.replace('\n', " | ")), f.time_myr));
            t.notice_seen = *id;
        }
    }
    if elapsed >= 1.0 {
        let s = &f.stats;
        let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0;
        let p = &f.step_ms;
        lines.push(format!(
            "{{\"t_myr\":{:.2},\"fps\":{:.1},\"frame_ms_avg\":{:.2},\"frame_ms_max\":{:.1},\"slow_frames\":{},\"reshapes_s\":{:.1},\"reshape_ms_avg\":{:.2},\
             \"ui_rebuilds_s\":{:.1},\"steps_s\":{:.1},\"target_myr_s\":{},\"paused\":{},\
             \"step_ms\":{{\"crust\":{:.2},\"surface\":{:.2},\"isostasy\":{:.2},\"tectonics\":{:.2},\"climate\":{:.2},\"life\":{:.2},\"routing\":{:.2}}},\
             \"forecast_s\":{},\"forecasting\":{},\"temp_c\":{:.2},\"co2_ppm\":{:.1},\"o2_bar\":{:.4},\"sea_level_m\":{:.1},\
             \"land\":{:.4},\"lineages\":{},\"biomass\":{:.3},\"layer\":\"{:?}\"}}",
            f.time_myr,
            t.frames as f32 / elapsed,
            elapsed * 1000.0 / t.frames.max(1) as f32,
            t.frame_ms_max,
            t.slow_frames,
            t.reshapes as f32 / elapsed,
            t.reshape_ms / t.reshapes.max(1) as f32,
            t.ui_rebuilds as f32 / elapsed,
            f.steps_per_sec,
            if f.target_myr_s.is_finite() { format!("{:.3}", f.target_myr_s) } else { "null".into() },
            f.paused,
            ms(p.crust),
            ms(p.surface),
            ms(p.isostasy),
            ms(p.tectonics),
            ms(p.climate),
            ms(p.life),
            ms(p.routing),
            f.forecast_secs.map(|x| format!("{x:.2}")).unwrap_or("null".into()),
            f.forecasting,
            s.global_mean_temp_c,
            f.co2,
            f.life.o2_bar,
            s.sea_level_m,
            s.land_fraction,
            f.life.alive,
            f.life.biomass,
            f.layer,
        ));
        t.window_start = Instant::now();
        t.frames = 0;
        t.frame_ms_max = 0.0;
        t.slow_frames = 0;
        t.reshapes = 0;
        t.reshape_ms = 0.0;
        t.ui_rebuilds = 0;
    }
    if lines.is_empty() {
        return;
    }
    if let Some(file) = t.file.as_mut() {
        for l in lines {
            let _ = writeln!(file, "{l}");
        }
    }
}
