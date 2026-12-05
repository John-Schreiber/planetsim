# Overnight status

Each wakeup adds a dated entry below. Wakeups run at 00:25, 05:30, then every 5 h 05 m.

## 2026-12-05 00:20 (planetsim-43)

- Commits now sign with the agent key `~/.ssh/planetsim-agent` (repo-local config). It isn't on GitHub yet, so pushed commits show Unverified there. See the `gh` commands from the 22:30 chat.
- Open sessions: only planetsim-6e (formerly 81). It owns `life` and is working on procedural evolution phase 1 (capability tags and per-world capability traits). Plates-as-data is committed as aba911e. It got the wakeup.
- Sessions e9, 00, 70, 81 and 85 from last night have ended.
- Branches ahead of master: life (1), lighting (3), opt-plan (1), sea-sky (1), surface4 (1).
- 00:35: two more sessions came back. planetsim-b8 (formerly 85) is on `light`, light-weather-water phase 0: air-filtered sunlight and a sky table at binding 11. Nothing is committed yet. Next it will price this against master, then start phase 1 (horizon shadows). It will rebase onto `shade` (binding 10) when that lands. planetsim-5a (formerly 70) is committing and merging `shade` to master: one 4-noise texture loop for the globe's mottle, crowns and snow line and for the sea's warps, saving 0.5–0.9 ms GPU at 4K (benched).
- 6e finished: `life` is at 1817f0c (signed) with procedural evolution phase 1: capability tags, per-world capability traits, and tests that keep the Luau tags in sync. It's not merged. Phases 2–4 are in docs/procedural-evolution.md.
- 5a finished: `shade` (daf6293, signed). The owner said merge; 5a set aside only effects.rs, fast-forwarded master and reapplied it. Now in master.
- ~00:50, with the owner: backup ref refs/backup/wip-2026-12-05. Master's uncommitted work was committed in four signed commits (one-source rule, docs book, shader tests, plan doc + scenarios). `shade` (by 5a) and `life` were merged. Build and all tests pass. sea-sky, surface4, lighting and opt-plan were already in master. New to-dos 23–27 (moon, horizon aliasing, camera/W A R S, save/load scenario menu, UI review). The to-do list was reviewed into three tracks (48959b9).
- Bench hold committed as a1495ad: `cargo-queue.ps1 -Hold <label> -- <cmd>` and `-Status`. Tested on real jobs: queued builds wait, a killed holder's or timed-out hold gets cleared. bench-frame.ps1 holds only while measuring and wasn't run end to end. Between about 00:39 and 00:40, a parse bug made queued jobs fail at once; rerunning fixes it.
- To-dos 28–31 were added: coast waterlines and tides, river salinity and nutrients by physics, better stand-ins for life, flow and impacts, and LoD as an optimization.
- ~01:05: tracks assigned to idle sessions instead of starting new agents. FEATURE = planetsim-6e (26 → 27 write-up → 25 after light). OPTIMIZATION = planetsim-5a (17 → optimization plan → 16, 15 → 31 after light). LIGHT = planetsim-b8. The wakeup chain merges finished steps, runs the checks and makes a play build. 

- ~01:30: owner asked for work through 06:00 Mon 2026-12-07, recovering after usage resets. It is now an hourly check (at :17 past, up to ~30 min late): it nudges idle track sessions, merges ready commits, runs checks, and makes a play build at most every 5 h. A Monday wrap-up at 05:20 writes a summary at the top of this file and makes a fresh play build. `light` merged (a55e82d); the window title shows the run name (PLANETSIM_RUN). The "broken build" was missing-DLL dialogs from my direct starts of the fast exe; the code was fine.

- ~02:15: master has light (a55e82d), item 17 cross-platform hash check plus fix (cf0261f), window run names, the biospheres doc, and new rules (no key discards the world; F9 confirms by double tap). All checks pass (24 test groups) and a demo run is clean. **Play build: play/planetsim-f214db4.exe** (docs in play/docs/).

- Sat 05:30: merged `scenario-menu` items 26 (5267f89: save/open menu, discard confirm, F9 double tap, biospheres by scenario, generated-* scenarios, snapshot FORMAT 22) and 27 (5e02949: docs/ui-review.md, 5 owner decisions with defaults). Checks, scenario check and demo pass. 6e is on item 25; 5a is profiling (752a99f not yet reported ready). This session was likely held by a usage limit from about 01:50 to 05:30. Next play build after about 06:30 (5-hour spacing), or Monday 05:20.

