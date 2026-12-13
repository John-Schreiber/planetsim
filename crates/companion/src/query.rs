//! Pure simulation-thread query execution and `sim::World` / `sim_lore` mapping.
//!
//! All `sim::World` reads and knob mutations go through [`execute_query`] so the
//! HTTP layer never touches `World` off the sim thread, and headless tests can
//! run the exact same query handler against an in-memory `sim::World`.

use std::sync::LazyLock;

use sim::World;
use sim::evolution::{EventKind, Habitat, ROOT, Rank};
use sim::knobs::{Category, Knob, KnobError, all_knobs};
use sim::milestones::{Test as MilestoneTest, milestones};
use sim::render::lineage_hue;
use sim::traits::bit;
use sim_lore::encyclopedia::{EncyclopediaExt, Page, Rich, Span, Style, Topic};
use sim_lore::plate::PlateExt;
use tokio::sync::oneshot;

use crate::dto::*;

/// Metadata owned by the simulation loop (outside `sim::World`) and exposed in
/// `/api/state`.
#[derive(Clone, Debug, Default)]
pub struct SimMeta {
    pub paused: bool,
    pub pace_bias: f64,
    pub target_myr_s: Option<f64>,
    pub unthrottled: bool,
    pub income_myr: f64,
    pub highlighted_lineage_id: Option<u32>,
    pub inspected_pos: Option<[f64; 3]>,
    pub selected_topic: Option<TopicRefDto>,
}

/// Request sent from an async Axum handler to the sim thread.
pub enum CompanionQuery {
    GetState,
    Search { query: String, limit: usize },
    GetTopic { kind: String, id: String },
    GetPlate { lineage_id: u32, size: usize },
    GetIndex,
    GetTree,
    GetKnobs,
    SetKnob(KnobUpdateReq),
    RunCommand(CommandReq),
}

/// Reply returned from the sim thread to the HTTP handler.
pub enum CompanionReply {
    State(Box<StateDto>),
    Search(SearchResponseDto),
    Page(PageDto),
    PlatePng(Vec<u8>),
    Index(IndexDto),
    Tree(TreeDto),
    Knobs(KnobsResponseDto),
    KnobUpdated(KnobUpdateRes),
    CommandDone(CommandRes),
    BadRequest(ApiError),
    NotFound(ApiError),
}

/// Side-effect for the sim loop / viewer after executing a query.
#[derive(Clone, Debug, PartialEq)]
pub enum CompanionEffect {
    None,
    SetPaused(bool),
    AdjustSpeed(f64),
    SetRange(Option<u32>),
    FocusDir([f64; 3]),
    SelectTopic(TopicRefDto),
    KnobChanged,
}

/// Envelope dispatched across the sim command channel.
pub struct CompanionRequest {
    pub query: CompanionQuery,
    pub reply: oneshot::Sender<CompanionReply>,
}

static DEFAULT_PARAMS: LazyLock<sim::Params> = LazyLock::new(sim::Params::default);

/// Convert a `sim_lore` [`Topic`] into canonical `(kind, id)`.
pub fn topic_to_ref(topic: Topic) -> TopicRefDto {
    let (kind, id) = match topic {
        Topic::Contents => ("index", "contents".to_string()),
        Topic::Species => ("index", "species".to_string()),
        Topic::Taxa => ("index", "taxa".to_string()),
        Topic::Traits => ("index", "traits".to_string()),
        Topic::Glossary => ("index", "glossary".to_string()),
        Topic::Fossils => ("index", "fossils".to_string()),
        Topic::Lineage(n) => ("lineage", n.to_string()),
        Topic::Taxon(t) => ("taxon", t.to_string()),
        Topic::Trait(k) => ("trait", k.to_string()),
        Topic::Word(i) => ("word", i.to_string()),
    };
    TopicRefDto { kind: kind.to_string(), id }
}

/// Parse `(kind, id)` into a `sim_lore` [`Topic`] if applicable.
pub fn parse_lore_topic(kind: &str, id: &str, world: &World) -> Option<Topic> {
    match kind {
        "index" => match id {
            "contents" => Some(Topic::Contents),
            "species" => Some(Topic::Species),
            "taxa" => Some(Topic::Taxa),
            "traits" => Some(Topic::Traits),
            "glossary" => Some(Topic::Glossary),
            "fossils" => Some(Topic::Fossils),
            _ => None,
        },
        "lineage" => id.parse::<u32>().ok().map(Topic::Lineage),
        "taxon" => id.parse::<u32>().ok().map(Topic::Taxon),
        "trait" => {
            if let Ok(k) = id.parse::<u8>() {
                Some(Topic::Trait(k))
            } else {
                world.life.table().iter().position(|t| t.slug == id).map(|k| Topic::Trait(k as u8))
            }
        }
        "word" => id.parse::<u16>().ok().map(Topic::Word),
        _ => None,
    }
}

fn style_name(s: Style) -> &'static str {
    match s {
        Style::Plain => "plain",
        Style::Dim => "dim",
        Style::Living => "living",
        Style::Extinct => "extinct",
        Style::Taxon => "taxon",
        Style::Trait => "trait",
        Style::Word => "word",
        Style::Latin => "latin",
    }
}

