//! Forecast fans: for each vital sign, the recent past (amber) and the
//! ensemble's possible futures (sage): every branch as a faint line, the
//! middle half and the full spread as bands, and the median. Time runs left
//! to right with "now" in the middle; the window spans one horizon back and
//! one forward.

use sim::forecast::{Forecast, Probe, SERIES};

use crate::raster::{Raster, Rgb};

pub const FAN_W: u32 = 300;
pub const ROW_H: u32 = 52;
/// Series shown, as indices into `sim::forecast::SERIES`.
pub const ROWS: [usize; 4] = [0, 1, 2, 3];
pub const FAN_H: u32 = ROW_H * ROWS.len() as u32;

// Colours from the theme (app/assets/theme.toml).
fn past_ink() -> Rgb {
    crate::theme::get().bright.rgb()
}
fn future_ink() -> Rgb {
    crate::theme::get().future.rgb()
}
fn grid_ink() -> Rgb {
    crate::theme::get().line.rgb()
}
fn now_mark() -> Rgb {
    crate::theme::get().dim.rgb()
}

/// What the panel prints beside each row.
#[derive(Clone, Copy, Debug, Default)]
pub struct RowLabel {
    pub now: f64,
    /// Median and spread at the horizon, if a forecast exists.
    pub ahead: Option<[f64; 3]>,
}

pub fn draw(history: &[Probe], forecast: Option<&Forecast>, now: Probe, horizon_myr: f64) -> (Vec<u8>, Vec<RowLabel>) {
    let mut r = Raster::new(FAN_W as usize, FAN_H as usize);
    let t0 = now.time_myr - horizon_myr;
    let span = 2.0 * horizon_myr;
    let x_of = |t: f64| ((t - t0) / span * (FAN_W as f64 - 1.0)) as f32;
    let mut labels = Vec::new();

    for (row, &k) in ROWS.iter().enumerate() {
        let series = &SERIES[k];
        let f = |p: &Probe| {
            let v = (series.get)(p);
            if series.log { v.max(1e-6).ln() } else { v }
        };
        let past: Vec<&Probe> = history.iter().filter(|p| p.time_myr >= t0).collect();
        let bands = forecast.map(|fc| fc.bands(series.get)).unwrap_or_default();
        // Vertical range over everything shown, padded.
        let mut lo = f(&now);
        let mut hi = lo;
        for p in &past {
            lo = lo.min(f(p));
            hi = hi.max(f(p));
        }
        if let Some(fc) = forecast {
            for b in &fc.branches {
                for p in b {
                    lo = lo.min(f(p));
                    hi = hi.max(f(p));
                }
            }
        }
        let pad = ((hi - lo) * 0.12).max(if series.log { 0.05 } else { 1e-3 * hi.abs().max(1.0) });
        let (lo, hi) = (lo - pad, hi + pad);
        let top = (row as u32 * ROW_H) as f32 + 2.0;
        let height = ROW_H as f32 - 5.0;
        let y_of = |v: f64| top + ((hi - v) / (hi - lo).max(1e-12)) as f32 * height;

        // Row frame and the "now" line.
        r.hline(0, FAN_W as i32 - 1, (top + height + 2.0) as i32, 1, grid_ink(), 1.0);
        r.vline(x_of(now.time_myr) as i32, top as i32, (top + height) as i32, now_mark(), 0.8);

        // Spread bands, column by column between samples.
        let q = |b: &[f64; 5]| b.map(|v| if series.log { v.max(1e-6).ln() } else { v });
        for w in bands.windows(2) {
            let (ta, a) = (w[0].0, q(&w[0].1));
            let (tb, b) = (w[1].0, q(&w[1].1));
            let (xa, xb) = (x_of(ta), x_of(tb));
            for x in xa.ceil() as i32..=xb.floor() as i32 {
                let s = ((x as f32 - xa) / (xb - xa).max(1e-6)) as f64;
                let lerp = |i: usize| a[i] + (b[i] - a[i]) * s;
                r.vline(x, y_of(lerp(4)) as i32, y_of(lerp(0)) as i32, future_ink(), 0.14);
                r.vline(x, y_of(lerp(3)) as i32, y_of(lerp(1)) as i32, future_ink(), 0.22);
            }
        }
        if let Some(fc) = forecast {
            for b in &fc.branches {
                for w in b.windows(2) {
                    r.line(x_of(w[0].time_myr), y_of(f(&w[0])), x_of(w[1].time_myr), y_of(f(&w[1])), future_ink(), 0.35);
                }
            }
        }
        for w in bands.windows(2) {
            let (a, b) = (q(&w[0].1)[2], q(&w[1].1)[2]);
            r.line(x_of(w[0].0), y_of(a), x_of(w[1].0), y_of(b), future_ink(), 1.0);
        }
        // The past, on top.
        let mut pts: Vec<(f32, f32)> = past.iter().map(|p| (x_of(p.time_myr), y_of(f(p)))).collect();
        pts.push((x_of(now.time_myr), y_of(f(&now))));
        for w in pts.windows(2) {
            r.line(w[0].0, w[0].1, w[1].0, w[1].1, past_ink(), 1.0);
        }

        let ahead = forecast.and_then(|fc| fc.bands(series.get).last().map(|(_, b)| [b[2], b[0], b[4]]));
        labels.push(RowLabel { now: (series.get)(&now), ahead });
    }
    (r.px, labels)
}
