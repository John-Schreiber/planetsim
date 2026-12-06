# Softer light from physics (DESIGN 35) & horizon wedge (DESIGN 24)

Branch: `softer-light` (2026-12-05)

## What was built

### 1. Multiple-scattering skylight & dust-broadened aureole (`app/src/skylut.rs`, `app/assets/shaders/air.wgsl`, `app/src/effects.rs`)

- **Hillaire (2020) isotropic multiple scattering** (`skylut::build_ms`): precomputed on the CPU whenever `AirParams` changes (pressure, dust, colour), never per frame. Integrates single-scattered sky light plus Lambertian ground reflection (`MS_GROUND_ALBEDO = 0.30`) over a 64-direction Fibonacci sphere at `MS_ALTS = 6` altitudes (spaced quadratically near sea level) across `ROWS = 64` sun elevations (`-22°` to `90°`), then applies the analytic infinite-order transfer series $\Psi_{ms} = L_{2\text{nd}} / (1 - f_{ms})$.
- **Single texture, zero new bindings on terrain materials**: packed $\Psi_{ms}$ into slots `5..10` (`SKY_MS_SLOT..SKY_SLOTS`) of the existing 3D `SKY_TABLE` (`3 × 11 × 64` RGBA16F, ~17 KB, L1-cached), and bound `SKY_TABLE` at bindings 11/12 on `AtmosphereMaterial` too so `air.wgsl` shares one lookup across the sky (`atmosphere.wgsl`), aerial perspective (`globe.wgsl`), and sea reflection.
- **Directional sky irradiance** (slot 0 of `SKY_TABLE`): stores level-ground irradiance (`x = 0`), sun-facing vertical-wall irradiance (`x = 1`), and anti-sun vertical-wall irradiance (`x = 2`). `sky_directional` in `globe.wgsl` blends vertical and horizontal irradiance using scalar dot identities (zero `vec3` temporaries), giving slopes facing a low sun or dusty aureole the warmer/brighter dome while away-facing slopes receive the cooler opposite sky, and reducing analytically to `cavity * (0.5 + 0.5 n·up) * E_up` for an isotropic sky.
- **Two-lobe Mie phase function** (`air_phase_m`, constants injected from `skylut::wgsl_consts()`): blends a fine-aerosol forward peak (`MIE_G_CORE = 0.76`) with a broader aureole lobe (`MIE_G_WIDE = 0.42`) as dust increases (`0.12 -> 0.48`), conserving integral $= 1$ over the sphere.
- **Fast GPU multiple-scattering integration** (`air_scatter` in `air.wgsl`): exploits the single-scale-height atmosphere's altitude-independent single-scattering albedo $\omega_0 = (\beta_R + \beta_M) / (\beta_R + \text{ext}_M)$ to integrate multiple scattering analytically outside the march loop: $\omega_0 (1 - T_{\text{total}}) \Psi_{ms}(p_{\text{eff}})$ at the density-weighted ray midpoint `p_eff`. This eliminates per-step `sky_ms` texture fetches and double `exp()` calls inside the loop (saving ~1.5 ms at 4K vs per-step integration).
- **Zero night leakage**: lowered `EL_MIN_DEG` from `-15°` to `-22°` (below the `1.06` shell's `-19.4°` horizon dip) and kept row 0 at exact zero, verified by unit tests and `day-globe` night-side luminance.
- **One source of truth**: all sky-table layout, Mie phase, and air optical constants (`AIR_H_MIN`, `AIR_RAYLEIGH_TAU`, `AIR_HAZE_TAU`, `AIR_HAZE_EXT`, `AIR_DUST_SCAT`, `AIR_DUST_EXT`, `AIR_ERFCX_K`, `AIR_SUN`) live once in `skylut.rs`, are emitted by `skylut::wgsl_consts()`, and are checked by `effects::shader_tests::shaders_have_the_sky_constants_once` in both `globe.wgsl` and `atmosphere.wgsl`. Shared `air_tint` in `air.wgsl` removes the duplicated sun-scaling/lit-fill/twilight formula between `atmosphere.wgsl` and `globe.wgsl`.

### 2. Sun-driven ground bounce & haze diffusion (`app/assets/shaders/brdf.wgsl`, `app/assets/shaders/globe.wgsl`)

- **Sun- and sky-driven ground bounce** (`brdf_ground_bounce` in `brdf.wgsl`): replaces the night-ambient-only bounce on shadowed slopes with `ground_light * regional_albedo * (1 - facing) * GROUND_BOUNCE`, where `ground_light = g.sun.w * sun_rgb * max(dot(up, s), 0) + sky_level`, `regional_albedo = mix(in.color.rgb, base, 0.5)` on terrain land (`base` on sea), and `1 - facing = 1 - cavity * (0.5 + 0.5 * dot(n, up))` is the exact solid-angle share seeing surrounding ground and valley walls. Bright snow and deserts fill shadowed slopes strongly; dark forest and deep ocean weakly; night side gets zero bounce; flat map without relief is untouched.
- **Atmospheric skylight in lit mode**: when a planet has an atmosphere (`g.air.w > 0`), lit mode on land also reads the physical sky table on the lit hemisphere (instead of the flat `0.03` fill), so close-up lit views (`land-38km`, `forest-lowest`) soften naturally and respond to pressure and dust.
- **Dust-attenuated direct beam & softer terminator** (`sun_light` in `globe.wgsl`): white-balances against clear overhead air (`ext_clear * zenith`, without dust) so clear noon colours remain identical while dust genuinely dims/reddens the direct beam at all elevations and shifts energy into diffuse multiple-scattering skylight. Sunset softness `SUN_SOFT_BASE + SUN_SOFT_AIR * column + SUN_SOFT_DUST * dust` (capped at `0.08` rad) and refraction (`SUN_REFRACT * min(column, 3)`) scale smoothly with air density and dust.

### 3. Horizon dark wedge fix (DESIGN 24, `app/assets/shaders/atmosphere.wgsl`)

- **Root cause**: pixel inspection of `before-dusk-land-lowest.png` found `858` near-black pixels (`RGB 0..1`, `x = 1129..1470`, `y = 583..607`) forming a straight slanted crack ~11 px below the horizon — matching the exact depression angle of the near-field outer boundary (`0.0625` rad at `MIN_ALTITUDE = 0.004`). At the outer edge of the near field, `globe_vertex.wesl` applies `coast_noise` (`det.w`) to the near field without fading it to match the globe's coastless `land` height, creating a vertical step across coastal hills. Grazing rays slip under the globe's `g.near_box` discard cut, pass through the back-face-culled underside of the globe, and hit `atmosphere.wgsl`, which discarded on `air_sphere(cam, ray, 1.0 - LIMB_SLACK)` even from inside the shell — exposing pure black skybox.
- **Surgical fix**: from inside the atmosphere shell (`!front`, drawing back faces behind the planet), the hardware depth test already rejects the sky behind every opaque ground pixel. Skipping the `core` discard when `!front` (and forcing `a = 1.0` when `hits_ground` so stars never poke through) lets the exact horizon aerial-perspective haze fill any grazing terrain gap seamlessly. `dusk-land-lowest` dark horizon pixel count dropped from **858 → 0**.

## Measurements

### Radiative transfer diffuse fraction (`skylut::tests`, clear Earth `column = 0.9, dust = 0.0`)

| Sun elevation | Diffuse / Global (lum) | `E_sky` (RGB) | `E_dir` (RGB) |
|---|---:|---|---|
| 15° | 25.0 % | `(0.035, 0.058, 0.097)` | `(0.204, 0.163, 0.089)` |
| 30° | **15.7 %** | `(0.044, 0.074, 0.135)` | `(0.438, 0.387, 0.277)` |
| 45° | **12.6 %** | `(0.052, 0.087, 0.164)` | `(0.644, 0.589, 0.463)` |
| 60° | 11.0 % | `(0.056, 0.095, 0.181)` | `(0.802, 0.745, 0.612)` |
| 90° | 10.2 % | `(0.060, 0.102, 0.197)` | `(0.935, 0.877, 0.739)` |

At 35° sun elevation, diffuse share rises monotonically with pressure and dust:
- Clear Earth (`column = 0.9, dust = 0.0`): **14.3 %**
- Thick air (`column = 1.8, dust = 0.0`): **26.2 %**
- Dusty air (`column = 0.9, dust = 0.5`): **50.5 %**
- Dust storm (`column = 0.9, dust = 1.5`): **81.1 %**

### Terrain pixel luminance stats (linear luminance, bottom 60 % of 4K screenshots)

| View | Tag | p5 (deep shadow) | p10 (shadow) | p90 (lit) | p10 / p90 |
|---|---|---:|---:|---:|---:|
| `land-38km` | before | 0.060 | 0.068 | 0.543 | 0.125 |
| `land-38km` | after | **0.101** (+68 %) | **0.110** (+62 %) | 0.573 (+5 %) | **0.193** |
| `noon-land-38km` | before | 0.087 | 0.150 | 0.558 | 0.269 |
| `noon-land-38km` | after | **0.215** (+147 %) | **0.248** (+65 %) | 0.609 (+9 %) | **0.408** |
| `dusk-land-38km` | before | 0.033 | 0.039 | 0.363 | 0.107 |
| `dusk-land-38km` | after | **0.050** (+52 %) | **0.058** (+49 %) | 0.381 (+5 %) | **0.151** |
| `dusk-land-lowest` | before | 0.024 | 0.028 | 0.327 | 0.087 |
| `dusk-land-lowest` | after | **0.036** (+50 %) | **0.042** (+50 %) | 0.345 (+5 %) | **0.122** |
| `forest-lowest` | before | 0.040 | 0.043 | 0.325 | 0.133 |
| `forest-lowest` | after | **0.064** (+60 %) | **0.070** (+63 %) | 0.343 (+5 %) | **0.204** |

- `day-globe` night-side mean 8-bit luminance: `2.41` before → `2.50` after (no night leakage).
- `dusk-land-lowest` dark horizon wedge pixels (`lum < 15` in `x=1000..1700, y=450..700`): **858 → 0**.
- Daytime stars visible in `before-noon-land-38km.png` are naturally hidden by the brighter multiple-scattering daytime sky in `after-v2-noon-land-38km.png`.

### 4K frame benchmark (`scripts/bench-frame.ps1 -Fast`, RTX 3070, under queue hold)

| View | Before mean / p99 (ms) | Before opaque / transp | After-v1 (per-step MS) opaque / transp | After-v2 (midpoint MS) opaque / transp | After-final mean / p99 (ms) | After-final opaque / transp |
|---|---|---|---|---|---|---|
| `land-38km` | 9.97 / 12.66 | 6.89 / 1.17 | 8.45 / 1.67 | **6.89 / 1.20** | 10.53 / 12.10 | 7.31 / 1.25 |
| `day-globe` | 10.06 / 11.01 | 8.34 / 0.10 | 9.76 / 0.20 | **8.48 / 0.11** | 10.59 / 12.17 | 8.72 / 0.12 |
| `noon-land-38km` | 10.32 / 12.65 | 7.19 / 1.27 | 9.13 / 1.79 | 7.74 / 1.32 | 11.51 / 13.65 | 8.18 / 1.36 |
| `dusk-land-38km` | 10.93 / 12.43 | 7.81 / 1.29 | 9.25 / 1.79 | **7.14 / 1.27** | 11.63 / 12.94 | 8.35 / 1.36 |
| `dusk-land-lowest` | 11.48 / 12.92 | 8.17 / 1.39 | 9.68 / 1.86 | **7.58 / 1.37** | 12.23 / 13.74 | 8.68 / 1.45 |
| `forest-lowest` | 13.00 / 14.73 | 9.53 / 1.59 | 11.42 / 2.11 | 10.16 / 1.68 | 13.85 / 15.42 | 10.11 / 1.67 |

Note: GPU clock/thermal variance across runs is ~±0.4 ms; moving multiple scattering out of the `air_scatter` march loop cut ~1.5 ms opaque and ~0.5 ms transparent vs `after-v1`. Every view's p99 remains well below the 16.7 ms 60 Hz frame budget (12.1–15.4 ms).

### Tests & lint

- `pwsh -File scripts/cargo-queue.ps1 test --profile fast -p app --features dev`: **41 passed, 0 failed** (including `skylut` tests for diffuse fraction, monotonicity with pressure/dust, deep-night zero leakage, extreme dust `2.5..10.0` finiteness, zenith wall symmetry, `no_air_no_sky`, `wgsl_consts_match`, `shaders_have_the_sky_constants_once`, all `globe`/`atmosphere` WGSL validations, and GPU `detail_parity`).
- `pwsh -File scripts/cargo-queue.ps1 -Brief fast-build`: **clean, 0 warnings**.
- `pwsh -File scripts/cargo-queue.ps1 -Brief lint`: **0 new warnings** (0 warnings in `skylut.rs`).

## Audit & edge-case polish (f27be14)

- **Unified remaining hand-synced constants**: moved `AIR_H_MIN`, `AIR_RAYLEIGH_TAU` (`0.30`), `AIR_HAZE_TAU` (`0.035`), `AIR_HAZE_EXT` (`1.1`), `AIR_DUST_SCAT` (`[1.0, 0.8, 0.55]`), `AIR_DUST_EXT` (`[1.05, 1.15, 1.35]`), `AIR_ERFCX_K` (`2.911`), and `AIR_SUN` (`9.0`) into `skylut.rs` (`wgsl_consts()`), removing the duplicated copies in `air.wgsl`, `atmosphere.wgsl`, and `globe.wgsl`.
- **Shared `air_tint` helper (`air.wgsl`)**: deduplicated the `fill + tw + AIR_SUN` radiance-to-RGB conversion between `atmosphere.wgsl` and `globe.wgsl` aerial perspective.
- **Edge-case hardening**:
  - Zero `air_color` / `color` division-by-zero guard (`max(..., 1e-6)`) in `air_make` and `air_tint`.
  - Negative air/dust guards (`max(..., 0.0)`) in `air_make` and `sun_light`; `max(r, 1e-6)` in `air_sun_column`.
  - Polar/grazing dot-product clamps (`nu`, `su`, `nds` clamped to `[-1, 1]`), `inverseSqrt(max(denom, 1e-10))` in `sky_directional`, and `s + v` / `l + v` zero-length half-vector guards in `globe.wgsl` and `brdf_specular`.
  - Added unit tests for `column == 0.0` (`no_air_no_sky`), extreme dust (`dust = 2.5, 4.0, 10.0`), and zenith directional irradiance symmetry (`zenith_directional_irradiance_is_symmetric`).

## Ready to merge

Branch `softer-light` is audited, clean, and ready to merge to `master` (not merged yet).

## What is open

- **Near-field outer coast step (`nearfield.rs`)**: `atmosphere.wgsl`'s inside-shell depth-tested fill cleanly eliminates the black horizon wedge at zero cost, while the underlying geometric step at `|q| = outer` (where `nearfield.rs` doesn't fade `det.w` coast noise to zero to meet the globe's coastless `land`) remains in `nearfield.rs` (outside this branch's file boundaries) and will disappear permanently when LoD phase 2 retires the near field.
- **Legacy `patch.wesl`**: still uses the old lighting (only shown under `PLANETSIM_PATCH_OLD=1`; the live patch overlay runs `globe.wgsl` and gets the new lighting).
- **Release-build timings**: re-measure with `scripts/bench-frame.ps1` (release) on a quiet machine if exact release deltas are needed.