fn event_kind_name(k: EventKind) -> &'static str {
    match k {
        EventKind::Innovation => "innovation",
        EventKind::Milestone => "milestone",
        EventKind::Convergence => "convergence",
        EventKind::Loss => "loss",
        EventKind::MassExtinction => "mass_extinction",
    }
}

fn rank_name(r: Rank) -> &'static str {
    match r {
        Rank::Class => "class",
        Rank::Order => "order",
        Rank::Family => "family",
        Rank::Genus => "genus",
    }
}

fn spans_from_rich(rich: &Rich) -> Vec<SpanDto> {
    rich.0.iter().map(span_to_dto).collect()
}

fn span_to_dto(sp: &Span) -> SpanDto {
    let link = sp.link.map(topic_to_ref);
    SpanDto {
        text: sp.text.clone(),
        style: style_name(sp.style).to_string(),
        link_kind: link.as_ref().map(|l| l.kind.clone()),
        link_id: link.map(|l| l.id),
        tip: sp.tip.clone(),
    }
}

fn dir_to_lat_lon_deg(dir: [f64; 3]) -> (f64, f64) {
    let lat = dir[2].clamp(-1.0, 1.0).asin().to_degrees();
    let lon = dir[1].atan2(dir[0]).to_degrees();
    (lat, lon)
}

fn lat_lon_to_dir(lat_deg: f64, lon_deg: f64) -> [f64; 3] {
    let lat = lat_deg.to_radians();
    let lon = lon_deg.to_radians();
    let (slat, clat) = lat.sin_cos();
    let (slon, clon) = lon.sin_cos();
    [clat * clon, clat * slon, slat]
}

fn format_coord(lat_deg: f64, lon_deg: f64) -> String {
    let ns = if lat_deg >= 0.0 { "N" } else { "S" };
    let ew = if lon_deg >= 0.0 { "E" } else { "W" };
    format!("{:.1}°{ns} {:.1}°{ew}", lat_deg.abs(), lon_deg.abs())
}

/// Build [`StateDto`] from `world` and `meta` (shared by `GET /api/state` and SSE ticks).
pub fn build_state_dto(world: &World, meta: &SimMeta) -> StateDto {
    let stats = world.stats();
    let life = &world.life;
    let era = life.current_era();
    let totals = life.totals;

    let inspected_place = meta.inspected_pos.map(|pos| {
        let info = world.inspect_pos(pos);
        let (lat_deg, lon_deg) = dir_to_lat_lon_deg(pos);
        InspectedPlaceDto {
            lat_deg,
            lon_deg,
            coord_label: format_coord(lat_deg, lon_deg),
            elevation_m: info.elevation_m,
            is_land: info.is_land,
            temperature_c: info.temperature_c,
            precip_m_yr: info.precip_m_yr,
            soil_fertility: info.soil_fertility,
            sea_fertility: info.sea_fertility,
            ground_description: info.ground_description,
            era: info.era,
            species: info
                .species
                .into_iter()
                .take(8)
                .map(|sp| InspectedSpeciesDto {
                    node: sp.node,
                    name: sp.name,
                    habitat: match sp.habitat {
                        Habitat::Sea => "sea".to_string(),
                        Habitat::Land => "land".to_string(),
                    },
                    share: sp.share,
                    description: sp.description,
                })
                .collect(),
        }
    });

    let recent_events = life
        .events
        .iter()
        .rev()
        .take(16)
        .rev()
        .map(|e| StateEventDto {
            time_myr: e.time_myr,
            kind: event_kind_name(e.kind).to_string(),
            text: e.text.clone(),
            node: e.node,
        })
        .collect();

    StateDto {
        time_myr: world.time_yr / 1e6,
        era: era.name,
        era_etymology: era.etymology,
        seed: world.seed,
        level: world.level(),
        mean_temp_c: stats.global_mean_temp_c,
        co2_ppm: world.params.climate.co2_ppm(),
        co2_ubar: world.params.climate.co2_ubar.get(),
        o2_bar: world.params.climate.o2_bar.get(),
        ch4_ppm: world.params.climate.ch4_ppm(),
        pressure_bar: world.params.climate.surface_pressure_bar(),
        sea_level_m: stats.sea_level_m,
        land_fraction: stats.land_fraction,
        mean_land_precip_m_yr: stats.mean_land_precip_m_yr,
        biomass: totals.biomass,
        land_biomass: totals.land_biomass,
        species_alive: totals.alive,
        species_ever: life.tree.len(),
        traits_discovered: totals.discovered,
        traits_total: life.table().len(),
        credits: world.ledger.credits,
        income_myr: meta.income_myr,
        paused: meta.paused,
        pace_bias: meta.pace_bias,
        target_myr_s: meta.target_myr_s,
        unthrottled: meta.unthrottled,
        highlighted_lineage_id: meta.highlighted_lineage_id,
        inspected_place,
        selected_topic: meta.selected_topic.clone(),
        milestones_reached: life.reached.len(),
        milestones_total: milestones().len(),
        recent_events,
    }
}

