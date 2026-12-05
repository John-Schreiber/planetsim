---
name: write-docs
description: Where planetsim's documentation lives and how to add to it. Read before adding or renaming a file in docs/ (plans, status notes, handovers), before editing README.md, DESIGN.md or CHANGELOG.md, before writing //! or /// doc comments meant to read well in rustdoc, and before quoting a table, list or id in a doc.
---

# Writing planetsim docs

The docs are one site, built by `pwsh -File scripts/docs.ps1` into
`target/book/index.html` (and into `play/docs/` by every play build):

- **The book (mdBook):** `README.md`, `DESIGN.md`, `CHANGELOG.md` and
  `docs/*.md`, in the order of `docs/SUMMARY.md`. Config: `book.toml`.
- **The API reference (rustdoc):** the crates' `//!` and `///` comments,
  built by `cargo docs` (through the build queue) and copied into the
  book's `api/` folder. Linked from `docs/api.md`.

## Adding a page

1. Write it in `docs/` as Markdown, with one `# Title` line at the top.
2. Add it to `docs/SUMMARY.md` under the right part: **Plans**, **Status
   and handovers** or **Research**. `docs.ps1` fails if a page in `docs/`
   is missing from `SUMMARY.md`, and `book.toml` sets
   `create-missing = false`, so a mistyped entry fails too.
3. Check it: `pwsh -File scripts/docs.ps1 -NoApi` (seconds), or `-Serve` to
   watch it live while writing.

A renamed or removed page needs the same edit in `SUMMARY.md`.

## Root files

`README.md`, `DESIGN.md` and `CHANGELOG.md` stay at the repo root. The
book shows them through one-line wrappers in `docs/` (`{{#include
../DESIGN.md}}`). **Edit the root file, never the wrapper.** Links in the
root files are relative to the root, and the wrappers share their names
(`docs/DESIGN.md`), so a root link like `(DESIGN.md)` still works in the
book.

## One source of truth

The rule in `CLAUDE.md` applies to docs too: don't hand-copy tables, ids,
lists or code into a page. Pull the real file in instead:

- `{{#include ../crates/sim/data/rocks.toml}}` for a whole file,
- `{{#include ../path/file.rs:10:40}}` for a line range, or
  `{{#include ../path/file.rs:anchor}}` with `// ANCHOR: anchor` and
  `// ANCHOR_END: anchor` comments in the source, which survive edits,
- `{{#rustdoc_include ...}}` for Rust that should show only part of a file.

Paths are relative to the page (`docs/`). For a crate's own overview, a
crate can take a Markdown file as its doc with
`#![doc = include_str!("../README.md")]` instead of repeating it in `//!`.

## Doc comments for rustdoc

`cargo docs` documents private items too, so module and function comments
all show up. It should build without warnings. The usual snags:

- Square brackets are read as links: write `\[level\]`, or put the text
  in backticks.
- `<word>` is read as an HTML tag: put it in backticks.
- Command lines and key lists need a code block (four spaces of indent
  or a fenced block), or rustdoc runs them together into one paragraph.
- Link to items with intra-doc links (``[`World::step`]``), not file paths,
  so a broken link warns.