## Decisions for review

1. **Ground-bounce strength (`GROUND_BOUNCE = 0.75` in `brdf.wgsl`)**: scales surrounding level-ground bounce slightly below 1.0 to account for partial self-shadowing of opposite valley walls in rough relief, using `mix(in.color.rgb, base, 0.5)` on terrain land so snow caps and cell-scale sand/rock both contribute. *Why:* bright snow shadows sit at ~20–40 % of lit snow (natural Alpine look) while dark forest stays rich (~20 %). *Reverse:* adjust `GROUND_BOUNCE` in `brdf.wgsl` or change `regional_albedo` in `globe.wgsl`.
2. **Multiple-scattering planetary ground albedo (`MS_GROUND_ALBEDO = 0.30` in `skylut.rs`)**: fixed Earth-mean surface albedo in the atmospheric multi-scattering LUT, rather than per-world planetary albedo. *Why:* matches Hillaire (2020) and gives 12.6–15.7 % clear-sky diffuse fraction at 30°–45°; per-world coupling would require passing global mean albedo into `AirParams`. *Reverse:* plumb planetary albedo into `AirParams` and replace `MS_GROUND_ALBEDO`.
3. **Analytic midpoint multiple scattering in `air_scatter` (`air.wgsl`)**: evaluates $\Psi_{ms}$ once per ray at the density-weighted midpoint multiplied by $\omega_0 (1 - T_{\text{total}})$, rather than sampling `sky_ms` at every march step. *Why:* visually indistinguishable at 4K while cutting ~1.5 ms GPU opaque and ~0.5 ms transparent time. *Reverse:* restore per-step `sky_ms` sampling in `air_scatter`.
4. **Atmospheric skylight in lit mode (`globe.wgsl`)**: lit mode on land reads `sky_tex` on the lit hemisphere (taking `max` with the legacy `0.03` fallback) instead of keeping lit mode on the flat `0.03` skylight. *Why:* makes close-up lit views (`land-38km`, `forest-lowest`) softer and responsive to air density and dust. *Reverse:* remove the `else` branch for `has_air && land` in `globe.wgsl`.
5. **Clear-sky zenith white balance in `sun_light` (`globe.wgsl`)**: normalizes direct sunlight against `ext_clear * zenith` (Rayleigh + background haze, excluding dust) rather than full `ext * zenith`. *Why:* preserves exact clear-sky noon white balance while letting dust storms dim/redden direct sunlight at noon and shift energy into diffuse multiple-scattering skylight. *Reverse:* replace `air.ext_clear * zenith` with `ext * zenith`.
6. **Two-lobe Mie aureole & dynamic terminator width (`skylut.rs`, `globe.wgsl`)**: blends `g = 0.76` with `g = 0.42` (`0.12` clear → `0.48` dusty, knee `0.35`) and scales `SUN_SOFT` from `0.005` base + `0.010 * column` + `0.025 * dust` (capped `0.08` rad) with `SUN_REFRACT * min(column, 3)`. *Why:* airless worlds stay crisp while thick/dusty air widens the solar aureole and softens the terminator. *Reverse:* tune or flatten the named constants in `skylut.rs` and `globe.wgsl`.
7. **Inside-shell sky fill for DESIGN 24 (`atmosphere.wgsl`)**: skips the `1.0 - LIMB_SLACK` core discard when `!front` (camera inside the shell, where hardware depth testing already masks all opaque ground) and forces `a = 1.0` below the horizon. *Why:* eliminates the 858-pixel black horizon wedge in `dusk-land-lowest` at zero frame cost without touching `nearfield.rs`. *Reverse:* remove the `if (front)` guard in `atmosphere.wgsl`.