/// Execute a single [`CompanionQuery`] against `world` and `meta`.
pub fn execute_query(world: &mut World, meta: &SimMeta, query: CompanionQuery) -> (CompanionReply, CompanionEffect) {
    match query {
        CompanionQuery::GetState => (CompanionReply::State(Box::new(build_state_dto(world, meta))), CompanionEffect::None),
        CompanionQuery::Search { query, limit } => (CompanionReply::Search(run_search(world, &query, limit)), CompanionEffect::None),
        CompanionQuery::GetTopic { kind, id } => (get_topic(world, &kind, &id), CompanionEffect::None),
        CompanionQuery::GetPlate { lineage_id, size } => (get_plate_png(world, lineage_id, size), CompanionEffect::None),
        CompanionQuery::GetIndex => (CompanionReply::Index(build_index(world)), CompanionEffect::None),
        CompanionQuery::GetTree => (CompanionReply::Tree(build_tree(world)), CompanionEffect::None),
        CompanionQuery::GetKnobs => (CompanionReply::Knobs(build_knobs(world)), CompanionEffect::None),
        CompanionQuery::SetKnob(req) => set_knob(world, req),
        CompanionQuery::RunCommand(req) => run_command(world, meta, req),
    }
}

fn run_search(world: &World, query: &str, limit: usize) -> SearchResponseDto {
    let q = query.trim();
    if q.is_empty() {
        return SearchResponseDto { query: String::new(), hits: Vec::new() };
    }
    let max = limit.clamp(1, 50);
    let mut hits: Vec<SearchHitDto> = world
        .life
        .search(q, max)
        .into_iter()
        .map(|h| {
            let tref = topic_to_ref(h.topic);
            let spans = spans_from_rich(&h.line);
            let title = spans.first().map(|s| s.text.clone()).unwrap_or_default();
            let subtitle = spans
                .iter()
                .skip(1)
                .map(|s| s.text.as_str())
                .collect::<String>()
                .trim()
                .to_string();
            SearchHitDto { kind: tref.kind, id: tref.id, title, subtitle, spans }
        })
        .collect();

    let ql = q.to_lowercase();

    // Milestones
    for (idx, m) in milestones().iter().enumerate() {
        if hits.len() >= max {
            break;
        }
        if m.title.to_lowercase().contains(&ql) || m.key.to_lowercase().contains(&ql) {
            let reached = world.life.reached.iter().find(|r| r.milestone as usize == idx);
            let subtitle = match reached {
                Some(r) => format!("milestone · reached {:.1} Myr", r.time_myr),
                None => "milestone · not yet reached".to_string(),
            };
            hits.push(SearchHitDto {
                kind: "milestone".to_string(),
                id: m.key.clone(),
                title: m.title.clone(),
                subtitle: subtitle.clone(),
                spans: vec![
                    SpanDto { text: m.title.clone(), style: "taxon".into(), link_kind: Some("milestone".into()), link_id: Some(m.key.clone()), tip: None },
                    SpanDto { text: format!("  {subtitle}"), style: "dim".into(), link_kind: None, link_id: None, tip: None },
                ],
            });
        }
    }

    // Eras
    let mut eras = world.life.eras.clone();
    eras.push(world.life.current_era());
    for (idx, era) in eras.iter().enumerate() {
        if hits.len() >= max {
            break;
        }
        if era.name.to_lowercase().contains(&ql) || era.etymology.to_lowercase().contains(&ql) {
            let subtitle = format!("era · {:.1}–{:.1} Myr", era.start_myr, era.end_myr);
            hits.push(SearchHitDto {
                kind: "era".to_string(),
                id: idx.to_string(),
                title: era.name.clone(),
                subtitle: subtitle.clone(),
                spans: vec![
                    SpanDto { text: era.name.clone(), style: "taxon".into(), link_kind: Some("era".into()), link_id: Some(idx.to_string()), tip: None },
                    SpanDto { text: format!("  {subtitle}"), style: "dim".into(), link_kind: None, link_id: None, tip: None },
                ],
            });
        }
    }

    // Index pages / world concepts
    for (id, label, desc) in [
        ("contents", "Contents", "field guide indexes"),
        ("species", "Species", "living species by class"),
        ("taxa", "Taxa", "classes and orders"),
        ("traits", "Traits", "all evolutionary traits"),
        ("glossary", "Glossary", "descriptive lexicon"),
        ("fossils", "Fossils", "extinct species and past eras"),
    ] {
        if hits.len() >= max {
            break;
        }
        if label.to_lowercase().contains(&ql) || desc.contains(&ql) {
            hits.push(SearchHitDto {
                kind: "index".to_string(),
                id: id.to_string(),
                title: label.to_string(),
                subtitle: desc.to_string(),
                spans: vec![
                    SpanDto { text: label.into(), style: "taxon".into(), link_kind: Some("index".into()), link_id: Some(id.into()), tip: None },
                    SpanDto { text: format!("  {desc}"), style: "dim".into(), link_kind: None, link_id: None, tip: None },
                ],
            });
        }
    }

    hits.truncate(max);
    SearchResponseDto { query: q.to_string(), hits }
}