- Sat ~05:50: merged opt 752a99f (climate timers). It broke the app build (`Timings` grew a field that simthread.rs builds by hand); fixed in the next commit. Build and all tests pass.

- Sat ~06:05: merged item 25 (3b477d7: controls.toml key table, W A R S walk, mouselook, knobs on Alt, animals on L), opt regrid speedup (ddf8824: L6 step 26.3 → 24.7 ms, bit-identical on Windows; the Linux check was deferred because the 1Password SSH agent is locked), and ui-shell step 1 (66f99e1: README keys generated, checked by a test). Checks, lint and demo pass. A play build is scheduled for 06:50.

- Sat: merged ui-shell step 2 (0becdb8: C flies to the inspected place, Ctrl+1–4 views (Shift+Ctrl stores), Ctrl+Q/F roll, Z levels). Build, app tests and demo pass; not yet tried by hand.

- Sat: merged ui-shell 3a (c5eab6f: a menu bar from menus.toml; every action in a menu with its key; knobs moved off keys into the Knobs menu, by the UI review default for decision 1, and can be put back in controls.toml). Build, app tests and demo pass; clicks not yet tried by hand.

- Sat 06:16: merged ui-shell 3b (4ebf1b9: pause/run and speed as word buttons on the menu bar with the time line; the separate time bar removed). Build, tests and demo pass.

- Sat 06:26: merged ui-shell 3c (23debd1: tool palette; a knobs panel with −/+ and typed values with units, e.g. "400 µbar"; nine knobs; the knob table now lives only in controls.toml). Build, tests and demo pass.

- Sat 06:30: merged ui-shell 3e (db6bff3: roll-up, pin and close buttons in every window title; a Window menu with "show closed panels" and "reset window layout"; opaque panels, panel_alpha 1.0 in theme.toml; resizing not built). Build, tests and demo pass.

- Sat ~06:55: **Play build: play/planetsim-fa1bcbe.exe**. It has the scenario menu, camera controls (W A R S, mouselook, C focus, Ctrl+1–4 views), the menu bar, the knobs panel, window chrome, the key sheet on H, and the climate speedups (L6 step 26.3 → 17.6 ms). All checks and a demo pass.

- Sat ~07:10: merged ui-shell 6b, 5a and 5b (0fab917, 1bcc3d7). Milestones in one row; a telemetry strip along the bottom (telemetry_strip in layout.toml); tools in the left column; a right column with PLACE on top and LIFE/EVENTS tabs. All six UI-review build steps are in. Still open: status line, strip sparklines, resizing, a show/hide list and command palette, rebinding (docs/ui-shell-status.md). 6e is now on DESIGN 30 (stand-ins).

- Sat ~07:20: owner set "one fresh session per task". 6e finishes item 30 and 5a the powf_d cache, then both hand over and stop. After that the hourly check starts one fresh background agent per task, at most two at once (feature and optimization), from the queues in its brief.

- Sat ~07:40: 5a finished: stream-power powers and coast classification run in parallel, bit-identical (f62e887). The patch step is 11.96 → 10.61 ms, and a coast update about 8 → 2 ms. 5a stopped. The first fresh agent is on DESIGN 16 (routing, evolution loop) in .claude/worktrees/opt2. An old locked worktree, .claude/worktrees/agent-a7fd8df0d1a34952e (81c6809), from an earlier session was left untouched.

- 2026-12-05 10:38: merged standins (3a6a3f3, f3e02ac) as 942a5b6; checks pass. Started fresh feature agent on branch standins2 for the rest of DESIGN 30. Opt agent resumed on opt2 after the limit reset.

- 2026-12-05 (docs-pass): plan status, the work queue and every open owner decision (including all the decisions for review below) now live in docs/roadmap.md on branch `docs-pass` (30fe57a, c7fb549); the roadmap is the one list.

- 2026-12-05 10:48: play build play/planetsim-942a5b6.exe (standins merged). Started docs-pass (docs/roadmap.md consolidation) and timescales (docs/timescales.md plan) agents.

- 2026-12-05 12:04: frame pacing (owner: vsync on, unfocused as a switch). Unattended choice: background rate default 30 fps (watchable on a second screen, frees GPU for builds); reverse with PLANETSIM_UNFOCUSED_FPS=full or change the default in main.rs winit_settings.

## Decisions for review

Unattended choices made under the owner's rule (2026-12-05): when in doubt, use an Earth- or design-based default as a setting; if that would be a lot of work, make one clear choice; otherwise document and bypass. Each entry gives the choice, why, and how to reverse it.

