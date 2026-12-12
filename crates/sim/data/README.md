# Lexicon data

`adjectives.toml` holds the Latin descriptive adjectives used for species
epithets and field-guide prose (DESIGN.md, "Planned: scientific names,
milestones and an interactive tree", part 2). The schema is documented in
the file's header comment. `tests/adjectives.rs` checks it.

`habitus.toml` maps those adjectives to stand parameters (crown shape,
spacing, gloss, layer ...) for forests and grasslands
(`docs/deprecated/procedural-vegetation.md`, part A2; `src/stand.rs`). It is
original work. `tests/habitus.rs` checks that it covers every adjective.

`roots.toml` holds the name parts for genus, class, family, order, era
and body-plan names (`src/names.rs`): 79 Greek and Latin combining forms
with their dictionary words and themes, 29 genus endings with gender and
register, and 12 body-plan prefixes. Until data-tables plan step D they
were Rust literals. `tests/roots.rs` checks the schema and pins a
fingerprint of the names they produce. Parts are hashed by position, so
new entries go at the end of their array.

### Provenance of `roots.toml`

The roots and endings are common Greek and Latin dictionary words and
standard combining forms of scientific nomenclature (*-coccus*, *-idae*,
*-aceae*), chosen by hand. Single words, their meanings and these
word-building conventions are facts. Every gloss was written for the
project. Unlike `adjectives.toml`, these parts have **not** yet been
checked word by word against the public-domain sources below, and the file
has no `src` field. That check, and adding `src`, are still to do. The
Greek lemmas are transliterated (*kryos*, *phos*) without accents.

`epithets.toml` holds the word lists the namer draws species epithets
from, keyed by named conditions (`docs/deprecated/data-tables.md`, section E). The
conditions stay in `names::candidates`. `tests/epithets.rs` checks that
every list the code uses exists and that every word is in
`adjectives.toml`. It is original work: a selection and weighting of
lexicon words.

`milestones.toml` lists the milestones of life's history (key, title and
the test that reaches each; `src/milestones.rs`). Saves store a reached
milestone by its position, so rows are only ever added at the end.
`tests/milestones.rs` freezes the key order. It is original work.

## Provenance and licence

Single words and their meanings are facts. Compiled lists and their
definition text are not, so this lexicon was built only from public-domain
works, and every gloss was written for this file rather than copied.

- Words were chosen by hand. Each one was then checked by a word match
  against the archive.org OCR text of the sources below, looking for any of
  its three Latin forms or its anglicised form (the anglicised form only in
  the English glossaries). `src` lists every source where it was found.
  A match in Lewis & Short may come from a quotation rather than a
  headword, and a match in Coues, Woodward or Kirby & Spence may come from a
  species name. Both still show real Latin and real zoological usage.
- `use` (bot/zoo) comes from which glossaries attest a word. Words found only
  in Lewis & Short were given a `use` by meaning, and are marked
  `# use: editorial` in the file.
- Two words, *cavernicola* and *deserticola*, were not found in any source.
  They are regular Neo-Latin compounds on the classical *-cola* pattern, and
  are cited as `formed`.
- Sources deliberately **not** used as text sources: Stearn's *Botanical
  Latin* (in copyright), and Wikipedia, Wiktionary and the Perseus
  Lewis & Short (CC BY-SA, share-alike).

| id | work | status |
|---|---|---|
| lindley1849 | J. Lindley, *The Elements of Botany*, 6th ed., London: Bradbury & Evans, 1849 (glossary of technical terms). <https://archive.org/details/b29337975> | PD: 1849; author d. 1865 |
| jackson1900 | B. D. Jackson, *A Glossary of Botanic Terms*, London: Duckworth, 1900. <https://archive.org/details/glossaryofbotani00jack> | PD: 1900; author d. 1927 |
| jackson1928 | B. D. Jackson, *A Glossary of Botanic Terms*, 4th ed., London: Duckworth, 1928. <https://archive.org/details/glossaryofbotani1928jack> | PD: author d. 1927 (life+70 expired); US PD since 2024 |
| kirbyspence1826 | W. Kirby & W. Spence, *An Introduction to Entomology*, vol. IV ("Orismology, or Explanation of Terms"), London: Longman, 1826. <https://archive.org/details/b33487339_0004> | PD: 1826; authors d. 1850, 1860 |
| woodward1868 | S. P. Woodward, *A Manual of the Mollusca*, 2nd ed. with appendix by R. Tate, London: Virtue, 1868. <https://archive.org/details/manualofmolluscawood> | PD: 1868; authors d. 1865, 1901 |
| coues1884 | E. Coues, *Key to North American Birds*, 2nd ed., Boston: Estes & Lauriat, 1884. <https://archive.org/details/keytonorthameric00coue_1> | PD: 1884; author d. 1899 |
| lewisshort1879 | C. T. Lewis & C. Short, *A Latin Dictionary*, Oxford: Clarendon Press, 1879 (page-scan OCR). <https://archive.org/details/latindictionaryf00andr> | PD: 1879; authors d. 1904, 1886 |