fn page_to_dto(world: &World, page: Page) -> PageDto {
    let tref = topic_to_ref(page.topic);
    let lineage_id = match page.topic {
        Topic::Lineage(n) => Some(n),
        _ => page.plate,
    };
    let is_living = lineage_id.is_some_and(|n| world.life.lineages.iter().any(|l| l.node == n));
    let plate_url = page.plate.map(|n| format!("/api/encyclopedia/plate/{n}.png"));

    let sections = page
        .sections
        .into_iter()
        .map(|sec| {
            let gallery = sec
                .gallery
                .into_iter()
                .filter_map(|node| {
                    let name = world.life.tree.get(node as usize)?.name.clone();
                    Some(GalleryItemDto {
                        lineage_id: node,
                        name,
                        plate_url: format!("/api/encyclopedia/plate/{node}.png"),
                    })
                })
                .collect();
            SectionDto {
                heading: sec.heading,
                paras: sec.paras.iter().map(spans_from_rich).collect(),
                gallery,
            }
        })
        .collect();

    PageDto {
        kind: tref.kind,
        id: tref.id,
        time_myr: page.time_myr,
        title: page.title,
        subtitle: spans_from_rich(&page.subtitle),
        subtitle_plain: page.subtitle.plain(),
        plate_url,
        lineage_id,
        is_living,
        sections,
    }
}

fn get_topic(world: &World, kind: &str, id: &str) -> CompanionReply {
    if let Some(topic) = parse_lore_topic(kind, id, world) {
        return match world.life.page(topic) {
            Some(page) => CompanionReply::Page(page_to_dto(world, page)),
            None => CompanionReply::NotFound(ApiError::not_found("topic_not_found", format!("no encyclopedia entry for {kind}/{id}"))),
        };
    }

    if kind == "milestone" {
        return get_milestone_page(world, id);
    }
    if kind == "era" {
        return get_era_page(world, id);
    }

    CompanionReply::NotFound(ApiError::not_found("topic_not_found", format!("unknown encyclopedia topic {kind}/{id}")))
}

fn describe_milestone_test(world: &World, test: MilestoneTest) -> String {
    match test {
        MilestoneTest::First(k) => {
            let name = world.life.table().get(k).name.as_str();
            format!("First lineage to evolve {name}.")
        }
        MilestoneTest::Moment => "Reached during a defining ecological or evolutionary transition.".to_string(),
        MilestoneTest::O2Above(bar) => format!("Atmospheric oxygen rises above {:.1} mbar.", bar * 1000.0),
        MilestoneTest::Alive(n) => format!("At least {n} lineages alive at the same time."),
        MilestoneTest::Ever(n) => format!("At least {n} lineages evolved in the planet's history."),
        MilestoneTest::LandOverSea => "Total biomass on land exceeds biomass in the sea.".to_string(),
        MilestoneTest::CoalAbove(x) => format!("Undecayed woody plant stock exceeds {:.2}% of planetary area.", x * 100.0),
        MilestoneTest::FireAbove(x) => format!("Global wildfire activity rises above {:.3}.", x),
    }
}

fn get_milestone_page(world: &World, id: &str) -> CompanionReply {
    let table = milestones();
    let idx = id
        .parse::<usize>()
        .ok()
        .filter(|&i| i < table.len())
        .or_else(|| table.iter().position(|m| m.key == id));
    let Some(mi) = idx else {
        return CompanionReply::NotFound(ApiError::not_found("milestone_not_found", format!("unknown milestone {id:?}")));
    };
    let m = &table[mi];
    let reached = world.life.reached.iter().find(|r| r.milestone as usize == mi);

    let mut status_spans = Vec::new();
    match reached {
        Some(r) => {
            status_spans.push(SpanDto {
                text: format!("Reached at {:.1} Myr", r.time_myr),
                style: "plain".into(),
                link_kind: None,
                link_id: None,
                tip: None,
            });
            if let Some(node) = r.node
                && let Some(tree_node) = world.life.tree.get(node as usize)
            {
                let alive = world.life.lineages.iter().any(|l| l.node == node);
                status_spans.push(SpanDto { text: " by ".into(), style: "plain".into(), link_kind: None, link_id: None, tip: None });
                status_spans.push(SpanDto {
                    text: tree_node.name.clone(),
                    style: if alive { "living" } else { "extinct" }.into(),
                    link_kind: Some("lineage".into()),
                    link_id: Some(node.to_string()),
                    tip: None,
                });
            }
            status_spans.push(SpanDto { text: ".".into(), style: "plain".into(), link_kind: None, link_id: None, tip: None });
        }
        None => {
            status_spans.push(SpanDto {
                text: "Not yet reached on this world.".into(),
                style: "dim".into(),
                link_kind: None,
                link_id: None,
                tip: None,
            });
        }
    }

    let cond = describe_milestone_test(world, m.test);
    CompanionReply::Page(PageDto {
        kind: "milestone".to_string(),
        id: m.key.clone(),
        time_myr: world.life.time_myr,
        title: m.title.clone(),
        subtitle: vec![SpanDto { text: format!("Milestone ({})", m.key), style: "dim".into(), link_kind: None, link_id: None, tip: None }],
        subtitle_plain: format!("Milestone ({})", m.key),
        plate_url: None,
        lineage_id: None,
        is_living: false,
        sections: vec![
            SectionDto { heading: "Status".into(), paras: vec![status_spans], gallery: Vec::new() },
            SectionDto {
                heading: "Condition".into(),
                paras: vec![vec![SpanDto { text: cond, style: "plain".into(), link_kind: None, link_id: None, tip: None }]],
                gallery: Vec::new(),
            },
        ],
    })
}

