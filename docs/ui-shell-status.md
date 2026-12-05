# UI shell: status (branch `ui-shell`, planetsim-6e)

Work list from planetsim-43, 2026-12-05, in order:

1. README key tables generated from `app/assets/controls.toml`.
2. The rest of DESIGN item 25: focus on selection, bookmarked views,
   roll if cheap. In-game rebinding waits.
3. The menu and window chrome from `docs/ui-review.md`, with its defaults
   for the five owner decisions.
4. DESIGN item 30: better stand-ins for life, then wind and currents, then
   impacts, each priced with `scripts/bench-frame.ps1`.

## What is built

### 1. Key tables from one source

Each README key table sits between `<!-- keys: <section> -->` and
`<!-- end keys -->`. The rows come from `controls.toml`: each `[[key]]`
row has a `section` (or takes the previous row's), and `[[pointer]]` rows
list the mouse inputs. The app test `keys::tests::readme_matches_the_table`
fails when the README differs; `PLANETSIM_BLESS=1` with the same test
rewrites the blocks. It also fails when a section has no block or a block
names no section. The in-game help bar already read the table (item 25).

## Decisions for review

Each: the choice, why, how to reverse it.

1. **A test with a bless switch, not `build.rs` or an mdBook include.**
   The README must read well on GitHub, where includes don't work, and a
   build shouldn't rewrite tracked files. Reverse: drop the markers and the
   test; write the tables by hand.
2. **One row per action** in the README tables, with the table's short
   labels. Details the old hand tables carried (save paths, the 1 Myr/s
   start, fire refused in thin air) moved into the prose around them.
   Reverse: merge rows by `help` group in `section_table`.
3. **In-game rebinding waits** (43's call). The table and its checks are
   the base for it: a rebinding screen writes `controls.toml`.

## Checks

- `cargo test -p app --features dev` (21 tests), lint with no new warnings.