- **light (planetsim-b8), phase 0** (details and reversal steps in docs/light-weather-water.md, "Decisions for review"):
  1. Sunlight through the air is normalized to the overhead sun at sea level, so noon colours are unchanged. Reverse: drop `- zenith` in `sun_light` (globe.wgsl).
  2. Physical skylight from the sky table on land and sea (`SKY_FILL = 1.0`) replaces the fixed land-only fill. Reverse: lower `SKY_FILL`.
  3. Sunset softened over `SUN_SOFT = 0.012` rad, with refraction `SUN_REFRACT = 0.01` rad. Reverse: the constants.
  4. Twilight band and lit-mode fill knobs kept, so ground and sky match. Reverse: remove them in both shaders.
  5. The sky table is for an observer at sea level only. Reverse: add an altitude axis.
  6. Horizon sliver fix: `LIMB_SLACK = 2e-4` radii in atmosphere.wgsl. Reverse: 0.
- **opt (planetsim-5a)**, details in docs/perf-baseline.md:
  1. The pre-push cross-platform hook (`scripts/hooks/pre-push`, item 17) is shipped but not turned on. It needs the Linux box over SSH and takes minutes, so the owner chooses. Turn on: `git config core.hooksPath scripts/hooks`; skip once with `git push --no-verify`.
  2. Haze samples measured and kept at 6 (docs/frame-4k.md): 3 would save ~0.45 ms GPU at 4K but put the far horizon 12–17 % off in colour at sunset. Reverse: `AIR_STEPS` in globe.wgsl.
- **scenario-menu (planetsim-6e), item 26** (details and reversal steps in docs/scenario-menu-status.md, "Decisions for review", branch `scenario-menu` a08690f):
  1. A saved scenario holds an exact snapshot (`world.psnap`) as well as maps; it opens exactly on the same build and from its maps with new life on later ones. Reverse: stop writing `snapshot` in `scenario::save`.
  2. Backspace and Enter do nothing now; Restart and New seed are menu buttons with the discard confirm. Reverse: bind them to `ask(..)` in `scenarios.rs` `menu_keys`.
  3. No index-to-key mapping for old saves: other snapshot formats are refused (FORMAT 22), so none can load; the six scenarios were rewritten to `[life] biosphere`. Reverse: a serde alias on `LifeSpec`.
  4. Default biosphere: `Params::default` uses `biospheres::DEFAULT = "modern"`; a manifest without `[life]` gets the first (lifeless). Reverse: those two lines.
  5. Primordial air is the scenario's `"planet.o2" = 0` knob, not code.
  6. No globe thumbnails in the menu (not cheap); left for item 27's menu.
  7. FILES buttons sit in a small window bottom left until item 27's menu bar.
  8. Fixing a typo in earth_import.rs changes the Earth scenarios' generator stamp: scenarios.ps1 rebuilds them once on the next play run (output should match the committed files).
- **scenario-menu (planetsim-6e), item 25** (details and reversal steps in docs/scenario-menu-status.md, "Decisions for review (item 25)"):
  1. Knobs moved to Alt+R C T S P W B V N (Shift still lowers), freeing W A R S for movement. Reverse: the `knob_*` rows in app/assets/controls.toml.
  2. Animals moved from A to L. Reverse: the `animals` row.
  3. No Q/E roll: Q is the tool key and Colemak E sends F (wind). Reverse: new turn actions and rows.
  4. PageUp/PageDown climb and descend. Reverse: the `altitude_*` rows.
  5. Middle-drag freelook stays where you leave it; Z/Home levels it. Reverse: ease back on release in `orbit_camera`.
  6. Left drag blends into looking around from closeness 0.6 (`mouselook_from` in `[camera]`).
  7. Camera feel (sensitivity, invert y, speeds) is in controls.toml; no settings screen yet.
  8. The README key tables are still a hand-written copy of controls.toml; generating them is open.
  3. The Linux half of the cross-platform check for fb8456d (regrid fusion) is deferred. The 1Password SSH agent stopped signing while the owner is away. The change only regroups parallel passes; every value keeps its expression, and the Windows hash proof and tests pass. Reverse: revert fb8456d. To close: run `pwsh scripts/crossplatform.ps1` once the agent is unlocked.