## Later: geological vocabulary

A sibling `geology.toml` (rocks, landforms, strata, minerals, for names of
places, eras and rock layers) can reuse the same schema: a `[sources]` table
plus an array of entries with forms, gloss, optional `scale`, and `src`, with
its own `group` names. Public-domain sources found while building this
lexicon (located on archive.org, contents not yet checked):

- David Page, *Handbook of Geological Terms and Geology*, Edinburgh and
  London: Blackwood, 1859; 2nd ed. *Handbook of Geological Terms, Geology and
  Physical Geography*, 1865.
  <https://archive.org/details/handbookofgeolog00pageuoft>,
  <https://archive.org/details/handbookofgeolog00pagerich>.
  PD: author d. 1879.
- William Humble, *Dictionary of Geology and Mineralogy*, London, 1840
  (also 1843 and 1860 eds.).
  <https://archive.org/details/ofgeoldictionary00humbrich>,
  <https://archive.org/details/dictionaryofgeologymineralogy>.
  PD: 19th-century publication; author's death date not checked.
- George Roberts, *An Etymological and Explanatory Dictionary of the Terms
  and Language of Geology*, London, 1839.
  <https://archive.org/details/anetymologicala00robegoog>.
  PD: 1839 publication.
- Charles Lyell, *Elements of Geology*, London: Murray, 1838 (6th ed. 1865),
  and *The Student's Elements of Geology*, 1871. Both have glossaries.
  <https://archive.org/details/elementsgeology03lyelgoog>,
  <https://archive.org/details/studentselements00lyel>.
  PD: author d. 1875.
- Lewis & Short (above) covers the classical Latin rock and landform words
  (*saxum, lapis, rupes, mons, vallis, stratum*).

`biospheres.toml` holds the starting biospheres (founder lineages) that
`Evolution::seed` plants on a new planet (data-tables plan step G;
`src/biospheres.rs`; docs/biospheres.md). Scenarios choose one by key
(`[life] biosphere`); a manifest without `[life]` gets the first.
Innovations are named by their
`traits.toml` slug. `tests/biospheres.rs` checks it against the founders
that used to be written in Rust.

`bodies.toml` holds the specimen plates' body plans and trait marks
(`src/bodies.rs`, `src/plate.rs`): which drawing frame a lineage gets from
its kind, habitat, traits and form, with which parameter ranges, and what
each trait adds to the drawing. The header documents every field; frames
and marks are listed in `bodies.rs`. Plates only: the simulation never
reads it. A world adds plans and marks of its own from
`rules/bodies.luau`. Original work.

`capabilities.toml` holds the capabilities traits provide and need
(`src/traits.rs`, `capabilities()`; docs/deprecated/procedural-evolution.md): a
need is met by any trait providing it. The rules get the file as
`ctx.capabilities`: `rules/life.luau` grows each world's own ways to
provide one from `grow`, and `rules/bodies.luau` draws them with `marks`.
Original work.

`traits.toml` holds the traits (innovations) lineages evolve, lose and
pass on (`src/traits.rs`; docs/deprecated/life-expansion.md): pressure, gate, what
founding one changes, hooks for the few with Rust mechanisms, and generic
effect channels for the rest. Lineages store traits as bits by row, so
rows are only ever added at the end, and the first 24 have named indices
in Rust. The header comment documents every field. It is original work;
the trait notes were written for the project. A world can add rows of
its own, generated by `rules/life.luau` and checked by
`traits::check_generated`.

`knobs/*.toml` holds the simulation knob registry split by subsystem
(`planet`, `atmosphere`, `ocean`, `surface`, `interior`, `life`,
`generation`, `numerics`). `crates/sim/build.rs` reads those eight files
in fixed order, validates unique keys, category names, and `min <= max`,
and generates `$OUT_DIR/knobs_gen.rs` invoking `knobs!` in `src/knobs.rs`
so compile-time `In<U>` unit and field checks remain intact. That table is
the schema (which knobs exist, their fields, units and ranges). Each row's
`default` is read at run time through `sim_core::data`
(`knobs::data_defaults`, behind `Params::default()`), so a dev build with
`PLANETSIM_DATA` retunes a default without a rebuild; `build.rs` checks
`min <= default <= max`. A new knob still needs Rust (its field). The
Rust values (`Params::rust_defaults`) stay as the fallback, and the test
`knobs::tests::toml_defaults_match_rust_bit_for_bit` keeps the two equal
bit for bit: change both together.
