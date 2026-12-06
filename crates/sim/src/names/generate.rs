//! Genus, form, era, and species-epithet generation from world style and
//! lineage traits.

use crate::dmath::DetMath;
use crate::evolution::innov::*;
use crate::evolution::{Energy, Habitat};
use crate::rng::Rng;

use super::lexicon::{Adj, Group, Theme, adjectives, endings, epithet_lists, form_roots, registers, roots, themes};
use super::{Gender, GenusName, Place, Register, View};

use Register::{Bot, Micro, Zoo};
use Theme::*;

/// A world's liking for item `i` of a list (`salt` names the list): 0 for
/// about one in seven, otherwise 0.45–2.2, fixed per world.
fn style(seed: u64, salt: u64, i: usize) -> f64 {
    let mut r = Rng::new(seed ^ salt ^ (i as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
    let u = r.f64();
    if u < 0.15 { 0.0 } else { (1.6 * (u - 0.5)).exp_d() }
}

const SALT_ROOT: u64 = 0x5e1e_c7ed;
const SALT_END: u64 = 0xe4d1_4a55;
const SALT_ADJ: u64 = 0xad1e_c71e;
const SALT_ORDER: u64 = 0x04de_5a17;

/// Weighted pick; None when nothing has weight.
fn pick<T: Copy>(rng: &mut Rng, items: &[(T, f64)]) -> Option<T> {
    let total: f64 = items.iter().map(|x| x.1.max(0.0)).sum();
    if total <= 0.0 {
        return None;
    }
    let mut x = rng.f64() * total;
    for &(t, w) in items {
        x -= w.max(0.0);
        if x < 0.0 {
            return Some(t);
        }
    }
    items.iter().rev().find(|x| x.1 > 0.0).map(|x| x.0)
}

/// Like `pick`, but a list the world dislikes entirely falls back to even
/// weights, so a theme never runs out of words.
fn pick_styled<T: Copy>(rng: &mut Rng, items: &[(T, f64)]) -> Option<T> {
    pick(rng, items).or_else(|| {
        let even: Vec<(T, f64)> = items.iter().map(|x| (x.0, 1.0)).collect();
        pick(rng, &even)
    })
}

fn starts_with_vowel(s: &str) -> bool {
    s.starts_with(['a', 'e', 'i', 'o', 'u', 'y'])
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// Name a genus for a founder with traits `v`, founded on innovation `key`
/// if any. `coined`, when given, is a root in the world's own phonology
/// that replaces one Latin or Greek root.
pub fn genus(v: &View, key: Option<usize>, style_seed: u64, coined: Option<String>, rng: &mut Rng) -> GenusName {
    let reg_w = registers(v);
    let reg = pick(rng, &[(Bot, reg_w[0]), (Zoo, reg_w[1]), (Micro, reg_w[2])]).unwrap_or(Micro);
    let th = themes(v, key);
    let sq: Vec<(Theme, f64)> = th.iter().map(|&(t, w)| (t, w * w)).collect();
    let t1 = pick(rng, &sq).unwrap_or(Sea);
    let roots_for = |t: Theme| -> Vec<(usize, f64)> {
        roots().iter().enumerate().filter(|(_, r)| r.theme == t).map(|(i, _)| (i, style(style_seed, SALT_ROOT, i))).collect()
    };
    let r1 = pick_styled(rng, &roots_for(t1)).unwrap_or(0);
    let mut parts: Vec<usize> = vec![r1];
    if rng.f64() < 0.45 {
        let rest: Vec<(Theme, f64)> = sq.iter().copied().filter(|x| x.0 != t1).collect();
        // Two short roots read well; two long ones make a mouthful.
        if let Some(t2) = pick(rng, &rest)
            && let Some(r2) = pick_styled(rng, &roots_for(t2))
            && roots()[r1].stem.len() + roots()[r2].stem.len() <= 9
        {
            parts.push(r2);
        }
    }
    // Endings: the register's own, then any-register ones; those needing a
    // theme only when the founder has it, and never echoing a root.
    let has = |t: Theme| th.iter().any(|x| x.0 == t && x.1 >= 0.3);
    let ends: Vec<(usize, f64)> = endings()
        .iter()
        .enumerate()
        .filter(|(_, en)| en.needs.is_none_or(has))
        .filter(|(_, en)| parts.iter().all(|&p| roots()[p].stem != en.stem))
        .map(|(i, en)| {
            let fit = match en.reg {
                Some(r) if r == reg => 1.0,
                Some(_) => 0.0,
                None => 0.5,
            };
            let theme_bonus = if en.needs.is_some_and(|t| parts.iter().all(|&p| roots()[p].theme != t)) { 2.0 } else { 1.0 };
            (i, fit * theme_bonus * style(style_seed, SALT_END, i))
        })
        .collect();
    let en = &endings()[pick_styled(rng, &ends).unwrap_or(endings().len() - 1)];
    let reg = en.reg.unwrap_or(reg);
    // Keep genus names to about 14 letters: drop the second root if needed.
    if parts.len() == 2 && parts.iter().map(|&p| roots()[p].stem.len() + 1).sum::<usize>() + en.word.len() > 14 {
        parts.truncate(1);
    }

    // Prefix pieces as (stem, link), with the coined root in place of one.
    let mut pieces: Vec<(String, &str)> = parts.iter().map(|&p| (roots()[p].stem.to_string(), roots()[p].link.as_str())).collect();
    let mut etym: Vec<String> =
        parts.iter().map(|&p| format!("{} {} '{}'", roots()[p].lang.name(), roots()[p].lemma, roots()[p].gloss)).collect();
    if let Some(c) = coined.filter(|c| !c.is_empty()) {
        let i = if pieces.len() == 2 { 1 } else { 0 };
        let link = if c.ends_with(['a', 'e', 'i', 'o', 'u', 'y']) { "" } else { "o" };
        pieces[i] = (c.clone(), link);
        etym[i] = format!("{c} (coined)");
        // Coined words run long: keep the pair only if it stays short.
        if pieces.len() == 2 && pieces[0].0.len() + pieces[1].0.len() > 9 {
            pieces.remove(0);
            etym.remove(0);
        }
    }
    let join = |next: &str| -> String {
        let mut s = String::new();
        for (i, (stem, link)) in pieces.iter().enumerate() {
            s += stem;
            let following = pieces.get(i + 1).map_or(next, |p| p.0.as_str());
            if !starts_with_vowel(following) {
                s += link;
            }
        }
        s
    };
    let genus = capitalize(&(join(&en.word) + &en.word));
    let base = join(&en.stem) + &en.stem;
    let family = capitalize(&(base.clone() + if reg == Zoo { "idae" } else { "aceae" }));
    let order_end = match reg {
        Zoo if style(style_seed, SALT_ORDER, 0) > 1.0 => "iformes",
        Zoo => "ida",
        _ => "ales",
    };
    let class_end = match reg {
        Zoo => "zoa",
        Bot => "opsida",
        Micro => "archaea",
    };
    let class = capitalize(&(join(class_end) + class_end));
    let class_long = capitalize(&(base.clone() + class_end));
    let order = capitalize(&(base + order_end));
    etym.push(format!("{} {} '{}'", en.lang.name(), en.lemma, en.gloss));
    GenusName { class, class_long, genus, family, order, gender: en.gender, etymology: etym.join(" + ") }
}

/// A body-plan name from Greek ("spiromorph"), avoiding `taken`.
pub fn form_name(form: [f64; 4], taken: &[String], rng: &mut Rng) -> String {
    let n = form_roots().len();
    let centre = ((form[0] + 1.0) * 0.5 * n as f64).clamp(0.0, n as f64 - 1.0);
    let options: Vec<(usize, f64)> = (0..n)
        .filter(|&i| !taken.iter().any(|t| t.starts_with(form_roots()[i].as_str())))
        .map(|i| {
            let d = (i as f64 - centre) / 3.0;
            (i, (-d * d).exp_d())
        })
        .collect();
    let i = pick(rng, &options).unwrap_or(rng.below(n));
    format!("{}morph", form_roots()[i])
}

/// An era's formal name from its dominant lineage `v`: the Greek or Latin
/// root of that lineage's strongest theme, with "-zoic", "-phytic" or
/// "-biotic" for its register ("Lycozoic": age of wolves; "Heliophytic").
/// A name already in `taken` gets Neo-, Meta-, Epi- … Deterministic, so the
/// present era can be named on demand. Returns (name, etymology).
pub fn era(v: Option<&View>, taken: &[String], style_seed: u64) -> (String, String) {
    let Some(v) = v else {
        return ("Azoic".into(), "Greek a- 'without' + zoe 'life'".into());
    };
    let th = themes(v, None);
    let top = th.iter().fold(None::<(Theme, f64)>, |best, &x| match best {
        Some(b) if b.1 >= x.1 => Some(b),
        _ => Some(x),
    });
    let theme = top.map_or(Sea, |t| t.0);
    let root = roots()
        .iter()
        .enumerate()
        .filter(|(_, r)| r.theme == theme)
        .fold(None::<(usize, f64)>, |best, (i, _)| {
            let w = style(style_seed, SALT_ROOT, i);
            match best {
                Some(b) if b.1 >= w => Some(b),
                _ => Some((i, w)),
            }
        })
        .map_or(0, |b| b.0);
    let r = &roots()[root];
    let reg = registers(v);
    let (suffix, gloss) = if reg[2] >= reg[0].max(reg[1]) {
        ("biotic", "Greek bios 'life'")
    } else if reg[0] > reg[1] {
        ("phytic", "Greek phyton 'plant'")
    } else {
        ("zoic", "Greek zoe 'life'")
    };
    let base = format!("{}{}{suffix}", r.stem, r.link);
    let etym = format!("{} {} '{}' + {gloss}", r.lang.name(), r.lemma, r.gloss);
    for prefix in ["", "neo", "meta", "epi", "hyper", "deutero", "trito"] {
        let name = capitalize(&format!("{prefix}{base}"));
        if !taken.contains(&name) {
            let etym = if prefix.is_empty() { etym } else { format!("Greek {prefix}- + {etym}") };
            return (name, etym);
        }
    }
    let n = taken.iter().filter(|t| t.ends_with(&base)).count() + 1;
    (format!("{} {n}", capitalize(&base)), etym)
}

/// A word of `group` that fits `v`, weighted by register: the same choice
/// an epithet makes, for descriptions.
pub fn word(group: Group, v: &View, rng: &mut Rng) -> Option<&'static Adj> {
    word_index(group, v, rng).map(|i| &adjectives()[i])
}

/// Like [`word`], as an index into [`adjectives`] (for `look::Look`).
pub fn word_index(group: Group, v: &View, rng: &mut Rng) -> Option<usize> {
    let reg = registers(v);
    let (rb, rz) = (reg[0] + 0.5 * reg[2], reg[1] + 0.5 * reg[2]);
    let lex = adjectives();
    let words: Vec<(usize, f64)> = candidates(group, v, None, None)
        .into_iter()
        .map(|(i, w)| {
            let a = &lex[i];
            let (b, z) = (a.use_.iter().any(|u| u == "bot"), a.use_.iter().any(|u| u == "zoo"));
            let fit = match (b, z) {
                (true, true) => 1.0,
                (true, false) => 0.3 + 0.7 * rb / (rb + rz),
                (false, true) => 0.3 + 0.7 * rz / (rb + rz),
                _ => 0.5,
            };
            (i, w * fit)
        })
        .collect();
    pick(rng, &words)
}

fn candidates(group: Group, v: &View, key: Option<usize>, place: Option<Place>) -> Vec<(usize, f64)> {
    let lex = adjectives();
    let in_group = |i: &usize| lex[*i].group == group.key();
    let all = 0..lex.len();
    // Words near `target` on the group's scale.
    let near = |target: f64, width: f64| -> Vec<(usize, f64)> {
        all.clone()
            .filter(in_group)
            .filter_map(|i| lex[i].scale.map(|s| (i, s)))
            .map(|(i, s)| {
                let d = (s - target.clamp(0.0, 1.0)) / width;
                (i, (-d * d).exp_d())
            })
            .filter(|x| x.1 > 0.05)
            .collect()
    };
    // Named words, each with a weight.
    let named = |words: &[(&str, f64)]| -> Vec<(usize, f64)> {
        words
            .iter()
            .filter_map(|&(w, wt)| lex.iter().position(|a| a.m == w && a.group == group.key()).map(|i| (i, wt)))
            .collect()
    };
    // A list of `data/epithets.toml` in this group, with its weights times
    // `times` (`boosted`) or as written (`list`).
    let lists = epithet_lists();
    let boosted = |key: &str, times: f64| -> Vec<(&str, f64)> {
        lists
            .get(group.key())
            .and_then(|g| g.get(key))
            .unwrap_or_else(|| panic!("data/epithets.toml has no [{}].{key}", group.key()))
            .iter()
            .map(|(w, wt)| (w.as_str(), wt * times))
            .collect()
    };
    let list = |key: &str| boosted(key, 1.0);
    let land = v.habitat == Habitat::Land;
    match group {
        Group::Colour => {
            let mut c = near((v.pigment + 1.0) * 0.5, 0.12);
            for (i, w) in &mut c {
                let hue = lex[*i].hue;
                if v.form[3] > 0.3 && hue.is_some_and(|h| !(40.0..330.0).contains(&h)) {
                    *w *= 2.5;
                }
                if v.form[3] < -0.3 && hue.is_none() {
                    *w *= 2.0;
                }
                if v.energy == Energy::Photo && hue.is_some_and(|h| (60.0..180.0).contains(&h)) {
                    *w *= 1.5;
                }
            }
            c
        }
        Group::Climate => {
            if land && v.water_need < 0.45 {
                named(&list("arid"))
            } else if land && v.water_need > 2.2 {
                named(&list("humid"))
            } else {
                near((v.t_opt + 5.0) / 45.0, 0.1)
            }
        }
        Group::Texture => {
            let armour = if v.has(HARD_PARTS) { 0.25 } else { 0.0 };
            let mut c = near(0.45 + 0.3 * v.form[1] + armour, 0.12);
            if v.has(REFLECTIVE) {
                c.extend(named(&list("reflective")));
            }
            c
        }
        Group::Size => {
            // Tiny to giant across 10⁻⁸ to 10⁵ kg; single cells are small.
            let t = ((v.size - crate::evolution::MULTICELL_MIN_LOG_KG) / (crate::evolution::MAX_LOG_KG - crate::evolution::MULTICELL_MIN_LOG_KG)).clamp(0.0, 1.0);
            near(if v.has(MULTICELLULAR) { t } else { 0.1 }, 0.1)
        }
        Group::Shape => {
            let idx: Vec<usize> = all.filter(in_group).collect();
            let n = idx.len() as f64;
            let centre = (v.form[0] + 1.5) / 3.0 * n;
            idx.iter()
                .enumerate()
                .map(|(j, &i)| {
                    let d = (j as f64 - centre) / 5.0;
                    (i, (-d * d).exp_d())
                })
                .filter(|x| x.1 > 0.05)
                .collect()
        }
        Group::Place => {
            let mut words: Vec<(&str, f64)> = Vec::new();
            if let Some(pl) = place {
                if pl.z > 0.91 {
                    words.extend(list("arctic"));
                } else if pl.z > 0.6 {
                    words.extend(list("boreal"));
                } else if pl.z < -0.91 {
                    words.extend(list("antarctic"));
                } else if pl.z < -0.6 {
                    words.extend(list("austral"));
                } else if pl.z.abs() < 0.34 {
                    words.extend(list("tropic"));
                }
                if !land {
                    if pl.vent > 0.3 || v.energy == Energy::Chemo {
                        words.extend(list("sea_deep"));
                    } else if pl.land > 0.05 {
                        words.extend(list("sea_coast"));
                    } else {
                        words.extend(list("sea_open"));
                    }
                } else {
                    if pl.land < 0.3 {
                        words.extend(list("land_island"));
                    } else if pl.land < 0.7 {
                        words.extend(list("land_coast"));
                    }
                    if pl.precip > 1.5 {
                        words.extend(list("land_wet"));
                    }
                    if v.t_opt < 3.0 {
                        words.extend(list("land_cold"));
                    }
                    words.extend(list("land_any"));
                }
            } else if land {
                words.extend(list("land_unplaced"));
            } else {
                words.extend(list("sea_unplaced"));
            }
            named(&words)
        }
        Group::Substrate => {
            let mut words: Vec<(&str, f64)> = Vec::new();
            if v.energy == Energy::Chemo || v.has(ROCK_DISSOLVING) {
                words.extend(list("rock"));
            }
            if v.has(BURROWING) {
                words.extend(list("burrow"));
            }
            if v.has(LIGNIN_DECAY) {
                words.extend(list("wood_rot"));
            }
            if v.has(METHANOGENESIS) {
                words.extend(list("methane"));
            }
            if land {
                if v.water_need < 0.6 {
                    words.extend(list("land_dry"));
                } else if v.water_need > 1.6 {
                    words.extend(list("land_wet"));
                } else {
                    words.extend(list("land_mid"));
                }
            } else {
                words.extend(list("sea"));
            }
            named(&words)
        }
        Group::Habit => {
            let boost = |k: usize| if key == Some(k) { 4.0 } else { 1.0 };
            let mut words: Vec<(&str, f64)> = Vec::new();
            if v.has(PREDATION) && v.energy == Energy::Hetero {
                words.extend(boosted("predator", boost(PREDATION)));
            }
            if v.has(FLIGHT) {
                words.extend(boosted("flight", boost(FLIGHT)));
            }
            if v.has(BURROWING) {
                words.extend(boosted("burrow", boost(BURROWING)));
            }
            if v.has(TOOL_USE) {
                words.extend(boosted("tools", boost(TOOL_USE)));
            }
            if v.energy == Energy::Hetero && !v.has(PREDATION) {
                words.extend(list("grazer"));
            }
            if v.energy == Energy::Hetero && v.habitat == Habitat::Sea {
                words.extend(list("swimmer"));
            }
            if v.energy != Energy::Hetero && v.has(MULTICELLULAR) {
                words.extend(list("rooted"));
            }
            if v.has(MULTICELLULAR) {
                words.extend(list("many_celled"));
            } else {
                words.extend(list("single_celled"));
            }
            if v.pigment < -0.5 {
                words.extend(list("dark"));
            }
            named(&words)
        }
    }
}

/// A species epithet for a lineage with traits `v`, split from `parent`
/// (if any) at `place`, founded on innovation `key` (if any), agreeing with
/// a genus of gender `gender`. Avoids the epithets in `taken`, and words
/// that echo the genus name (no "Saxisoma saxatile"). None when every
/// candidate is taken; the caller then coins one.
#[allow(clippy::too_many_arguments)]
pub fn epithet(
    v: &View,
    parent: Option<&View>,
    key: Option<usize>,
    place: Option<Place>,
    genus: &str,
    gender: Gender,
    taken: &[&str],
    style_seed: u64,
    rng: &mut Rng,
) -> Option<String> {
    let pv = parent.unwrap_or(v);
    let d = |a: f64, b: f64| (a - b).abs();
    let on = |k: usize, w: f64| if v.has(k) { w } else { 0.0 };
    let habit_key = key.is_some_and(|k| matches!(k, PREDATION | FLIGHT | BURROWING | TOOL_USE));
    let mut groups: Vec<(Group, f64)> = vec![
        (Group::Colour, 0.3 + 2.0 * d(v.pigment, pv.pigment) + d(v.form[3], pv.form[3])),
        (
            Group::Climate,
            0.2 + d(v.t_opt, pv.t_opt) / 5.0 + if v.t_opt < 5.0 || v.t_opt > 30.0 { 0.6 } else { 0.0 },
        ),
        (Group::Texture, 0.3 + 2.0 * d(v.form[1], pv.form[1]) + on(HARD_PARTS, 0.3)),
        (Group::Shape, 0.3 + 2.0 * d(v.form[0], pv.form[0])),
        // Each order of magnitude of change in body mass counts.
        (Group::Size, 0.3 + 0.6 * d(v.size, pv.size)),
        (
            Group::Substrate,
            0.2 + 2.0 * d(v.water_need.ln_d(), pv.water_need.ln_d())
                + if v.energy == Energy::Chemo { 0.3 } else { 0.0 }
                + on(BURROWING, 0.4)
                + on(LIGNIN_DECAY, 0.5),
        ),
        (Group::Place, if place.is_some() { 0.7 } else { 0.2 }),
        (
            Group::Habit,
            if habit_key {
                3.0
            } else {
                0.4 + on(FLIGHT, 0.3) + on(BURROWING, 0.3) + on(TOOL_USE, 0.5)
            },
        ),
    ];
    let reg = registers(v);
    let (rb, rz) = (reg[0] + 0.5 * reg[2], reg[1] + 0.5 * reg[2]);
    let lex = adjectives();
    let genus = genus.to_lowercase();
    let echoes = |w: &str| {
        let w = w.as_bytes();
        (w.len() >= 4 && genus.as_bytes().windows(4).any(|x| x == &w[..4])) || (w.len() >= 3 && genus.as_bytes().starts_with(&w[..3]))
    };
    while !groups.is_empty() {
        let sq: Vec<(usize, f64)> = groups.iter().enumerate().map(|(i, g)| (i, g.1 * g.1)).collect();
        let gi = pick(rng, &sq)?;
        let group = groups.remove(gi).0;
        let words: Vec<(usize, f64)> = candidates(group, v, key, place)
            .into_iter()
            .filter(|&(i, _)| !taken.contains(&lex[i].form(gender)) && !echoes(lex[i].form(gender)))
            .map(|(i, w)| {
                let a = &lex[i];
                let (b, z) = (a.use_.iter().any(|u| u == "bot"), a.use_.iter().any(|u| u == "zoo"));
                let fit = match (b, z) {
                    (true, true) => 1.0,
                    (true, false) => 0.3 + 0.7 * rb / (rb + rz),
                    (false, true) => 0.3 + 0.7 * rz / (rb + rz),
                    _ => 0.5,
                };
                (i, w * fit * (0.5 + 0.5 * style(style_seed, SALT_ADJ, i).min(2.0)))
            })
            .collect();
        if let Some(i) = pick(rng, &words) {
            return Some(lex[i].form(gender).to_string());
        }
    }
    None
}
