# Cell record described once (branch `cell-record`, from 3bfb6dc)

Change 4 of `docs/cleanup-review.md`: the packed record of one cell was laid out by word number in Rust and again in
the shader. No change in behaviour intended.

## Done

- `app/src/sim_bridge/cell_record.rs` holds one table, a row per field: name, format, scale. `CELL_WORDS`, the
  positions, `put` (packing), `get` (CPU reading) and the shader's `cell_<name>(base)` functions follow from it. The
  steps for adding a field are in the module's doc comment.
- `Globe::surface_height_m_at_f64` (globe.rs) was a third reader by word number (words 0, 12, 13). It uses `get` now.
- The wind and temperature ranges are constants beside the table, injected into both ground shaders.
- Tests: fixed words taken from the old packing; no shader source has `cell_data[`; every `CellSample` member is
  divided by the weights. The generated functions are part of the vertex shader that
  `globe_vertex_wesl_validates_all_variants` checks in both variants.

## Checked

- Old and new packing side by side (temporary test, not kept): the same words for 400,000 generated cells, out-of-range
  and NaN values included, and with all optional fields empty. Same speed, 52–57 ms each.
- Bench views, 3840x2160, fast build, two runs each. Largest channel difference of 255 (mean):

  | view | before, two runs | after, two runs | before to after, closest and furthest pair |
  |------|------|------|------|
  | globe | 176 (0.295) | 110 (0.063) | 107 (0.022), 185 (0.335) |
  | land-38km | 13 (0.003) | 50 (0.002) | 19 (0.0004), 33 (0.004) |
  | land-eye | 4 (0.0001) | 1 (0.00002) | 2 (0.00005), 4 (0.0001) |

- Opaque GPU pass, ms, before then after: globe 1.52, 1.53 / 1.55, 1.57; land-38km 6.30, 6.34 / 6.30, 5.76;
  land-eye 21.59, 22.14 / 21.86, 22.32.
- App tests 132 passed, 1 ignored; `lint` and `fast-build` exit 0.

## Open

- Still by hand: `CellSample`, `accum_leaf`, the dividing by weights, the clamps after it, and `VertexOutput`.
- Spare room: 16 bits, the top half of the last word. The precipitation lane of `climate` (8 bits) is packed but no
  shader reads it.
- The height code's 6000 m is written by hand in `globe_vertex.wesl`, `coast.wgsl`, `globe.wgsl`, `globe.rs` and
  `shore.rs`.
- `docs/handoff-viewer-and-life.md` and `docs/port-plan-0c.md` still give old record sizes.
- Not timed in a release build.

## Decisions for review

- `CellSample` and its dividing by weights are not generated: elevation becomes two members, and two fields are gathered
  only for tiles, so generating them would be harder to read than the lines. A test catches a forgotten division.
- Coast noise amplitude is now scaled before it is weighted, not after: at most a rounding difference, and the order
  `globe.rs` already used. To reverse, return the raw number from `cell_coast_amp` and scale it in `accum_leaf`.