fn get_era_page(world: &World, id: &str) -> CompanionReply {
    let Ok(idx) = id.parse::<usize>() else {
        return CompanionReply::NotFound(ApiError::not_found("era_not_found", format!("unknown era {id:?}")));
    };
    let current = world.life.current_era();
    let (era, is_current) = if idx < world.life.eras.len() {
        (&world.life.eras[idx], false)
    } else if idx == world.life.eras.len() {
        (&current, true)
    } else {
        return CompanionReply::NotFound(ApiError::not_found("era_not_found", format!("unknown era index {idx}")));
    };

    let span_text = if is_current {
        format!("{:.1} – {:.1} Myr (present era)", era.start_myr, era.end_myr)
    } else {
        format!("{:.1} – {:.1} Myr (ended by mass extinction)", era.start_myr, era.end_myr)
    };
    let mut overview = vec![SpanDto { text: span_text.clone(), style: "plain".into(), link_kind: None, link_id: None, tip: None }];
    if !era.etymology.is_empty() {
        overview.push(SpanDto { text: format!(" Named from {}.", era.etymology), style: "dim".into(), link_kind: None, link_id: None, tip: None });
    }

    let born_here: Vec<SpanDto> = world
        .life
        .tree
        .iter()
        .enumerate()
        .filter(|(_, n)| n.born_myr >= era.start_myr && n.born_myr <= era.end_myr + 1e-6)
        .take(24)
        .flat_map(|(k, n)| {
            let alive = world.life.lineages.iter().any(|l| l.node == k as u32);
            [
                SpanDto {
                    text: n.name.clone(),
                    style: if alive { "living" } else { "extinct" }.into(),
                    link_kind: Some("lineage".into()),
                    link_id: Some(k.to_string()),
                    tip: None,
                },
                SpanDto { text: "  ".into(), style: "plain".into(), link_kind: None, link_id: None, tip: None },
            ]
        })
        .collect();

    let mut sections = vec![SectionDto { heading: "Span".into(), paras: vec![overview], gallery: Vec::new() }];
    if !born_here.is_empty() {
        sections.push(SectionDto { heading: "Lineages originated".into(), paras: vec![born_here], gallery: Vec::new() });
    }

    CompanionReply::Page(PageDto {
        kind: "era".into(),
        id: idx.to_string(),
        time_myr: world.life.time_myr,
        title: era.name.clone(),
        subtitle: vec![SpanDto { text: span_text.clone(), style: "dim".into(), link_kind: None, link_id: None, tip: None }],
        subtitle_plain: span_text,
        plate_url: None,
        lineage_id: None,
        is_living: false,
        sections,
    })
}

fn get_plate_png(world: &World, lineage_id: u32, size: usize) -> CompanionReply {
    let Some(lineage) = world.life.lineages.iter().find(|l| l.node == lineage_id) else {
        return CompanionReply::NotFound(ApiError::not_found(
            "plate_not_found",
            format!("no living lineage {lineage_id} for specimen plate"),
        ));
    };
    let px = size.clamp(64, 512);
    let plate = world.life.plate(lineage, px);
    let mut png_bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png_bytes, plate.size as u32, plate.size as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        match encoder.write_header().and_then(|mut w| w.write_image_data(&plate.rgba)) {
            Ok(()) => {}
            Err(e) => {
                return CompanionReply::BadRequest(ApiError::bad_request("png_encode_failed", format!("PNG encode failed: {e}")));
            }
        }
    }
    CompanionReply::PlatePng(png_bytes)
}

fn build_index(world: &World) -> IndexDto {
    let life = &world.life;
    let mut classes: Vec<u32> = Vec::new();
    for l in &life.lineages {
        let c = life.taxon_at(l.genus, Rank::Class);
        if !classes.contains(&c) {
            classes.push(c);
        }
    }
    classes.sort_by(|a, b| life.taxa[*a as usize].born_myr.total_cmp(&life.taxa[*b as usize].born_myr));

    let living = classes
        .into_iter()
        .map(|class_id| {
            let mut members: Vec<_> = life
                .lineages
                .iter()
                .filter(|l| life.taxon_at(l.genus, Rank::Class) == class_id)
                .collect();
            members.sort_by(|a, b| b.biomass.total_cmp(&a.biomass));
            let species = members
                .into_iter()
                .map(|l| IndexSpeciesDto {
                    lineage_id: l.node,
                    name: l.name.clone(),
                    genus: life.taxa[l.genus as usize].name.clone(),
                    family: life.taxa[life.taxon_at(l.genus, Rank::Family) as usize].name.clone(),
                    order: life.taxa[life.taxon_at(l.genus, Rank::Order) as usize].name.clone(),
                    biomass: l.biomass,
                    plate_url: format!("/api/encyclopedia/plate/{}.png", l.node),
                    summary: life.describe(l),
                })
                .collect();
            IndexClassGroupDto { class_id, class_name: life.taxa[class_id as usize].name.clone(), species }
        })
        .collect();

    let mut extinct_nodes: Vec<(u32, &sim::evolution::Node)> = life
        .tree
        .iter()
        .enumerate()
        .filter(|(_, n)| n.died_myr.is_some())
        .map(|(k, n)| (k as u32, n))
        .collect();
    extinct_nodes.sort_by(|a, b| b.1.died_myr.unwrap_or(0.0).total_cmp(&a.1.died_myr.unwrap_or(0.0)));
    let extinct = extinct_nodes
        .into_iter()
        .take(200)
        .map(|(lineage_id, n)| IndexExtinctDto {
            lineage_id,
            name: n.name.clone(),
            born_myr: n.born_myr,
            died_myr: n.died_myr.unwrap_or(0.0),
            class_name: life.taxa[life.taxon_at(n.genus, Rank::Class) as usize].name.clone(),
        })
        .collect();

    let taxa = life
        .taxa
        .iter()
        .enumerate()
        .map(|(k, t)| {
            let tid = k as u32;
            let living_count = life.lineages.iter().filter(|l| life.taxon_at(l.genus, t.rank) == tid).count();
            let ever_count = life.tree.iter().filter(|n| life.taxon_at(n.genus, t.rank) == tid).count();
            IndexTaxonDto {
                taxon_id: tid,
                name: t.name.clone(),
                rank: rank_name(t.rank).to_string(),
                living_count,
                ever_count,
                etymology: t.etymology.clone(),
            }
        })
        .collect();

    let traits = life
        .table()
        .iter()
        .enumerate()
        .map(|(k, spec)| IndexTraitDto {
            trait_id: k,
            name: spec.name.clone(),
            note: spec.note.clone(),
            discovered: life.discovered & bit(k) != 0,
            living_count: life.lineages.iter().filter(|l| l.has(k)).count(),
            origins: life.origins.get(k).copied().unwrap_or(0),
            transferable: spec.transferable,
            generated: spec.generated,
        })
        .collect();

    let milestones_dto = build_milestones_dto(life);
    let eras_dto = build_eras_dto(life);

    IndexDto {
        time_myr: life.time_myr,
        living,
        extinct,
        taxa,
        traits,
        milestones: milestones_dto,
        eras: eras_dto,
    }
}

