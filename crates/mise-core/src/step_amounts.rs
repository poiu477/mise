//! Amounts inside step text. Published steps are written for the base yield with the larger yield in
//! parentheses: "1 TBSP butter (2 TBSP for 4 servings)", "half the lime zest (all for 4)", "(For 4 servings,
//! use two baking sheets.)". A step is parsed once into parts, then rendered for any yield:
//! a published yield reads exactly as published; any other is derived from the ingredient's official amounts
//! or interpolated between the published ones, measured up in standard measures, and flagged.

use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::quantity::{Measure, Quantity, Unit, parse_number};
use crate::text::normalize_name;

/// One piece of a parsed step: text that never changes, or something that changes with the yield.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Part {
    /// Text that reads the same at every yield.
    Text {
        /// The text as written.
        text: String,
    },
    /// An amount: as written for the base yield, as written for other published yields, and the ingredient
    /// line it measures out, when the text names one.
    Amount {
        /// The amount for the base yield: 1 TBSP in "1 TBSP butter (2 TBSP for 4 servings)".
        base: Quantity,
        /// Amounts published for other yields, by servings: 2 TBSP for 4.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        alts: Vec<(f64, Quantity)>,
        /// The key of the ingredient line the amount measures out ("butter"), when the words after it name one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        line: Option<String>,
        /// Cooking water in a pan sauce: the share of it an open pan boils off at the base yield, which stays
        /// the same however many servings share the pan (see `docs/scaling-rules.md`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        boil_off: Option<f64>,
    },
    /// Words that change with the yield: "half the lime zest" → "all the lime zest".
    Words {
        /// The words for the base yield: "half".
        base: String,
        /// Words published for other yields, by servings: "all" for 4.
        alts: Vec<(f64, String)>,
    },
    /// A remark for larger yields, kept verbatim (with its leading space): shown above the base yield.
    Note {
        /// The yield the remark names: 4 in "(For 4 servings, use two baking sheets.)".
        from: f64,
        /// The remark as written.
        text: String,
    },
}

/// A step parsed once into parts, to render at any yield.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Template {
    /// The step in order, split where it changes with the yield.
    pub parts: Vec<Part>,
    /// A yield-dependent parenthetical the parser could not place; the published text is kept for it.
    #[serde(default)]
    pub unparsed: usize,
}

impl Template {
    /// Treat every amount as an ordinary one: for soups, stews and pots, whose water is the dish.
    pub fn drop_boil_off(&mut self) {
        for p in &mut self.parts {
            if let Part::Amount { boil_off, .. } = p {
                *boil_off = None;
            }
        }
    }

    /// The amount parts, in the order the step names them.
    pub fn amounts(&self) -> impl Iterator<Item = &Part> {
        self.parts
            .iter()
            .filter(|p| matches!(p, Part::Amount { .. }))
    }

    /// Any part varies by yield in the published text, placed or not.
    pub fn has_alts(&self) -> bool {
        self.unparsed > 0
            || self.parts.iter().any(|p| match p {
                Part::Amount { alts, .. } => !alts.is_empty(),
                Part::Words { .. } | Part::Note { .. } => true,
                Part::Text { .. } => false,
            })
    }
}

/// A number as steps write it: "1 1/2", "1-1/2", "2-¾", "1½", "1 / 2", "1.5", "½".
const NUM: &str = r"(?:\d+-(?:\d+\s*[⁄/∕]\s*\d+|[½⅓⅔¼¾⅛⅜⅝⅞])|\d+(?:\.\d+)?\s+\d+\s*[⁄/∕]\s*\d+|\d+\s?[½⅓⅔¼¾⅛⅜⅝⅞]|\d+\s*[⁄/∕]\s*\d+|\d+(?:\.\d+)?|[½⅓⅔¼¾⅛⅜⅝⅞])";
const UNIT: &str = r"(?i:tbsps?|tablespoons?|tsps?|teaspoons?|cups?|pints?|quarts?|fl\.? oz|oz|ounces?|lbs?|pounds?|grams?|g|ml|milliliters?|cloves?|sticks?|packets?|pinch(?:es)?)";

static QTY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!(r"({NUM})\s*({UNIT})\b")).unwrap());
/// "(… for 4 servings)", "(… for 4)".
static ALT: LazyLock<Regex> = LazyLock::new(|| {
    // A remark may follow the yield: "(5 TBSP for 4 servings; add more to taste)".
    Regex::new(r"(?i)\s*\(\s*([^()]*?)[\s,;]+for\s+(\d+)(?:\s+(?:servings?|people|portions))?(?:\s*[;,]\s*([^()]*?))?\s*\)").unwrap()
});
/// "(For 4 servings, use two baking sheets.)".
static NOTE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\s*\(\s*for\s+(\d+)\s+servings?\s*[,:]\s*[^()]*\)").unwrap());
/// A share or count word that a word-alternative replaces ("half the lime (whole lime for 4)").
static SHARE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(half|one-half|a third|one-third|two-thirds|a quarter|one-quarter|a fourth|three-fourths|three-quarters|one|two|three|four|all|whole)\b")
        .unwrap()
});
/// The largest yield a parenthetical may name.
const MAX_YIELD: f64 = 100.0;

/// "we used ½ tsp; 1 tsp", "we\nused ¾ tsp, 1½ tsp", "we used 1 tsp kosher salt; use 2 tsp".
static WE_USED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)^we\s+used\s+(.+?)\s*[;,]\s*(?:use\s+)?(.+)$").unwrap());

/// Water named just after an amount: "½ cup water", "¼ cup reserved pasta cooking water".
static WATER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\s*(?:of\s+)?(?:(?:hot|warm|cold|reserved|pasta|noodle|cooking)\s+)*water\b")
        .unwrap()
});
/// Dishes whose water is absorbed or served rather than boiled off: these scale normally.
static NOT_A_PAN_SAUCE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(rice|couscous|quinoa|farro|bulgur|orzo|grits|polenta|oats|risotto|soups?|stews?|chili|chowders?|bisques?|broth|ramen|pho)\b")
        .unwrap()
});
static REDUCES: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(simmer|reduc|thicken)").unwrap());
static PAN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(pans?|skillets?)\b").unwrap());
/// The share of a pan sauce's water boiled off at the base yield: simmered or reduced in a pan, or otherwise.
/// Fitted on 3,436 published 2- and 4-serving water amounts and checked on recipes left out of the fit.
const SIMMER_BOIL_OFF: f64 = 0.5;
const OTHER_BOIL_OFF: f64 = 0.2;
/// The most a recipe's own amounts may imply: more is a recipe that adds less water as it grows ("½ cup water
/// (⅓ cup for 4)"), which mise does not carry on extrapolating.
const MAX_BOIL_OFF: f64 = 2.0 / 3.0;
/// Water under ¼ cup (a slurry, a splash) is measured per serving.
const MIN_POT_WATER_TSP: f64 = 12.0;
/// Servings one pan takes: half again the largest yield the recipe is written for, counted as at least 4.
const PAN_ROOM: f64 = 1.5;
const MIN_PAN_YIELD: f64 = 4.0;

