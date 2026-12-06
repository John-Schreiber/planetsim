//! Forecast fans: for each vital sign, the recent past (amber) and the
//! ensemble's possible futures (sage): every branch as a faint line, the
//! middle half and the full spread as bands, and the median. Time runs left
//! to right with "now" in the middle; the window spans one horizon back and
//! one forward.
//!
//! The same curves are drawn small as sparklines (the past, the median and
//! the full spread), which the FORECAST window shows until it is clicked
//! open into the fans.

use sim_lore::forecast::{Forecast, Probe, SERIES};

use crate::ui::raster::{Raster, Rgb};

pub const FAN_W: u32 = 300;
pub const ROW_H: u32 = 52;
/// Series shown, as indices into `sim_lore::forecast::SERIES`.
pub const ROWS: [usize; 4] = [0, 1, 2, 3];
pub const FAN_H: u32 = ROW_H * ROWS.len() as u32;

// Colours from the theme (app/assets/theme.toml).
fn past_ink() -> Rgb {
    crate::ui::theme::get().bright.rgb()
}
fn future_ink() -> Rgb {
    crate::ui::theme::get().future.rgb()
}
fn grid_ink() -> Rgb {
    crate::ui::theme::get().line.rgb()
}
fn now_mark() -> Rgb {
    crate::ui::theme::get().dim.rgb()
}

/// What the panel prints beside each row.
#[derive(Clone, Copy, Debug, Default)]
pub struct RowLabel {
    pub now: f64,
    /// Median and spread at the horizon, if a forecast exists.
    pub ahead: Option<[f64; 3]>,
}

/// Sparklines: the same rows, small (`draw`'s second image), for the
/// FORECAST window's compact view.
pub const SPARK_W: u32 = 150;
pub const SPARK_H: u32 = 20;
pub const SPARKS_H: u32 = SPARK_H * ROWS.len() as u32;

/// One row's curves, in plotted units (logs for log series).
struct Curves {
    /// The past, then now: (time, value).
    past: Vec<(f64, f64)>,
    /// Quantile bands of the futures: time, [min, q25, median, q75, max].
    bands: Vec<(f64, [f64; 5])>,
    /// Every future: (time, value).
    branches: Vec<Vec<(f64, f64)>>,
    now_t: f64,
    lo: f64,
    hi: f64,
}

/// Draw `c` into rows `top .. top + height` of `r`, over times
/// `t0 .. t0 + span`. `full` adds the frame, the branches and the inner
/// band; a sparkline has the past, the median and the full spread.
fn plot(r: &mut Raster, c: &Curves, top: f32, height: f32, t0: f64, span: f64, full: bool) {
    let w = r.w as f64;
    let x_of = |t: f64| ((t - t0) / span * (w - 1.0)) as f32;
    let y_of = |v: f64| top + ((c.hi - v) / (c.hi - c.lo).max(1e-12)) as f32 * height;
    if full {
        r.hline(0, r.w as i32 - 1, (top + height + 2.0) as i32, 1, grid_ink(), 1.0);
    }
    r.vline(x_of(c.now_t) as i32, top as i32, (top + height) as i32, now_mark(), if full { 0.8 } else { 0.45 });
    // Spread bands, column by column between samples.
    for win in c.bands.windows(2) {
        let ((ta, a), (tb, b)) = (win[0], win[1]);
        let (xa, xb) = (x_of(ta), x_of(tb));
        for x in xa.ceil() as i32..=xb.floor() as i32 {
            let s = ((x as f32 - xa) / (xb - xa).max(1e-6)) as f64;
            let lerp = |i: usize| a[i] + (b[i] - a[i]) * s;
            r.vline(x, y_of(lerp(4)) as i32, y_of(lerp(0)) as i32, future_ink(), if full { 0.14 } else { 0.2 });
            if full {
                r.vline(x, y_of(lerp(3)) as i32, y_of(lerp(1)) as i32, future_ink(), 0.22);
            }
        }
    }
    if full {
        for b in &c.branches {
            for win in b.windows(2) {
                r.line(x_of(win[0].0), y_of(win[0].1), x_of(win[1].0), y_of(win[1].1), future_ink(), 0.35);
            }
        }
    }
    for win in c.bands.windows(2) {
        r.line(x_of(win[0].0), y_of(win[0].1[2]), x_of(win[1].0), y_of(win[1].1[2]), future_ink(), 1.0);
    }
    // The past, on top.
    for win in c.past.windows(2) {
        r.line(x_of(win[0].0), y_of(win[0].1), x_of(win[1].0), y_of(win[1].1), past_ink(), 1.0);
    }
}

/// The fans (`FAN_W` × `FAN_H`), the sparklines (`SPARK_W` × `SPARKS_H`),
/// both RGBA, and the numbers beside each row.
pub fn draw(history: &[Probe], forecast: Option<&Forecast>, now: Probe, horizon_myr: f64) -> (Vec<u8>, Vec<u8>, Vec<RowLabel>) {
    let mut fans = Raster::new(FAN_W as usize, FAN_H as usize);
    let mut sparks = Raster::new(SPARK_W as usize, SPARKS_H as usize);
    let t0 = now.time_myr - horizon_myr;
    let span = 2.0 * horizon_myr;
    let mut labels = Vec::new();

    for (row, &k) in ROWS.iter().enumerate() {
        let series = &SERIES[k];
        let plotted = |v: f64| if series.log { v.max(1e-6).ln() } else { v };
        let f = |p: &Probe| plotted((series.get)(p));
        let mut past: Vec<(f64, f64)> = history.iter().filter(|p| p.time_myr >= t0).map(|p| (p.time_myr, f(p))).collect();
        past.push((now.time_myr, f(&now)));
        let raw_bands = forecast.map(|fc| fc.bands(series.get)).unwrap_or_default();
        let bands: Vec<(f64, [f64; 5])> = raw_bands.iter().map(|(t, b)| (*t, b.map(plotted))).collect();
        let branches: Vec<Vec<(f64, f64)>> =
            forecast.map(|fc| fc.branches.iter().map(|b| b.iter().map(|p| (p.time_myr, f(p))).collect()).collect()).unwrap_or_default();
        // Vertical range over everything shown, padded.
        let all = past.iter().chain(branches.iter().flatten()).map(|x| x.1);
        let (lo, hi) = all.fold((f(&now), f(&now)), |(lo, hi), v| (lo.min(v), hi.max(v)));
        let pad = ((hi - lo) * 0.12).max(if series.log { 0.05 } else { 1e-3 * hi.abs().max(1.0) });
        let curves = Curves { past, bands, branches, now_t: now.time_myr, lo: lo - pad, hi: hi + pad };
        plot(&mut fans, &curves, (row as u32 * ROW_H) as f32 + 2.0, ROW_H as f32 - 5.0, t0, span, true);
        plot(&mut sparks, &curves, (row as u32 * SPARK_H) as f32 + 2.0, SPARK_H as f32 - 4.0, t0, span, false);

        let ahead = raw_bands.last().map(|(_, b)| [b[2], b[0], b[4]]);
        labels.push(RowLabel { now: (series.get)(&now), ahead });
    }
    (fans.px, sparks.px, labels)
}