fn build_milestones_dto(life: &sim::evolution::Evolution) -> Vec<IndexMilestoneDto> {
    milestones()
        .iter()
        .enumerate()
        .map(|(idx, m)| {
            let reached = life.reached.iter().find(|r| r.milestone as usize == idx);
            IndexMilestoneDto {
                index: idx,
                key: m.key.clone(),
                title: m.title.clone(),
                reached_myr: reached.map(|r| r.time_myr),
                by_name: reached.and_then(|r| r.node).and_then(|n| life.tree.get(n as usize)).map(|n| n.name.clone()),
                by_node: reached.and_then(|r| r.node),
            }
        })
        .collect()
}

fn build_eras_dto(life: &sim::evolution::Evolution) -> Vec<IndexEraDto> {
    let mut eras: Vec<IndexEraDto> = life
        .eras
        .iter()
        .enumerate()
        .map(|(index, e)| IndexEraDto {
            index,
            name: e.name.clone(),
            start_myr: e.start_myr,
            end_myr: e.end_myr,
            current: false,
            etymology: e.etymology.clone(),
        })
        .collect();
    let cur = life.current_era();
    eras.push(IndexEraDto {
        index: eras.len(),
        name: cur.name,
        start_myr: cur.start_myr,
        end_myr: cur.end_myr,
        current: true,
        etymology: cur.etymology,
    });
    eras
}

fn build_tree(world: &World) -> TreeDto {
    let life = &world.life;
    let nodes = life
        .tree
        .iter()
        .enumerate()
        .map(|(k, n)| {
            let node_id = k as u32;
            let living = life.lineages.iter().find(|l| l.node == node_id);
            let genus_id = n.genus;
            let family_id = life.taxon_at(genus_id, Rank::Family);
            let order_id = life.taxon_at(genus_id, Rank::Order);
            let class_id = life.taxon_at(genus_id, Rank::Class);
            let hue = lineage_hue(node_id);
            TreeNodeDto {
                node: node_id,
                parent: (n.parent != ROOT).then_some(n.parent),
                name: n.name.clone(),
                born_myr: n.born_myr,
                died_myr: n.died_myr,
                alive: living.is_some(),
                biomass: living.map_or(0.0, |l| l.biomass),
                genus_id,
                genus_name: life.taxa[genus_id as usize].name.clone(),
                family_id,
                family_name: life.taxa[family_id as usize].name.clone(),
                order_id,
                order_name: life.taxa[order_id as usize].name.clone(),
                class_id,
                class_name: life.taxa[class_id as usize].name.clone(),
                color_rgb: [hue[0].round() as u8, hue[1].round() as u8, hue[2].round() as u8],
                summary: living.map(|l| life.describe(l)),
            }
        })
        .collect();

    let events = life
        .events
        .iter()
        .map(|e| TreeEventDto {
            time_myr: e.time_myr,
            kind: event_kind_name(e.kind).to_string(),
            node: e.node,
            text: e.text.clone(),
        })
        .collect();

    TreeDto {
        time_myr: life.time_myr,
        living_count: life.lineages.len(),
        ever_count: life.tree.len(),
        eras: build_eras_dto(life),
        milestones: build_milestones_dto(life),
        nodes,
        events,
    }
}

fn knob_to_dto(world: &World, k: &Knob, category_id: &str) -> KnobDto {
    KnobDto {
        key: k.key.to_string(),
        name: k.name(),
        category: category_id.to_string(),
        value: world.params.knob(k.key).unwrap_or(0.0),
        default_value: DEFAULT_PARAMS.knob(k.key).unwrap_or(0.0),
        units: k.units.to_string(),
        min: k.min,
        max: k.max,
        doc: k.doc.to_string(),
    }
}