/// A title or step that is not a pan sauce: rice and grains, soups, stews and pots.
pub fn not_a_pan_sauce(text: &str) -> bool {
    NOT_A_PAN_SAUCE.is_match(text)
}

/// The share boiled off for an amount of water in this step, if it is cooking water in a pan sauce.
fn boil_off(text: &str, q: &Quantity, after: &str) -> Option<f64> {
    let tsp = q.in_unit(&Unit::Tsp)?;
    if tsp < MIN_POT_WATER_TSP - 1e-9 || !WATER.is_match(after) || not_a_pan_sauce(text) {
        return None;
    }
    Some(if REDUCES.is_match(text) && PAN.is_match(text) {
        SIMMER_BOIL_OFF
    } else {
        OTHER_BOIL_OFF
    })
}

struct Found {
    start: usize,
    end: usize,
    q: Quantity,
}

fn quantities(text: &str, offset: usize) -> Vec<Found> {
    QTY.captures_iter(text)
        .filter_map(|c| {
            let m = c.get(0).unwrap();
            // Not part of a range or a size ("2-3 TBSP" stays as written; "1-inch" never matches a unit).
            let before = text[..m.start()].chars().next_back();
            if before.is_some_and(|ch| {
                ch == '-'
                    || ch == '–'
                    || ch.is_alphanumeric()
                    || ch == '⁄'
                    || ch == '/'
                    || ch == '∕'
            }) {
                return None;
            }
            // A number read only in part ("4 / 6", not a recipe's fraction) is left as written.
            let number = c.get(1).unwrap().as_str().trim();
            let (amount, used) = parse_number(number)?;
            if used != number.len() {
                return None;
            }
            let unit = Unit::parse(c.get(2).unwrap().as_str())?;
            Some(Found {
                start: offset + m.start(),
                end: offset + m.end(),
                q: Quantity::new(amount, unit),
            })
        })
        .collect()
}

/// Ingredient lines as (line key, name) for linking amounts to what they measure.
/// The recipe's ingredient lines as (key, name), for linking an amount to the line it measures out:
/// `("butter", "Butter")`.
pub type Lines<'a> = &'a [(String, String)];

/// The word naming what an amount measures: "¼ cup water, …" → "water", "2 tsp of sugar" → "sugar".
fn noun(after: &str) -> Option<String> {
    let after = after.trim_start();
    let after = after.strip_prefix("of ").unwrap_or(after);
    let word: String = after
        .chars()
        .take_while(|c| c.is_alphabetic())
        .collect::<String>()
        .to_lowercase();
    let word = word.strip_suffix('s').map(str::to_string).unwrap_or(word);
    (word.len() > 1
        && !matches!(
            word.as_str(),
            "and" | "for" | "to" | "in" | "or" | "each" | "per" | "total"
        ))
    .then_some(word)
}

/// The line an amount measures: the longest line name that the words just after the amount begin with, as whole
/// words, in the singular or plural ("1 TBSP butter" → Butter, "1 TBSP teriyaki sauce" → Teriyaki Sauce, "½ cup
/// pea" → Peas; but "2 TBSP peanut butter" is not Peas).
fn link(after: &str, lines: Lines) -> Option<String> {
    let words = normalize_name(&after.chars().take(48).collect::<String>());
    let words = words.strip_prefix("of ").unwrap_or(&words);
    let begins_with = |name: &str| {
        words
            .strip_prefix(name)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
    };
    lines
        .iter()
        .filter_map(|(key, name)| {
            let n = normalize_name(name);
            let singular = n.strip_suffix('s').unwrap_or(&n);
            let named = [
                n.clone(),
                singular.to_string(),
                format!("{n}s"),
                format!("{n}es"),
            ]
            .iter()
            .any(|form| !form.is_empty() && begins_with(form));
            (!n.is_empty() && named).then(|| (n.len(), key.clone()))
        })
        .max()
        .map(|(_, k)| k)
}

