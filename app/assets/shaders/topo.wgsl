// The contour overlay (`app/src/render/topo.rs`): lines of equal real height
// over whatever the layer drew. Prepended to globe.wgsl after the `Globe`
// struct, so `g` is in scope. The `TOPO_*` constants come from `topo.toml`
// and palette.toml's `[contour]` (injected in `topo::wgsl`).
//
// `g.topo`: x ink strength (0 = off), y metres drawn per real metre (the
// relief scale), z line width scale. `g.rungs[i]`: x spacing in metres, y
// how far the set has faded in, z how heavy its lines are. Rust works the
// rungs out once (`topo::spacing`); the altimeter's readout reads the same.

// Coverage (0 … 1) of the lines of one rung at height `h` metres, with the
// height's change per pixel `gh`: a line is the points within half its width
// of a level, measured in pixels, so the width stays the same on the
// screen. Where the lines would lie closer than a few pixels they thin out
// to a faint tint and then vanish, so steep ground and the horizon show no
// moiré and no solid ink.
fn topo_rung(h: f32, gh: f32, interval: f32, width_px: f32) -> f32 {
    let gpx = max(gh, interval * 1e-5);
    let x = h / interval;
    let d_px = abs(x - round(x)) * interval / gpx;
    let line = clamp(0.5 * width_px + 0.5 - d_px, 0.0, 1.0);
    let gap_px = interval / gpx;
    let mean = min(width_px / gap_px, TOPO_CROWD_MEAN) * smoothstep(TOPO_CROWD_LO * 0.35, TOPO_CROWD_LO, gap_px);
    return mix(mean, line, smoothstep(TOPO_CROWD_LO, TOPO_CROWD_HI, gap_px));
}

// The ink for the ground it lies on: dark where the ground is light, pale
// where it is dark (and on the night side), mixed smoothly by the luminance
// under it.
fn topo_ink(under: vec3<f32>) -> vec3<f32> {
    let lum = dot(under, vec3<f32>(0.2126, 0.7152, 0.0722));
    let t = smoothstep(TOPO_INK_DARK_LUM, TOPO_INK_LIGHT_LUM, lum);
    return mix(TOPO_LAND_LIGHT, TOPO_LAND_DARK, t);
}

// The overlay over `rgb` (lit, before the haze). `h_drawn` is the drawn
// height above sea level, metres (the relief scale in it), `land` whether the pixel is
// land and `cell_rgb` the cells' own colour, which is the lake's where the
// sim has a lake: lines are drawn on land only, fading out over lakes and
// stopping at the sea. The height is the still ground's (no waves).
// Call it in uniform control flow: it takes derivatives.
fn topo_overlay(rgb: vec3<f32>, h_drawn: f32, land: bool, cell_rgb: vec3<f32>) -> vec3<f32> {
    let h = h_drawn / max(g.topo.y, 1e-3);
    let gh = length(vec2<f32>(dpdx(h), dpdy(h)));
    var cov = 0.0;
    for (var i = 0; i < 3; i++) {
        let r = g.rungs[i];
        if (r.y > 0.0) {
            let w = (mix(TOPO_THIN_PX, TOPO_HEAVY_PX, r.z)) * g.topo.z;
            let a = mix(TOPO_THIN_ALPHA, TOPO_HEAVY_ALPHA, r.z);
            cov = max(cov, topo_rung(h, gh, r.x, w) * r.y * a);
        }
    }
    let lake = 1.0 - smoothstep(0.015, 0.09, distance(cell_rgb, TOPO_LAKE));
    cov *= select(0.0, 1.0 - lake, land);
    // The coastline, the zero line: crisp, over the rest.
    // It is the edge of the land flag (the drawn coast itself, pixel-refined),
    // so it stays a fixed ~2 px wide whatever the shore's slope; a distance
    // from the height code blew up on flat coastal plains.
    let edge = fwidth(select(0.0, 1.0, land));
    let coast = clamp(edge * 0.5 * TOPO_COAST_PX * g.topo.z, 0.0, 1.0) * TOPO_COAST_ALPHA;
    let ink = topo_ink(rgb);
    return mix(rgb, ink, clamp(max(cov, coast), 0.0, 1.0) * g.topo.x);
}