fn build_knobs(world: &World) -> KnobsResponseDto {
    use Category::*;
    let cats = [
        (Planet, "planet", "Planet"),
        (Atmosphere, "atmosphere", "Atmosphere"),
        (Ocean, "ocean", "Ocean"),
        (Surface, "surface", "Surface"),
        (Interior, "interior", "Interior"),
        (Life, "life", "Life"),
        (Generation, "generation", "Generation"),
        (Numerics, "numerics", "Numerics"),
    ];
    let mut categories: Vec<KnobCategoryDto> = cats
        .into_iter()
        .filter_map(|(cat, id, label)| {
            let knobs: Vec<KnobDto> = sim::knobs::KNOBS
                .iter()
                .filter(|k| k.category == cat)
                .map(|k| knob_to_dto(world, k, id))
                .collect();
            (!knobs.is_empty()).then(|| KnobCategoryDto {
                id: id.to_string(),
                label: label.to_string(),
                knobs,
            })
        })
        .collect();

    let trait_knobs: Vec<KnobDto> = sim::knobs::trait_knobs()
        .iter()
        .map(|k| knob_to_dto(world, k, "innovations"))
        .collect();
    if !trait_knobs.is_empty() {
        categories.push(KnobCategoryDto {
            id: "innovations".to_string(),
            label: "Innovations".to_string(),
            knobs: trait_knobs,
        });
    }
    KnobsResponseDto { categories }
}

fn knob_err_to_api(err: KnobError) -> ApiError {
    match err {
        KnobError::Unknown(k) => ApiError {
            error: format!("unknown knob {k:?}"),
            code: "unknown_knob".to_string(),
            key: Some(k),
            min: None,
            max: None,
        },
        KnobError::OutOfRange { key, value, min, max } => ApiError {
            error: format!("knob {key} = {value} is outside [{min}, {max}]"),
            code: "out_of_range".to_string(),
            key: Some(key.to_string()),
            min: Some(min),
            max: Some(max),
        },
        KnobError::Units { key, error } => ApiError {
            error: format!("knob {key}: {error}"),
            code: "invalid_units".to_string(),
            key: Some(key),
            min: None,
            max: None,
        },
    }
}

fn set_knob(world: &mut World, req: KnobUpdateReq) -> (CompanionReply, CompanionEffect) {
    let Some(knob) = all_knobs().find(|k| k.key == req.key) else {
        return (
            CompanionReply::BadRequest(knob_err_to_api(KnobError::Unknown(req.key))),
            CompanionEffect::None,
        );
    };

    let res = if let Some(text) = req.text.as_deref() {
        world.params.set_knob_text(&req.key, text)
    } else if let Some(value) = req.value {
        if !value.is_finite() {
            return (
                CompanionReply::BadRequest(ApiError::bad_request("invalid_value", "value must be finite")),
                CompanionEffect::None,
            );
        }
        world.params.set_knob(&req.key, value)
    } else {
        return (
            CompanionReply::BadRequest(ApiError::bad_request(
                "missing_value",
                "request must specify either \"value\" or \"text\"",
            )),
            CompanionEffect::None,
        );
    };

    match res {
        Ok(()) => (
            CompanionReply::KnobUpdated(KnobUpdateRes {
                key: knob.key.to_string(),
                value: world.params.knob(knob.key).unwrap_or(0.0),
                units: knob.units.to_string(),
                default_value: DEFAULT_PARAMS.knob(knob.key).unwrap_or(0.0),
            }),
            CompanionEffect::KnobChanged,
        ),
        Err(e) => (CompanionReply::BadRequest(knob_err_to_api(e)), CompanionEffect::None),
    }
}

fn peak_lineage_dir(world: &World, lineage_id: u32) -> Option<[f64; 3]> {
    let lineage = world.life.lineages.iter().find(|l| l.node == lineage_id)?;
    let (region, _) = lineage
        .pop
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))?;
    (region < world.life.space.len()).then(|| world.life.space.sample_pos(region))
}