/// Split a step's published text into parts: plain text, amounts with the alternatives its parentheticals give
/// ("(2 TBSP for 4 servings)"), yield-dependent words and remarks for larger yields. The parentheticals are
/// taken out, keeping any remark after the yield ("add more to taste"); one it can't place stays in the text
/// and counts in `unparsed`.
pub fn parse(text: &str, lines: Lines) -> Template {
    // Replacements as (start, end, part); gaps between them become text.
    let mut reps: Vec<(usize, usize, Part)> = Vec::new();
    let mut unparsed = 0;
    let mut used_spans: Vec<(usize, usize)> = Vec::new();

    let mut parens: Vec<(usize, usize, Option<regex::Captures>)> = Vec::new();
    for m in NOTE.find_iter(text) {
        parens.push((m.start(), m.end(), None));
    }
    for c in ALT.captures_iter(text) {
        let m = c.get(0).unwrap();
        if !parens
            .iter()
            .any(|(s, e, _)| m.start() < *e && *s < m.end())
        {
            parens.push((m.start(), m.end(), Some(c)));
        }
    }
    parens.sort_by_key(|p| p.0);

    let all_qty = quantities(text, 0);
    let in_paren = |pos: usize| parens.iter().any(|(s, e, _)| *s <= pos && pos < *e);
    let mut taken = vec![false; all_qty.len()];
    let mut prev_end = 0;

    for (start, end, caps) in &parens {
        let (start, end) = (*start, *end);
        // Only yields a kitchen cooks for; "(… for 0)" or "(for 99999)" is ordinary text.
        let named: Option<f64> = match caps {
            Some(c) => c[2].parse().ok(),
            None => NOTE
                .captures(&text[start..end])
                .and_then(|c| c[1].parse().ok()),
        };
        if !named.is_some_and(|n| (1.0..=MAX_YIELD).contains(&n)) {
            continue;
        }
        let Some(caps) = caps else {
            let from: f64 = NOTE
                .captures(&text[start..end])
                .and_then(|c| c[1].parse().ok())
                .unwrap_or(4.0);
            reps.push((
                start,
                end,
                Part::Note {
                    from,
                    text: text[start..end].to_string(),
                },
            ));
            prev_end = end;
            continue;
        };
        let inner = caps.get(1).unwrap();
        let servings: f64 = caps[2].parse().unwrap_or(4.0);

        // "salt (we used ½ tsp; 1 tsp for 4 servings)": both amounts inside the parentheses.
        // The words around the base amount stay ("(we used 1 tsp kosher salt)"); the alternative goes.
        if let Some(w) = WE_USED.captures(inner.as_str()) {
            let g1 = w.get(1).unwrap();
            let base = quantities(g1.as_str(), inner.start() + g1.start());
            let alt = quantities(w.get(2).unwrap().as_str(), 0);
            if let (Some(b), Some(a)) = (base.first(), alt.first()) {
                let g1_end = inner.start() + g1.end();
                reps.push((
                    start,
                    b.start,
                    Part::Text {
                        text: text[start..b.start].to_string(),
                    },
                ));
                let part = Part::Amount {
                    base: b.q.clone(),
                    alts: vec![(servings, a.q.clone())],
                    line: None,
                    boil_off: None,
                };
                reps.push((b.start, b.end, part));
                reps.push((
                    b.end,
                    end,
                    Part::Text {
                        text: text[b.end..g1_end].to_string() + ")",
                    },
                ));
                prev_end = end;
                continue;
            }
        }

        let alts = quantities(inner.as_str(), inner.start());
        if !alts.is_empty() {
            let usable = |i: usize, a: &Found| {
                let b = &all_qty[i];
                !taken[i]
                    && b.start >= prev_end
                    && b.end <= start
                    && !in_paren(b.start)
                    && b.q.unit.compatible(&a.q.unit)
            };
            // When every alternative names what it measures, pair it with the base amount naming the same thing,
            // whatever the order: "1 tsp cornstarch and ¼ cup water (½ cup water and 2 tsp cornstarch for 4)".
            let by_name: Option<Vec<(usize, Quantity)>> = alts
                .iter()
                .map(|a| {
                    let name = noun(&text[a.end..inner.end()])?;
                    let mut found = (0..all_qty.len()).filter(|&i| {
                        usable(i, a) && noun(&text[all_qty[i].end..]).as_ref() == Some(&name)
                    });
                    match (found.next(), found.next()) {
                        (Some(i), None) => Some((i, a.q.clone())),
                        _ => None,
                    }
                })
                .collect::<Option<Vec<_>>>()
                .filter(|pairs| {
                    let mut seen: Vec<usize> = pairs.iter().map(|p| p.0).collect();
                    seen.sort_unstable();
                    seen.dedup();
                    seen.len() == pairs.len()
                });
            // Otherwise pair each alternative, right to left, with the nearest unused base amount of the same kind
            // before the parentheses.
            let mut pairs = Vec::new();
            let mut ok = true;
            let mut cursor = all_qty.len();
            for a in alts.iter().rev().filter(|_| by_name.is_none()) {
                let found = (0..cursor).rev().find(|&i| {
                    let b = &all_qty[i];
                    !taken[i]
                        && b.start >= prev_end
                        && b.end <= start
                        && !in_paren(b.start)
                        && b.q.unit.compatible(&a.q.unit)
                });
                match found {
                    Some(i) => {
                        pairs.push((i, a.q.clone()));
                        cursor = i;
                    }
                    None => {
                        ok = false;
                        break;
                    }
                }
            }
            if let Some(named) = by_name {
                pairs = named;
            }
            if ok {
                for (i, alt) in pairs {
                    taken[i] = true;
                    let b = &all_qty[i];
                    let after = &text[b.end..];
                    let boil_off = boil_off(text, &b.q, after);
                    reps.push((
                        b.start,
                        b.end,
                        Part::Amount {
                            base: b.q.clone(),
                            alts: vec![(servings, alt)],
                            line: link(after, lines),
                            boil_off,
                        },
                    ));
                    used_spans.push((b.start, b.end));
                }
                // The remark after the yield, if any, holds at every yield.
                let remark = caps
                    .get(3)
                    .map(|m| m.as_str().trim())
                    .filter(|r| !r.is_empty());
                reps.push((
                    start,
                    end,
                    Part::Text {
                        text: remark.map(|r| format!(" ({r})")).unwrap_or_default(),
                    },
                ));
            } else {
                unparsed += 1;
            }
            prev_end = end;
            continue;
        }

        // A word alternative: the nearest share word before the parentheses.
        let window_start = prev_end.max(start.saturating_sub(60));
        let window_start = (window_start..=start)
            .find(|&i| text.is_char_boundary(i))
            .unwrap_or(start);
        let share = SHARE.find_iter(&text[window_start..start]).last();
        match share {
            Some(s) => {
                let s_start = window_start + s.start();
                let base = text[s_start..start].trim_end().to_string();
                let alt_words = inner.as_str().trim();
                let alt = if SHARE
                    .find(alt_words)
                    .is_some_and(|m| m.start() == 0 && m.end() == alt_words.len())
                {
                    // "all" replaces only the share word: "half the lime zest" → "all the lime zest".
                    format!(
                        "{alt_words}{}",
                        text[window_start + s.end()..start].trim_end()
                    )
                } else if alt_words.to_lowercase().starts_with("whole")
                    && base.to_lowercase().contains(" the ")
                {
                    format!("the {alt_words}")
                } else {
                    alt_words.to_string()
                };
                reps.push((
                    s_start,
                    s_start + base.len(),
                    Part::Words {
                        base,
                        alts: vec![(servings, alt)],
                    },
                ));
                reps.push((
                    start,
                    end,
                    Part::Text {
                        text: String::new(),
                    },
                ));
            }
            None => reps.push((
                start,
                end,
                Part::Note {
                    from: servings,
                    text: text[start..end].to_string(),
                },
            )),
        }
        prev_end = end;
    }

    // Amounts with no published alternative: kept as written, or scaled when the recipe never varies its text.
    for (i, f) in all_qty.iter().enumerate() {
        if !taken[i]
            && !in_paren(f.start)
            && !reps.iter().any(|(s, e, _)| f.start < *e && *s < f.end)
        {
            let after = &text[f.end..];
            let part = Part::Amount {
                base: f.q.clone(),
                alts: vec![],
                line: link(after, lines),
                boil_off: boil_off(text, &f.q, after),
            };
            reps.push((f.start, f.end, part));
        }
    }

    reps.sort_by_key(|r| (r.0, r.1));
    let mut parts = Vec::new();
    let mut at = 0;
    for (s, e, part) in reps {
        if s > at {
            parts.push(Part::Text {
                text: text[at..s].to_string(),
            });
        }
        parts.push(part);
        at = at.max(e);
    }
    if at < text.len() {
        parts.push(Part::Text {
            text: text[at..].to_string(),
        });
    }
    // Merge adjacent text.
    let mut merged: Vec<Part> = Vec::new();
    for p in parts {
        match (merged.last_mut(), &p) {
            (Some(Part::Text { text: a }), Part::Text { text: b }) => a.push_str(b),
            _ => merged.push(p),
        }
    }
    Template {
        parts: merged,
        unparsed,
    }
}