- **ui-shell (planetsim-6e), step 1: key tables** (details in docs/ui-shell-status.md on branch `ui-shell`):
  1. README key tables are generated from app/assets/controls.toml between `<!-- keys: … -->` markers, checked by an app test; `PLANETSIM_BLESS=1` rewrites them. Not build.rs (a build shouldn't write tracked files) or an mdBook include (doesn't work on GitHub). Reverse: remove the markers and the test.
  2. One row per action with the table's labels; the details that were in the old tables moved into prose.
  3. In-game rebinding deferred (43's call).
- **ui-shell (planetsim-6e), step 2: focus, views, roll** (docs/ui-shell-status.md, decisions 4–8):
  4. Focus is C: flies to the inspected place at `focus_altitude` 0.15 radii (~950 km), keeping the heading. Reverse: the `focus` row.
  5. Views: Ctrl+1–4 go, Shift+Ctrl+1–4 store (digits are layers; Shift is the variant). Reverse: the `view_*` rows.
  6. Views last for the session only. Reverse: persist the `Local` in `camera_keys`.
  7. Roll: Ctrl+Q / Ctrl+F (physical Q/E on Colemak), 0.8 rad/s; Home levels it. Reverse: the `roll_*` rows.
  8. Auto-spin pauses while the camera flies to a view.
- **ui-shell (planetsim-6e), step 3a: menu bar** (docs/ui-shell-status.md, decisions 9–14):
  9. Owner decision 1 → default: knobs have no keys; Knobs menu raises/lowers. Reverse: `keys = ["Alt+KeyR"]` etc. on the `knob_*` rows in controls.toml.
  10. Owner decision 2 → default: menu bar; no command palette yet.
  11. A Time menu (pause, slower, faster) until time buttons go on the bar.
  12. Tool items in the menu put the tool on right-click instead of using it.
  13. Quick load from the menu asks the discard confirm; the key keeps its double tap.
  14. A menu press is a one-frame key press for every system.
- **ui-shell (planetsim-6e), step 3b: time on the bar** (decisions 15–16): word buttons (pause/run, slower, faster), not glyphs; the bar keeps the whole time line (fps, seed) until the status line exists. Reverse: `time_label` and the bar's children in menus.rs.
- **ui-shell (planetsim-6e), step 3c: tool palette** (decision 17): the palette stays bottom left until the telemetry strip frees the left column.
- **ui-shell (planetsim-6e), step 3d: knobs panel** (decisions 18–20):
  18. The panel shows the nine nudged knobs (was seven: vigour and nitrogen added). Knob key and step moved onto the `knob_*` rows of controls.toml; SHOWN_KNOBS and main.rs's table removed.
  19. Typed values go through `Params::set_knob_text` (scenario unit parsing); no drag-on-value yet.
  20. The rest of the knob registry is not in the panel or menu yet.
- **ui-shell (planetsim-6e), step 3e: window chrome** (decisions 21–25):
  21. Owner decision 5 → default: opaque panels, `panel_alpha = 1.0` in theme.toml (was 0.86). Reverse: that value.
  22. × on always-shown panels shuts them for the session; Window → show closed panels restores all.
  23. Pin only changes placement order; "stays shown on its key" not built.
  24. No window resizing yet.
  25. Chrome buttons are text (− + pin ×).
- **ui-shell (planetsim-6e), step 6a: key sheet** (decisions 26–27): owner decision 3 → default: no help bar; H opens a centre key sheet. Reverse: `hint_strip = true` in controls.toml.
- **ui-shell (planetsim-6e), step 6b: milestones in one row** (decisions 28–29): the strip is one clipped row that expands on hover; the status line (cursor place, hints) is not built.
- **ui-shell (planetsim-6e), step 5a: telemetry strip** (decisions 30–32): owner decision 4 → default: PLANET, FORECAST, legend, altimeter in a row along the bottom; tool palette and FILES move to the left column. Reverse: `telemetry_strip = false` in app/assets/layout.toml. Legend and altimeter can roll up now.
- **ui-shell (planetsim-6e), step 5b: right column** (decision 33): PLACE on top, LIFE with biosphere/events tabs; LIFE opens on biosphere. Reverse: `life_tab = "events"` in app/assets/layout.toml.
- **standins (planetsim-6e), DESIGN item 30, animal glyphs** (decisions 34–37, docs/standins-status.md): 34. glyphs face the camera, not flat on the ground (flat ones were slivers in low views). 35. glyph size by angle, `GLYPH_ANGLE` 0.016 rad in fauna.rs. 36. specks spawn only in view, `SPECKS_IN_VIEW` 900 × mean density (reverse: `look_near` with reach π). 37. three fixed shapes (herd, flock, shoal); per-lineage body plans open. Flow streaks and impacts not started; handed over in the status doc.