fn run_command(world: &World, meta: &SimMeta, req: CommandReq) -> (CompanionReply, CompanionEffect) {
    match req.action.as_str() {
        "pause" => (
            CompanionReply::CommandDone(CommandRes {
                ok: true,
                action: "pause".into(),
                message: "simulation paused".into(),
                paused: true,
                highlighted_lineage_id: meta.highlighted_lineage_id,
            }),
            CompanionEffect::SetPaused(true),
        ),
        "resume" => (
            CompanionReply::CommandDone(CommandRes {
                ok: true,
                action: "resume".into(),
                message: "simulation resumed".into(),
                paused: false,
                highlighted_lineage_id: meta.highlighted_lineage_id,
            }),
            CompanionEffect::SetPaused(false),
        ),
        "toggle_pause" => {
            let next = !meta.paused;
            (
                CompanionReply::CommandDone(CommandRes {
                    ok: true,
                    action: "toggle_pause".into(),
                    message: if next { "simulation paused" } else { "simulation resumed" }.into(),
                    paused: next,
                    highlighted_lineage_id: meta.highlighted_lineage_id,
                }),
                CompanionEffect::SetPaused(next),
            )
        }
        "speed" => {
            let Some(factor) = req.factor.filter(|f| f.is_finite() && *f > 0.0) else {
                return (
                    CompanionReply::BadRequest(ApiError::bad_request("invalid_factor", "speed requires positive finite \"factor\"")),
                    CompanionEffect::None,
                );
            };
            (
                CompanionReply::CommandDone(CommandRes {
                    ok: true,
                    action: "speed".into(),
                    message: format!("speed adjusted ×{factor:.2}"),
                    paused: meta.paused,
                    highlighted_lineage_id: meta.highlighted_lineage_id,
                }),
                CompanionEffect::AdjustSpeed(factor),
            )
        }
        "highlight_range" => {
            let Some(id) = req.lineage_id else {
                return (
                    CompanionReply::BadRequest(ApiError::bad_request("missing_lineage_id", "highlight_range requires \"lineage_id\"")),
                    CompanionEffect::None,
                );
            };
            if !world.life.lineages.iter().any(|l| l.node == id) {
                return (
                    CompanionReply::NotFound(ApiError::not_found("lineage_not_living", format!("lineage {id} is not alive"))),
                    CompanionEffect::None,
                );
            }
            (
                CompanionReply::CommandDone(CommandRes {
                    ok: true,
                    action: "highlight_range".into(),
                    message: format!("highlighted range of lineage {id}"),
                    paused: meta.paused,
                    highlighted_lineage_id: Some(id),
                }),
                CompanionEffect::SetRange(Some(id)),
            )
        }
        "clear_range" => (
            CompanionReply::CommandDone(CommandRes {
                ok: true,
                action: "clear_range".into(),
                message: "cleared range highlight".into(),
                paused: meta.paused,
                highlighted_lineage_id: None,
            }),
            CompanionEffect::SetRange(None),
        ),
        "focus_lineage" => {
            let Some(id) = req.lineage_id else {
                return (
                    CompanionReply::BadRequest(ApiError::bad_request("missing_lineage_id", "focus_lineage requires \"lineage_id\"")),
                    CompanionEffect::None,
                );
            };
            let Some(dir) = peak_lineage_dir(world, id) else {
                return (
                    CompanionReply::NotFound(ApiError::not_found("lineage_not_living", format!("lineage {id} is not alive"))),
                    CompanionEffect::None,
                );
            };
            (
                CompanionReply::CommandDone(CommandRes {
                    ok: true,
                    action: "focus_lineage".into(),
                    message: format!("focused globe camera on lineage {id}"),
                    paused: meta.paused,
                    highlighted_lineage_id: meta.highlighted_lineage_id,
                }),
                CompanionEffect::FocusDir(dir),
            )
        }
        "focus_place" => {
            let dir = if let (Some(lat), Some(lon)) = (req.lat, req.lon) {
                if !lat.is_finite() || !lon.is_finite() {
                    return (
                        CompanionReply::BadRequest(ApiError::bad_request("invalid_coords", "lat/lon must be finite")),
                        CompanionEffect::None,
                    );
                }
                lat_lon_to_dir(lat, lon)
            } else if let Some(pos) = meta.inspected_pos {
                pos
            } else {
                return (
                    CompanionReply::BadRequest(ApiError::bad_request("missing_place", "no inspected place or lat/lon provided")),
                    CompanionEffect::None,
                );
            };
            (
                CompanionReply::CommandDone(CommandRes {
                    ok: true,
                    action: "focus_place".into(),
                    message: "focused globe camera".into(),
                    paused: meta.paused,
                    highlighted_lineage_id: meta.highlighted_lineage_id,
                }),
                CompanionEffect::FocusDir(dir),
            )
        }
        "select_topic" => {
            let (Some(kind), Some(id)) = (req.topic_kind, req.topic_id) else {
                return (
                    CompanionReply::BadRequest(ApiError::bad_request("missing_topic", "select_topic requires topic_kind and topic_id")),
                    CompanionEffect::None,
                );
            };
            (
                CompanionReply::CommandDone(CommandRes {
                    ok: true,
                    action: "select_topic".into(),
                    message: format!("selected {kind}/{id}"),
                    paused: meta.paused,
                    highlighted_lineage_id: meta.highlighted_lineage_id,
                }),
                CompanionEffect::SelectTopic(TopicRefDto { kind, id }),
            )
        }
        other => (
            CompanionReply::BadRequest(ApiError::bad_request("unknown_action", format!("unknown action {other:?}"))),
            CompanionEffect::None,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn topic_ref_roundtrips() {
        let w = World::new(2, 1, sim::Params::default());
        for t in [
            Topic::Contents,
            Topic::Species,
            Topic::Taxa,
            Topic::Traits,
            Topic::Glossary,
            Topic::Fossils,
            Topic::Lineage(7),
            Topic::Taxon(3),
            Topic::Trait(2),
            Topic::Word(5),
        ] {
            let r = topic_to_ref(t);
            assert_eq!(parse_lore_topic(&r.kind, &r.id, &w), Some(t));
        }
    }

    #[test]
    fn lat_lon_roundtrips() {
        let dir = lat_lon_to_dir(37.5, -122.4);
        let (lat, lon) = dir_to_lat_lon_deg(dir);
        assert!((lat - 37.5).abs() < 1e-9);
        assert!((lon + 122.4).abs() < 1e-9);
    }
}