/// The yield a variant's step text is written for: half the yield its parentheticals name when that is
/// published ("(4 TBSP for 8)" means text for 4), else the largest published yield below it, else 2 when
/// published, else the smallest.
pub fn text_base<'a>(published: &[f64], templates: impl IntoIterator<Item = &'a Template>) -> f64 {
    let named = templates
        .into_iter()
        .flat_map(|t| t.parts.iter())
        .filter_map(|p| match p {
            Part::Amount { alts, .. } if !alts.is_empty() => {
                alts.iter().map(|a| a.0).reduce(f64::min)
            }
            Part::Words { alts, .. } => alts.iter().map(|a| a.0).reduce(f64::min),
            _ => None,
        })
        .reduce(f64::min);
    if let Some(n) = named {
        // Text names double its own yield ("for 4" over text for 2, "for 8" over text for 4).
        if published.iter().any(|y| (y - n / 2.0).abs() < 1e-9) {
            return n / 2.0;
        }
        if let Some(b) = published
            .iter()
            .copied()
            .filter(|y| *y < n)
            .reduce(f64::max)
        {
            return b;
        }
        return n / 2.0;
    }
    if published.iter().any(|y| (y - 2.0).abs() < 1e-9) {
        2.0
    } else {
        published.iter().copied().reduce(f64::min).unwrap_or(2.0)
    }
}

/// What a render needs to know about the variant.
pub struct Context<'a> {
    /// The yield the step text is written for.
    pub base: f64,
    /// Amounts without a published alternative scale with the yield (the recipe's text never varies by yield,
    /// as with a web import); otherwise they are the same at every yield, as in the seed's convention.
    pub scale_plain: bool,
    /// Official amount of an ingredient line at a yield.
    pub line_amount: &'a dyn Fn(&str, f64) -> Option<f64>,
}

/// A step as it reads at one yield, with what the cook should know about how it got there.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rendered {
    /// The step text at that yield.
    pub text: String,
    /// Some amount was derived rather than published.
    pub scaled: bool,
    /// Some wording was chosen from the nearest published yield and may not fit exactly.
    pub check: bool,
    /// The step names a yield mise could not place, so it reads as published: the cook checks its amounts.
    pub check_amounts: bool,
}

/// How a derived amount was reached, for the test report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// The amount the step publishes for this yield.
    Published,
    /// Scaled with the ingredient line's official amounts, which move with the yield the way the step does.
    FromLine,
    /// Between the published amounts for the yields on either side.
    Interpolated,
    /// In proportion to the nearest published yield, or to the base yield when nothing else is published.
    Proportional,
    /// Cooking water: part boiled off by the pan whatever the batch, part per serving.
    BoilOff,
    /// The base amount, which the step keeps at every yield.
    Unchanged,
}

/// One amount at a yield: the published value when there is one, otherwise derived. `use_alts` false
/// ignores published alternatives (used to test derivation against them).
pub fn amount_at(
    part: &Part,
    target: f64,
    ctx: &Context,
    use_alts: bool,
) -> Option<(Quantity, Method)> {
    let (q, m) = derive(part, target, ctx, use_alts)?;
    if matches!(m, Method::Published | Method::Unchanged) {
        return Some((q, m));
    }
    // A derived amount stays between the published amounts on either side of it: rounding, or deriving one
    // yield from the ingredient and the next from the text, must never give a larger yield less.
    let Part::Amount { base, alts, .. } = part else {
        return Some((q, m));
    };
    let mut points: Vec<(f64, &Quantity)> = vec![(ctx.base, base)];
    if use_alts {
        points.extend(alts.iter().map(|(s, a)| (*s, a)));
    }
    let Some(v) = q.in_unit(&base.unit) else {
        return Some((q, m));
    };
    let side = |below: bool| {
        points
            .iter()
            .filter(|p| if below { p.0 < target } else { p.0 > target })
            .min_by(|a, b| (a.0 - target).abs().total_cmp(&(b.0 - target).abs()))
            .and_then(|p| Some((p.1, p.1.in_unit(&base.unit)?)))
    };
    if let Some((lq, lv)) = side(true)
        && v < lv - 1e-9
    {
        return Some((lq.clone(), m));
    }
    if let Some((uq, uv)) = side(false)
        && v > uv + 1e-9
    {
        return Some((uq.clone(), m));
    }
    Some((q, m))
}

/// An amount as step text shows it: published as published, derived measured up, but never past the next
/// published amount (13.76 oz at 2 and 4 servings stays 13¾ oz at 3).
pub fn measure_at(part: &Part, target: f64, ctx: &Context) -> Option<(Measure, Method)> {
    let (q, m) = amount_at(part, target, ctx, true)?;
    if matches!(m, Method::Published | Method::Unchanged) {
        return Some((Measure(vec![q]), m));
    }
    let measured = q.measured();
    let Part::Amount { base, alts, .. } = part else {
        return Some((measured, m));
    };
    let next = std::iter::once((ctx.base, base))
        .chain(alts.iter().map(|(s, a)| (*s, a)))
        .filter(|p| p.0 > target)
        .min_by(|a, b| a.0.total_cmp(&b.0));
    if let Some((_, nq)) = next
        && let (Some(v), Some(nv)) = (measured.in_unit(&base.unit), nq.in_unit(&base.unit))
        && v > nv + 1e-9
    {
        return Some((Measure(vec![nq.clone()]), m));
    }
    Some((measured, m))
}

/// The published points of an amount as (yield, amount in the base unit, unit as written), by yield.
fn points(
    base: &Quantity,
    alts: &[(f64, Quantity)],
    ctx: &Context,
    use_alts: bool,
) -> Vec<(f64, f64, Unit)> {
    let mut points = vec![(ctx.base, base.amount, base.unit.clone())];
    if use_alts {
        points.extend(
            alts.iter()
                .filter(|(s, _)| (s - ctx.base).abs() > 1e-9)
                .filter_map(|(s, q)| Some((*s, q.in_unit(&base.unit)?, q.unit.clone()))),
        );
    }
    points.sort_by(|a, b| a.0.total_cmp(&b.0));
    points
}

/// How many pans cooking water for `target` servings assumes, given the largest yield the recipe is written for.
fn pans(largest: f64, target: f64) -> f64 {
    (target / (PAN_ROOM * largest.max(MIN_PAN_YIELD)))
        .ceil()
        .max(1.0)
}

/// Cooking water outside the published yields: what the pan boils off stays (once per pan), the rest goes with
/// the servings. The share boiled off comes from the recipe's own two nearest amounts when it publishes them,
/// else from the kind of step.
fn boiled_off_water(points: &[(f64, f64, Unit)], share: f64, target: f64) -> Option<Quantity> {
    let (lo, hi) = (points.first()?, points.last()?);
    let (near, other) = if target > hi.0 {
        (hi, points.len().checked_sub(2).map(|i| &points[i]))
    } else if target < lo.0 {
        (lo, points.get(1))
    } else {
        return None;
    };
    if near.0 <= 0.0 || near.1 <= 0.0 {
        return None;
    }
    let share = match other {
        // The amount both points share, on the line through them.
        Some(o) => {
            let per_serving = (near.1 - o.1) / (near.0 - o.0);
            ((near.1 - per_serving * near.0) / near.1).clamp(0.0, MAX_BOIL_OFF)
        }
        None => share,
    };
    let pans = if target > hi.0 {
        pans(hi.0, target)
    } else {
        1.0
    };
    let v = near.1 * (share * pans + (1.0 - share) * target / near.0);
    let v = Quantity::new(v, points[0].2.clone()).in_unit(&near.2)?;
    Some(Quantity::new(v, near.2.clone()))
}

/// The pans a step's cooking water assumes at `target`, when more than one.
pub fn pans_needed(t: &Template, target: f64, ctx: &Context) -> Option<u32> {
    t.parts
        .iter()
        .filter_map(|p| {
            let Part::Amount {
                base,
                alts,
                boil_off: Some(_),
                ..
            } = p
            else {
                return None;
            };
            let largest = points(base, alts, ctx, true).last()?.0;
            let boiled = matches!(amount_at(p, target, ctx, true), Some((_, Method::BoilOff)));
            (target > largest && boiled).then(|| pans(largest, target) as u32)
        })
        .max()
        .filter(|n| *n > 1)
}

/// " (For 12 servings, use 2 pans and divide everything between them.)"
pub fn pan_note(target: f64, pans: u32) -> String {
    format!(" (For {target} servings, use {pans} pans and divide everything between them.)")
}

fn derive(part: &Part, target: f64, ctx: &Context, use_alts: bool) -> Option<(Quantity, Method)> {
    let Part::Amount {
        base,
        alts,
        line,
        boil_off,
    } = part
    else {
        return None;
    };
    if (target - ctx.base).abs() < 1e-9 {
        return Some((base.clone(), Method::Published));
    }
    if use_alts && let Some((_, q)) = alts.iter().find(|(s, _)| (s - target).abs() < 1e-9) {
        return Some((q.clone(), Method::Published));
    }
    // Cooking water in a pan sauce, wherever mise would otherwise scale it in proportion.
    if let Some(share) =
        boil_off.filter(|_| ctx.base > 0.0 && (ctx.scale_plain || !alts.is_empty() || !use_alts))
        && let Some(q) = boiled_off_water(&points(base, alts, ctx, use_alts), share, target)
    {
        return Some((q, Method::BoilOff));
    }
    // The ingredient's official amounts, when they move with the yield the way the text does. Pantry lines
    // often repeat one amount for every yield ("¼ tsp salt" at 2 and 4) and say nothing about the step. Only
    // for amounts the text varies (or text that never varies): "Reserve ½ cup potato cooking liquid" with no
    // alternative is the same at every yield, whatever the potatoes do.
    let varies = !alts.is_empty() || ctx.scale_plain || !use_alts;
    if let Some(line) = line.as_ref().filter(|_| varies)
        && let (Some(lb), Some(lt)) = (
            (ctx.line_amount)(line, ctx.base),
            (ctx.line_amount)(line, target),
        )
    {
        let agrees =
            |s: f64, q: &Quantity| match ((ctx.line_amount)(line, s), q.in_unit(&base.unit)) {
                (Some(ls), Some(qa)) if base.amount > 0.0 => {
                    ((ls / lb) - (qa / base.amount)).abs() <= 0.15 * (qa / base.amount)
                }
                _ => true,
            };
        let consistent = !use_alts || alts.iter().all(|(s, q)| agrees(*s, q));
        // The line must move across the yields it is published for (base and its double), not merely when
        // extended past them: a flat pantry line (1 tsp sugar for 2 and for 4) says nothing about the step.
        let moves =
            (ctx.line_amount)(line, ctx.base * 2.0).is_some_and(|l2| (l2 - lb).abs() > 1e-9);
        if lb > 0.0 && moves && consistent {
            return Some((base.scaled(lt / lb), Method::FromLine));
        }
    }
    let alts: Vec<&(f64, Quantity)> = if use_alts {
        alts.iter().collect()
    } else {
        vec![]
    };
    let alts: Vec<&(f64, Quantity)> = alts
        .into_iter()
        .filter(|(s, _)| (s - ctx.base).abs() > 1e-9)
        .collect();
    // Between published yields: interpolated. Outside them: in proportion to the nearest one, so an amount
    // never runs down to nothing below the smallest yield ("½ cup (1½ cups for 4)" at 1 serving is ¼ cup).
    if !alts.is_empty() && ctx.base > 0.0 {
        let mut points: Vec<(f64, f64)> = vec![(ctx.base, base.amount)];
        points.extend(
            alts.iter()
                .filter_map(|(s, q)| Some((*s, q.in_unit(&base.unit)?))),
        );
        if points.len() > 1
            && let Some((v, _)) = crate::servings::amount_at(&points, target)
        {
            let near =
                crate::servings::nearest(&points.iter().map(|p| p.0).collect::<Vec<_>>(), target)
                    .unwrap_or(ctx.base);
            let unit = alts
                .iter()
                .find(|(s, _)| (s - near).abs() < 1e-9)
                .map_or(base.unit.clone(), |(_, q)| q.unit.clone());
            let v = Quantity::new(v.max(0.0), base.unit.clone())
                .in_unit(&unit)
                .unwrap_or(v);
            return Some((Quantity::new(v, unit), Method::Interpolated));
        }
    }
    if ctx.base <= 0.0 {
        return Some((base.clone(), Method::Unchanged));
    }
    if ctx.scale_plain || !alts.is_empty() || !use_alts {
        return Some((base.scaled(target / ctx.base), Method::Proportional));
    }
    Some((base.clone(), Method::Unchanged))
}

/// The step at `target` servings: published amounts as published, others derived and measured up, words from
/// the nearest published yield, remarks for larger yields, and a note to use more pans where one is too small.
///
/// ```
/// use mise_core::step_amounts::{Context, parse, render};
///
/// let lines = [("stock".to_string(), "Vegetable Stock".to_string())];
/// let step = parse("Pour in ⅓ cup stock (⅔ cup for 4 servings) and stir.", &lines);
/// let ctx = Context { base: 2.0, scale_plain: false, line_amount: &|_, _| None };
///
/// // A published yield reads as published.
/// assert_eq!(render(&step, 4.0, &ctx).text, "Pour in ⅔ cup stock and stir.");
/// // 3 servings lies between them: ½ cup, marked as derived.
/// let three = render(&step, 3.0, &ctx);
/// assert_eq!(three.text, "Pour in ½ cup stock and stir.");
/// assert!(three.scaled);
/// // 5 servings is ⅚ cup in proportion to 4, measured up: 1 cup would be 20% over.
/// assert_eq!(render(&step, 5.0, &ctx).text, "Pour in ¾ cup + 1½ TBSP stock and stir.");
/// ```
pub fn render(t: &Template, target: f64, ctx: &Context) -> Rendered {
    let at_base = (target - ctx.base).abs() < 1e-9;
    let mut out = Rendered {
        check_amounts: t.unparsed > 0 && !at_base,
        ..Default::default()
    };
    for p in &t.parts {
        match p {
            Part::Text { text } => out.text.push_str(text),
            Part::Amount { .. } => {
                let (q, m) = measure_at(p, target, ctx).expect("an amount part");
                out.scaled |= !matches!(m, Method::Published | Method::Unchanged);
                out.text.push_str(&q.to_string());
            }
            Part::Words { base, alts } => {
                if at_base {
                    out.text.push_str(base);
                    continue;
                }
                let exact = alts.iter().find(|(s, _)| (s - target).abs() < 1e-9);
                let choice = exact.map(|(_, w)| w.as_str()).unwrap_or_else(|| {
                    out.check = true;
                    // The nearest published wording; ties go to the larger yield.
                    let mut options: Vec<(f64, &str)> =
                        alts.iter().map(|(s, w)| (*s, w.as_str())).collect();
                    options.push((ctx.base, base.as_str()));
                    options.sort_by(|a, b| {
                        (a.0 - target)
                            .abs()
                            .total_cmp(&(b.0 - target).abs())
                            .then(b.0.total_cmp(&a.0))
                    });
                    options[0].1
                });
                out.text.push_str(choice);
            }
            Part::Note { from, text } => {
                if target > ctx.base {
                    out.check |= (target - from).abs() > 1e-9;
                    out.text.push_str(text);
                }
            }
        }
    }
    if let Some(n) = pans_needed(t, target, ctx) {
        out.text.push_str(&pan_note(target, n));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines() -> Vec<(String, String)> {
        vec![
            ("butter".into(), "Butter".into()),
            ("teriyaki".into(), "Teriyaki Sauce".into()),
            ("lime".into(), "Lime".into()),
        ]
    }

    fn ctx(base: f64, f: &dyn Fn(&str, f64) -> Option<f64>) -> Context<'_> {
        Context {
            base,
            scale_plain: false,
            line_amount: f,
        }
    }

    fn none(_: &str, _: f64) -> Option<f64> {
        None
    }

    #[test]
    fn amount_with_alternative() {
        let t = parse(
            "Melt 1 TBSP butter (2 TBSP for 4 servings) in a pan.",
            &lines(),
        );
        assert_eq!(t.unparsed, 0);
        let c = ctx(2.0, &none);
        assert_eq!(render(&t, 2.0, &c).text, "Melt 1 TBSP butter in a pan.");
        assert_eq!(render(&t, 4.0, &c).text, "Melt 2 TBSP butter in a pan.");
        let six = render(&t, 6.0, &c);
        assert_eq!(six.text, "Melt 3 TBSP butter in a pan.");
        assert!(six.scaled);
        assert!(matches!(&t.parts[1], Part::Amount { line: Some(l), .. } if l == "butter"));
    }

    #[test]
    fn short_form_and_cups() {
        let t = parse("Whisk in ½ cup water (1 cup for 4). Simmer.", &lines());
        let c = ctx(2.0, &none);
        assert_eq!(render(&t, 4.0, &c).text, "Whisk in 1 cup water. Simmer.");
        assert_eq!(render(&t, 3.0, &c).text, "Whisk in ¾ cup water. Simmer.");
    }

    #[test]
    fn several_amounts_in_one_parenthetical() {
        let text = "Add vinegar, 2 TBSP water, 1 tsp sugar, and a pinch of salt (4 TBSP water and 2 tsp sugar for 4 servings); stir.";
        let t = parse(text, &lines());
        assert_eq!(t.unparsed, 0);
        let c = ctx(2.0, &none);
        assert_eq!(
            render(&t, 4.0, &c).text,
            "Add vinegar, 4 TBSP water, 2 tsp sugar, and a pinch of salt; stir."
        );
    }

    #[test]
    fn alternatives_pair_by_name_in_any_order() {
        let t = parse(
            "Combine vinegar, 1 tsp cornstarch and 1/4 cup water. (1/2 cup water and 2 tsp cornstarch for 4). Set aside.",
            &lines(),
        );
        assert_eq!(t.unparsed, 0);
        let c = ctx(2.0, &none);
        assert_eq!(
            render(&t, 4.0, &c).text,
            "Combine vinegar, 2 tsp cornstarch and ½ cup water.. Set aside."
        );
    }

    #[test]
    fn we_used() {
        let t = parse(
            "Season with salt (we used ½ tsp; 1 tsp for 4 servings) and pepper.",
            &lines(),
        );
        let c = ctx(2.0, &none);
        assert_eq!(
            render(&t, 2.0, &c).text,
            "Season with salt (we used ½ tsp) and pepper."
        );
        assert_eq!(
            render(&t, 4.0, &c).text,
            "Season with salt (we used 1 tsp) and pepper."
        );
    }

    #[test]
    fn share_words() {
        let t = parse(
            "Stir in half the lime zest (all for 4 servings) and juice from half the lime (whole lime for 4 servings).",
            &lines(),
        );
        let c = ctx(2.0, &none);
        assert_eq!(
            render(&t, 2.0, &c).text,
            "Stir in half the lime zest and juice from half the lime."
        );
        assert_eq!(
            render(&t, 4.0, &c).text,
            "Stir in all the lime zest and juice from the whole lime."
        );
        let three = render(&t, 3.0, &c);
        assert!(three.check);
    }

    #[test]
    fn we_used_variants_keep_their_words() {
        let c = ctx(2.0, &none);
        let t = parse(
            "Season with salt (we
used 1 tsp kosher salt; use 2 tsp for 4 servings) and pepper.",
            &lines(),
        );
        assert_eq!(
            render(&t, 4.0, &c).text,
            "Season with salt (we
used 2 tsp kosher salt) and pepper."
        );
        let t = parse("Add salt (we used ¾ tsp, 1½ tsp for 4 servings).", &lines());
        assert_eq!(render(&t, 2.0, &c).text, "Add salt (we used ¾ tsp).");
    }

    #[test]
    fn never_runs_to_nothing_below_the_smallest_yield() {
        let t = parse("Stir in ½ cup water (1½ cups for 4).", &lines());
        let c = ctx(2.0, &none);
        assert_eq!(render(&t, 1.0, &c).text, "Stir in ¼ cup water.");
        assert_eq!(render(&t, 3.0, &c).text, "Stir in 1 cup water.");
    }

    #[test]
    fn remarks_after_the_yield_stay() {
        let t = parse(
            "Stir in 2½ TBSP hoisin sauce (5 TBSP for 4 servings; add more to taste), then serve.",
            &lines(),
        );
        assert_eq!(t.unparsed, 0);
        let c = ctx(2.0, &none);
        assert_eq!(
            render(&t, 2.0, &c).text,
            "Stir in 2½ TBSP hoisin sauce (add more to taste), then serve."
        );
        assert_eq!(
            render(&t, 4.0, &c).text,
            "Stir in 5 TBSP hoisin sauce (add more to taste), then serve."
        );
        assert_eq!(
            render(&t, 5.0, &c).text,
            "Stir in ⅓ cup + 2¾ tsp hoisin sauce (add more to taste), then serve."
        );
    }

    #[test]
    fn amounts_the_text_keeps_fixed_ignore_their_line() {
        let lines = vec![("p".to_string(), "Chickpeas".to_string())];
        let t = parse(
            "Reserve ½ cup chickpeas canning liquid, then drain. Add 1 TBSP butter (2 TBSP for 4).",
            &lines,
        );
        let line = |k: &str, s: f64| -> Option<f64> { (k == "p").then_some(s * 6.0) };
        let c = ctx(2.0, &line);
        assert!(render(&t, 4.0, &c).text.starts_with("Reserve ½ cup"));
        assert!(render(&t, 6.0, &c).text.starts_with("Reserve ½ cup"));
    }

    #[test]
    fn text_that_never_varies_scales_steadily() {
        let t = parse(
            "Add remaining Italian seasoning, 1 tsp sugar, and water.",
            &lines(),
        );
        let c = Context {
            base: 2.0,
            scale_plain: true,
            line_amount: &none,
        };
        let at = |n: f64| render(&t, n, &c).text;
        assert_eq!(
            at(4.0),
            "Add remaining Italian seasoning, 2 tsp sugar, and water."
        );
        assert_eq!(
            at(5.0),
            "Add remaining Italian seasoning, 2½ tsp sugar, and water."
        );
        assert_eq!(
            at(6.0),
            "Add remaining Italian seasoning, 1 TBSP sugar, and water."
        );
    }

    #[test]
    fn division_slash_fractions() {
        let t = parse(
            "Stir in stock concentrate and 1∕3 cup water (2⁄3 cup for 4 servings).",
            &lines(),
        );
        let c = ctx(2.0, &none);
        assert_eq!(
            render(&t, 2.0, &c).text,
            "Stir in stock concentrate and ⅓ cup water."
        );
        assert_eq!(
            render(&t, 4.0, &c).text,
            "Stir in stock concentrate and ⅔ cup water."
        );
    }

    #[test]
    fn spaced_and_hyphenated_fractions_read_whole() {
        let t = parse(
            "Whisk in 1 / 2 cup water (1 cup for 4 servings) and 1-1/2 tsp sugar.",
            &lines(),
        );
        let c = ctx(2.0, &none);
        assert_eq!(
            render(&t, 2.0, &c).text,
            "Whisk in ½ cup water and 1½ tsp sugar."
        );
        assert_eq!(
            render(&t, 4.0, &c).text,
            "Whisk in 1 cup water and 1½ tsp sugar."
        );
        assert_eq!(
            render(&t, 3.0, &c).text,
            "Whisk in ¾ cup water and 1½ tsp sugar."
        );
    }

    #[test]
    fn a_spaced_slash_that_is_no_recipe_fraction_stays_as_written() {
        let t = parse("Divide 4 / 6 cups of the rice between bowls.", &lines());
        assert_eq!(t.amounts().count(), 0);
        let c = ctx(2.0, &none);
        assert_eq!(
            render(&t, 3.0, &c).text,
            "Divide 4 / 6 cups of the rice between bowls."
        );
    }

    #[test]
    fn an_amount_links_to_a_line_by_whole_words() {
        let lines = vec![
            ("peas".to_string(), "Peas".to_string()),
            ("pb".to_string(), "Peanut Butter".to_string()),
            ("rice".to_string(), "Rice".to_string()),
        ];
        let linked = |text: &str| {
            parse(text, &lines).amounts().find_map(|p| match p {
                Part::Amount { line, .. } => line.clone(),
                _ => None,
            })
        };
        assert_eq!(
            linked("Stir in 2 TBSP peanut butter.").as_deref(),
            Some("pb")
        );
        assert_eq!(linked("Add ½ cup peas.").as_deref(), Some("peas"));
        assert_eq!(linked("Add ½ cup peanuts.").as_deref(), None);
        assert_eq!(linked("Add 1 cup ricotta.").as_deref(), None);
    }

    use proptest::prelude::*;

    /// A lowercase word of `len` letters.
    fn word(len: std::ops::Range<usize>) -> impl Strategy<Value = String> {
        prop::collection::vec(prop::char::range('a', 'z'), len).prop_map(String::from_iter)
    }

    proptest! {
        #[test]
        fn a_line_links_only_when_its_name_ends_at_a_word(name in word(2..9), more in word(1..7)) {
            // "peas" + "nut" is not peas; the name with a plural "s" or "es" is.
            prop_assume!(!matches!(more.as_str(), "s" | "es") && name != "of");
            let lines = vec![("x".to_string(), name.clone())];
            let link_of = |text: &str| {
                parse(text, &lines).amounts().find_map(|p| match p {
                    Part::Amount { line, .. } => line.clone(),
                    _ => None,
                })
            };
            prop_assert_eq!(link_of(&format!("Add 1 cup {name}{more}, then stir.")), None);
            prop_assert_eq!(link_of(&format!("Add 1 cup {name}, then stir.")), Some("x".to_string()));
            prop_assert_eq!(link_of(&format!("Add 1 cup {name}s, then stir.")), Some("x".to_string()));
        }

        #[test]
        fn a_spaced_fraction_in_a_step_is_the_fraction(
            n in 1u32..=3, d in prop::sample::select(vec![4u32, 8]),
        ) {
            let t = parse(&format!("Pour in {n} / {d} cup stock."), &[]);
            let base = t.amounts().find_map(|p| match p {
                Part::Amount { base, .. } => Some(base.clone()),
                _ => None,
            });
            prop_assert_eq!(base, Some(Quantity::new(f64::from(n) / f64::from(d), Unit::Cup)));
        }
    }

    #[test]
    fn a_flat_pantry_line_does_not_drive_the_step() {
        let lines = vec![("s".to_string(), "Sugar".to_string())];
        let t = parse("Add 1 tsp sugar and water.", &lines);
        // 1 tsp for 2 and for 4, extended past 4 in proportion (as the API's lookup does).
        let line = |k: &str, sv: f64| -> Option<f64> {
            (k == "s").then_some(if sv <= 4.0 { 1.0 } else { sv / 4.0 })
        };
        let c = Context {
            base: 2.0,
            scale_plain: true,
            line_amount: &line,
        };
        assert_eq!(render(&t, 4.0, &c).text, "Add 2 tsp sugar and water.");
        assert_eq!(render(&t, 5.0, &c).text, "Add 2½ tsp sugar and water.");
    }

    #[test]
    fn notes_for_larger_yields() {
        let t = parse(
            "Roast on the top rack. (For 4 servings, use two baking sheets.) Then flip.",
            &lines(),
        );
        let c = ctx(2.0, &none);
        assert_eq!(
            render(&t, 2.0, &c).text,
            "Roast on the top rack. Then flip."
        );
        assert_eq!(
            render(&t, 4.0, &c).text,
            "Roast on the top rack. (For 4 servings, use two baking sheets.) Then flip."
        );
    }

    #[test]
    fn derives_from_official_line_amounts() {
        let t = parse(
            "Add 1 TBSP teriyaki sauce (2 TBSP for 4 servings).",
            &lines(),
        );
        let line = |k: &str, s: f64| -> Option<f64> {
            if k != "teriyaki" {
                return None;
            }
            Some(match s as i32 {
                2 => 4.0,
                3 => 6.0,
                4 => 8.0,
                _ => return None,
            })
        };
        let c = ctx(2.0, &line);
        let three = render(&t, 3.0, &c);
        assert_eq!(three.text, "Add 1½ TBSP teriyaki sauce.");
        assert!(three.scaled);
    }

    #[test]
    fn leaves_ranges_and_sizes_alone() {
        let t = parse(
            "Form into 10-12 1 1⁄2-inch meatballs; cook 3-4 minutes at 425 degrees.",
            &lines(),
        );
        assert!(t.amounts().next().is_none());
    }

    #[test]
    fn plain_amounts_follow_the_recipe() {
        let t = parse("Add ½ cup water.", &lines());
        let fixed = ctx(2.0, &none);
        assert_eq!(render(&t, 4.0, &fixed).text, "Add ½ cup water.");
        let scaling = Context {
            base: 2.0,
            scale_plain: true,
            line_amount: &none,
        };
        // Part of the water boils off whatever the batch, so twice the servings is a little under twice the water.
        assert_eq!(render(&t, 4.0, &scaling).text, "Add ¾ cup + 2½ TBSP water.");
    }

    #[test]
    fn pan_sauce_water_keeps_what_the_pan_boils_off() {
        let t = parse(
            "Add ½ cup water to the pan and simmer until thickened.",
            &lines(),
        );
        assert!(
            matches!(&t.parts[1], Part::Amount { boil_off: Some(s), .. } if *s == SIMMER_BOIL_OFF)
        );
        let c = Context {
            base: 2.0,
            scale_plain: true,
            line_amount: &none,
        };
        // Half boiled off, half per serving: ½ × (½ + ½ × 2).
        assert_eq!(
            render(&t, 4.0, &c).text,
            "Add ¾ cup water to the pan and simmer until thickened."
        );
        // Past one pan's room (6 servings here) each pan boils off its own share, and the step says so.
        assert_eq!(
            render(&t, 8.0, &c).text,
            "Add 1½ cups water to the pan and simmer until thickened. (For 8 servings, use 2 pans and divide everything between them.)"
        );
    }

    #[test]
    fn pan_sauce_water_follows_the_recipes_own_shape() {
        // ¾ cup for 2 and 1 cup for 4: ½ cup is boiled off, ⅛ cup goes with each serving.
        let t = parse(
            "Stir in ¾ cup water (1 cup for 4 servings) and simmer in the pan.",
            &lines(),
        );
        let c = ctx(2.0, &none);
        assert_eq!(
            render(&t, 6.0, &c).text,
            "Stir in 1¼ cups water and simmer in the pan."
        );
    }

    #[test]
    fn water_that_is_the_dish_scales_normally() {
        let c = Context {
            base: 2.0,
            scale_plain: true,
            line_amount: &none,
        };
        for text in [
            "Add 1 cup water and the rice to the pot; simmer.",
            "Add 1 cup water to the pan with the stock; simmer for the soup.",
        ] {
            let t = parse(text, &lines());
            assert!(
                t.amounts()
                    .all(|p| matches!(p, Part::Amount { boil_off: None, .. })),
                "{text}"
            );
            assert!(render(&t, 4.0, &c).text.contains("2 cups water"), "{text}");
        }
        // A slurry is measured per serving.
        let t = parse(
            "Whisk 2 TBSP water with the cornstarch, add to the pan and simmer.",
            &lines(),
        );
        assert_eq!(
            render(&t, 4.0, &c).text,
            "Whisk ¼ cup water with the cornstarch, add to the pan and simmer."
        );
        // Soups by title.
        let mut t = parse("Add ½ cup water to the pan and simmer.", &lines());
        assert!(not_a_pan_sauce("Creamy Tomato Soup"));
        t.drop_boil_off();
        assert_eq!(
            render(&t, 4.0, &c).text,
            "Add 1 cup water to the pan and simmer."
        );
    }

    #[test]
    fn a_yield_it_cannot_place_reads_as_published_and_asks_for_a_check() {
        let t = parse(
            "Add broth and1 TBSP butter (2 TBSP for 4 servings) to the pot.",
            &lines(),
        );
        assert_eq!(t.unparsed, 1);
        assert!(t.has_alts());
        let published = "Add broth and1 TBSP butter (2 TBSP for 4 servings) to the pot.";
        let c = ctx(2.0, &none);
        let base = render(&t, 2.0, &c);
        assert_eq!(base.text, published);
        assert!(!base.check_amounts);
        let four = render(&t, 4.0, &c);
        assert_eq!(four.text, published);
        assert!(four.check_amounts);
    }

    #[test]
    fn round_trips_through_json() {
        let t = parse("Melt 1 TBSP butter (2 TBSP for 4 servings).", &lines());
        let back: Template = serde_json::from_str(&serde_json::to_string(&t).unwrap()).unwrap();
        assert_eq!(back, t);
    }
}
