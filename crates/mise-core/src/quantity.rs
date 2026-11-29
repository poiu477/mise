//! Kitchen quantities: reading amounts as recipes write them ("1 1⁄2 TBSP", "¾ cup", "2 cloves"), converting
//! between units, scaling, and rounding to amounts a cook can measure.

use std::fmt;

use serde::{Deserialize, Serialize};

/// A unit as cooks use it. Volume and weight units convert within their family; counts never convert.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    /// Teaspoon, "tsp"; volume amounts add up in teaspoons.
    Tsp,
    /// Tablespoon, "TBSP": 3 tsp.
    Tbsp,
    /// Cup: 16 TBSP, 48 tsp.
    Cup,
    /// Fluid ounce, "fl oz": 2 TBSP.
    FlOz,
    /// US pint: 2 cups.
    Pint,
    /// US quart: 4 cups.
    Quart,
    /// Milliliter, "ml".
    Ml,
    /// Liter, "L".
    L,
    /// Ounce of weight, "oz".
    Oz,
    /// Pound, "lb": 16 oz.
    Lb,
    /// Gram, "g"; weights add up in grams.
    G,
    /// Kilogram, "kg".
    Kg,
    /// A pinch: a sixteenth of a teaspoon where it has to convert, otherwise a measure of its own.
    Pinch,
    /// A countable item, holding its noun as written ("clove", "wedge"); empty for a bare number.
    Count(String),
}

/// What a unit measures. Amounts convert only within one family: cups to tablespoons, ounces to grams.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    /// Spoons, cups, fluid ounces, pints, quarts, milliliters and liters.
    Volume,
    /// Ounces, pounds, grams and kilograms.
    Weight,
    /// Items: "2 cloves", "1 can".
    Count,
    /// Pinches, kept apart so "a pinch of salt" never reads as "0.06 tsp".
    Pinch,
}

impl Unit {
    /// Recognise a unit word as recipes and the seed data spell it.
    pub fn parse(word: &str) -> Option<Unit> {
        let w = word.trim().trim_end_matches('.').to_lowercase();
        let w = w.split(" (").next().unwrap_or(&w); // "teaspoon (tsp)", "ounce(oz)" → the first word
        let w = w.split('(').next().unwrap_or(w).trim();
        Some(match w {
            "tsp" | "tsps" | "teaspoon" | "teaspoons" => Unit::Tsp,
            "tbsp" | "tbsps" | "tablespoon" | "tablespoons" | "tbs" => Unit::Tbsp,
            "cup" | "cups" => Unit::Cup,
            "fl oz" | "fluid ounce" | "fluid ounces" => Unit::FlOz,
            "pt" | "pts" | "pint" | "pints" => Unit::Pint,
            "qt" | "qts" | "quart" | "quarts" => Unit::Quart,
            "ml" | "milliliter" | "milliliters" | "millilitre" | "millilitres" => Unit::Ml,
            "l" | "liter" | "liters" | "litre" | "litres" => Unit::L,
            "oz" | "ounce" | "ounces" => Unit::Oz,
            "lb" | "lbs" | "pound" | "pounds" => Unit::Lb,
            "g" | "gram" | "grams" => Unit::G,
            "kg" | "kilogram" | "kilograms" => Unit::Kg,
            "pinch" | "pinches" => Unit::Pinch,
            "unit" | "units" | "pick" | "picks" | "" => Unit::Count(String::new()),
            "clove" | "cloves" | "thumb" | "thumbs" | "slice" | "slices" | "piece" | "pieces"
            | "sprig" | "sprigs" | "can" | "cans" | "jar" | "jars" | "box" | "boxes" | "bunch"
            | "bunches" | "head" | "heads" | "stalk" | "stalks" | "pack" | "packs" | "bun"
            | "buns" | "tube" | "tubes" | "wedge" | "wedges" | "stick" | "sticks" | "packet"
            | "packets" => Unit::Count(singular(w).to_string()),
            _ => return None,
        })
    }

    /// What the unit measures: TBSP is a volume, oz a weight, "clove" a count.
    pub fn family(&self) -> Family {
        match self {
            Unit::Tsp
            | Unit::Tbsp
            | Unit::Cup
            | Unit::FlOz
            | Unit::Pint
            | Unit::Quart
            | Unit::Ml
            | Unit::L => Family::Volume,
            Unit::Oz | Unit::Lb | Unit::G | Unit::Kg => Family::Weight,
            Unit::Pinch => Family::Pinch,
            Unit::Count(_) => Family::Count,
        }
    }

    /// Size in the family's base unit: teaspoons for volume, grams for weight, 1 otherwise.
    fn size(&self) -> f64 {
        match self {
            Unit::Tsp => 1.0,
            Unit::Tbsp => 3.0,
            Unit::Cup => 48.0,
            Unit::FlOz => 6.0,
            Unit::Pint => 96.0,
            Unit::Quart => 192.0,
            Unit::Ml => 1.0 / 4.929,
            Unit::L => 1000.0 / 4.929,
            Unit::Oz => 28.3495,
            Unit::Lb => 453.592,
            Unit::G => 1.0,
            Unit::Kg => 1000.0,
            Unit::Pinch | Unit::Count(_) => 1.0,
        }
    }

    /// Two units measure the same kind of thing (count nouns must match).
    pub fn compatible(&self, other: &Unit) -> bool {
        match (self, other) {
            (Unit::Count(a), Unit::Count(b)) => a == b || a.is_empty() || b.is_empty(),
            _ => self.family() == other.family(),
        }
    }
}

fn plural(noun: &str) -> String {
    match noun {
        "whole" => noun.to_string(),
        "loaf" => "loaves".to_string(),
        _ if noun.ends_with("ch") || noun.ends_with('x') => format!("{noun}es"),
        _ => format!("{noun}s"),
    }
}

fn singular(w: &str) -> &str {
    match w {
        "boxes" => "box",
        "bunches" => "bunch",
        _ => w.strip_suffix('s').unwrap_or(w),
    }
}

/// An amount in a unit: "1½ TBSP", "2 cloves". It shows in kitchen style ("1½ TBSP"); `exact` shows the
/// amount as it is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Quantity {
    /// How many of `unit`: 1.5 in "1½ TBSP".
    pub amount: f64,
    /// What the amount is counted in.
    pub unit: Unit,
}

impl Quantity {
    /// The amount in the unit as given, unrounded.
    pub fn new(amount: f64, unit: Unit) -> Self {
        Quantity { amount, unit }
    }

    /// The amount times `factor`, in the same unit and unrounded: ¾ cup scaled by 2 is 1½ cups.
    pub fn scaled(&self, factor: f64) -> Quantity {
        Quantity {
            amount: self.amount * factor,
            unit: self.unit.clone(),
        }
    }

    /// The amount expressed in `unit`, when the two convert.
    pub fn in_unit(&self, unit: &Unit) -> Option<f64> {
        self.unit
            .compatible(unit)
            .then(|| self.amount * self.unit.size() / unit.size())
    }

    /// Same amount within 2% once both are in one unit.
    pub fn same_as(&self, other: &Quantity) -> bool {
        other.in_unit(&self.unit).is_some_and(|b| {
            (self.amount - b).abs() <= 0.02 * self.amount.abs().max(b.abs()) + 1e-9
        })
    }

    /// The same amount in the clearest words, for a published amount: 3 tsp reads as 1 TBSP and 6 tsp as 2 TBSP,
    /// and a source's pinches stored as decimals (0.06 tsp, a "large pinch" as 0.12 tsp) read as pinches again.
    /// Measurable amounts are never moved: ⅛ tsp stays ⅛ tsp.
    pub fn tidied(&self) -> Quantity {
        let a = self.amount;
        match self.unit {
            Unit::Tsp if a >= 3.0 && is_multiple(a / 3.0, 0.5) => {
                Quantity::new(a / 3.0, Unit::Tbsp)
            }
            Unit::Tsp if a > 0.0 && a < 0.25 && (a - round_to(a, 0.125)).abs() > 0.004 => {
                Quantity::new((a / PINCH_TSP).round().max(1.0), Unit::Pinch)
            }
            _ => self.clone(),
        }
    }

    /// Round to something a cook can measure: spoons to ⅛ tsp (½ for tablespoons), cups to quarters and
    /// thirds, weights to the nearest half ounce, counts to halves. Moves between tsp, TBSP and cup when the
    /// amount reads better in the next unit.
    pub fn rounded(&self) -> Quantity {
        let a = self.amount;
        if a <= 0.0 {
            return self.clone();
        }
        match &self.unit {
            Unit::Tsp => {
                if a >= 3.0 && is_multiple(a / 3.0, 0.5) {
                    return Quantity::new(a / 3.0, Unit::Tbsp).rounded();
                }
                // Less than a sixteenth of a teaspoon is a pinch.
                if a < 0.0625 {
                    return Quantity::new(1.0, Unit::Pinch);
                }
                let step = if a < 1.0 { 0.125 } else { 0.25 };
                Quantity::new(round_to(a, step).max(0.125), Unit::Tsp)
            }
            Unit::Tbsp => {
                if a < 0.5 {
                    return Quantity::new(a * 3.0, Unit::Tsp).rounded();
                }
                if a >= 8.0 {
                    return Quantity::new(a / 16.0, Unit::Cup).rounded();
                }
                Quantity::new(round_to(a, 0.5), Unit::Tbsp)
            }
            Unit::Cup => {
                if a < 0.25 {
                    return Quantity::new(a * 16.0, Unit::Tbsp).rounded();
                }
                Quantity::new(round_cup(a), Unit::Cup)
            }
            Unit::Pint | Unit::Quart => {
                Quantity::new(a * self.unit.size() / 48.0, Unit::Cup).rounded()
            }
            // Nothing positive rounds to zero: small amounts move to the next smaller unit or keep the smallest
            // measurable step.
            // Below a quarter ounce (a few sprigs of herbs) the amount stays as small as it is.
            Unit::Oz | Unit::FlOz if a < 0.25 => {
                Quantity::new(round_to(a, 0.01).max(0.01), self.unit.clone())
            }
            Unit::Oz | Unit::FlOz => Quantity::new(
                round_to(a, if a < 1.0 { 0.25 } else { 0.5 }),
                self.unit.clone(),
            ),
            Unit::Lb if a < 0.25 => Quantity::new(a * 16.0, Unit::Oz).rounded(),
            Unit::Lb => Quantity::new(round_to(a, 0.25), Unit::Lb),
            Unit::G | Unit::Ml => Quantity::new(
                round_to(a, if a >= 20.0 { 5.0 } else { 1.0 }).max(1.0),
                self.unit.clone(),
            ),
            Unit::Kg if a < 0.05 => Quantity::new(a * 1000.0, Unit::G).rounded(),
            Unit::L if a < 0.05 => Quantity::new(a * 1000.0, Unit::Ml).rounded(),
            Unit::Kg | Unit::L => Quantity::new(round_to(a, 0.05), self.unit.clone()),
            // Whole and half items; quarters below one; slivers (0.07 of a thumb of ginger) as they are.
            Unit::Count(_) if a < 0.25 => {
                Quantity::new(round_to(a, 0.01).max(0.01), self.unit.clone())
            }
            Unit::Count(_) if a < 1.0 => Quantity::new(round_to(a, 0.25), self.unit.clone()),
            Unit::Count(_) => Quantity::new(round_to(a, 0.5), self.unit.clone()),
            Unit::Pinch => self.clone(),
        }
    }

    /// The amount as a cook measures it, never less: spoons and cups as one standard measure where that is at
    /// most 5% over, else the fewest that come closest ("1 tsp + 1 pinch"); weights up to the next half ounce
    /// (quarter below one), pounds included ("1 lb 2 oz"); counts up to the next half (quarter below one). An
    /// amount a hair over a measure, by up to the 0.6% a source's stored decimals put it over, counts as that
    /// measure: ⅔ cup stored as 0.67 is ⅔ cup.
    ///
    /// ```
    /// use mise_core::quantity::{Quantity, Unit};
    ///
    /// // 0.31 cup is 14.88 tsp: ⅓ cup would be 7.5% over, so the two measures that come closest.
    /// assert_eq!(Quantity::new(0.31, Unit::Cup).measured().to_string(), "¼ cup + 1 TBSP");
    /// // 1.04 TBSP: one tablespoon would be short, and 1 TBSP + ⅛ tsp is within 5%.
    /// assert_eq!(Quantity::new(1.04, Unit::Tbsp).measured().to_string(), "1 TBSP + ⅛ tsp");
    /// // Weights go up to the next half ounce, counts to the next half.
    /// assert_eq!(Quantity::new(13.2, Unit::Oz).measured().to_string(), "13½ oz");
    /// assert_eq!(Quantity::new(1.12, Unit::Lb).measured().to_string(), "1 lb 2 oz");
    /// assert_eq!(Quantity::new(1.2, Unit::Count("clove".into())).measured().to_string(), "1½ cloves");
    /// ```
    pub fn measured(&self) -> Measure {
        let a = self.amount;
        if a <= 0.0 {
            return Measure(vec![self.clone()]);
        }
        let up = |step: f64| vec![Quantity::new(ceil_to(a, step), self.unit.clone())];
        Measure(match &self.unit {
            Unit::Tsp | Unit::Tbsp | Unit::Cup | Unit::Pint | Unit::Quart => {
                spoons(self.in_unit(&Unit::Tsp).unwrap_or(a))
            }
            Unit::Pinch => up(1.0),
            Unit::FlOz => up(0.5),
            Unit::Ml | Unit::G => up(if a >= 20.0 { 5.0 } else { 1.0 }),
            Unit::L | Unit::Kg if a < 0.05 => {
                return Quantity::new(
                    a * 1000.0,
                    if self.unit == Unit::L {
                        Unit::Ml
                    } else {
                        Unit::G
                    },
                )
                .measured();
            }
            Unit::L | Unit::Kg => up(0.05),
            Unit::Lb => return pounds(a),
            Unit::Oz | Unit::Count(_) if a < 0.25 => up(0.01),
            Unit::Oz | Unit::Count(_) if a < 1.0 => up(0.25),
            Unit::Oz | Unit::Count(_) => up(0.5),
        })
    }
}

/// A pinch, as sources convert it: a sixteenth of a teaspoon.
pub const PINCH_TSP: f64 = 1.0 / 16.0;

/// Sources store some measures a hair over (⅔ cup as 0.67, half a percent over), so an amount this close over one
/// counts as it. Relative, because a derived amount carries the stored amount's error times the scale: ⅔ cup stored
/// as 0.67 and tripled is 2.01 cups, which is 2 cups.
const SLACK: f64 = 0.006;
/// How far over one standard measure may go before a smaller one is added to it instead.
const SIMPLER: f64 = 0.05;

/// An amount as a cook measures it: one standard measure, or a few added up.
#[derive(Debug, Clone, PartialEq)]
pub struct Measure(pub Vec<Quantity>);

impl Measure {
    /// The whole amount in `unit`, when every part converts (a pinch counts as a sixteenth of a teaspoon).
    pub fn in_unit(&self, unit: &Unit) -> Option<f64> {
        self.0
            .iter()
            .map(|q| match q.unit {
                Unit::Pinch => Quantity::new(q.amount * PINCH_TSP, Unit::Tsp).in_unit(unit),
                _ => q.in_unit(unit),
            })
            .sum()
    }
}

impl fmt::Display for Measure {
    /// "1 tsp + 1 pinch", "¼ cup + 1 TBSP"; pounds and ounces as one weight, "1 lb 14 oz".
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let parts: Vec<String> = self.0.iter().map(Quantity::to_string).collect();
        let weight = matches!(
            self.0.as_slice(),
            [
                Quantity { unit: Unit::Lb, .. },
                Quantity { unit: Unit::Oz, .. }
            ]
        );
        f.write_str(&parts.join(if weight { " " } else { " + " }))
    }
}

/// Pounds measured up to the next half ounce: a quarter pound reads in pounds ("1¼ lb"), less than a pound in
/// ounces ("10 oz"), and anything else in pounds and ounces ("1 lb 14 oz"), as the shopping list writes it.
fn pounds(lb: f64) -> Measure {
    let oz = Quantity::new(lb * 16.0, Unit::Oz).measured();
    let oz = oz.0[0].amount;
    if oz >= 4.0 && is_multiple(oz, 4.0) {
        return Measure(vec![Quantity::new(oz / 16.0, Unit::Lb)]);
    }
    if oz < 16.0 {
        return Measure(vec![Quantity::new(oz, Unit::Oz)]);
    }
    let whole = (oz / 16.0).floor();
    Measure(vec![
        Quantity::new(whole, Unit::Lb),
        Quantity::new(oz - whole * 16.0, Unit::Oz),
    ])
}

/// `a` up to the next multiple of `step`, at least one step.
fn ceil_to(a: f64, step: f64) -> f64 {
    (a * (1.0 - SLACK) / step).ceil().max(1.0) * step
}

/// Cups, tablespoons, teaspoons and a pinch adding up to at least `tsp`: the fewest measures within 5% over,
/// else the closest.
fn spoons(tsp: f64) -> Vec<Quantity> {
    // Largest first, so that of two equally good answers the one in bigger measures is kept.
    const CUP_PARTS: [f64; 6] = [0.75, 2.0 / 3.0, 0.5, 1.0 / 3.0, 0.25, 0.0];
    const TBSP: [f64; 7] = [3.5, 3.0, 2.5, 2.0, 1.5, 1.0, 0.0];
    const TSP: [f64; 13] = [
        2.75, 2.5, 2.25, 2.0, 1.75, 1.5, 1.25, 1.0, 0.75, 0.5, 0.25, 0.125, 0.0,
    ];
    if !tsp.is_finite() || tsp > 1e6 {
        return vec![Quantity::new(tsp / 48.0, Unit::Cup)];
    }
    let need = tsp * (1.0 - SLACK);
    let within = tsp * (1.0 + SIMPLER) + 1e-9;
    // (parts, total, measures): the best within 5% by fewest parts, and the closest overall.
    let mut simple: Option<(usize, f64, [f64; 4])> = None;
    let mut closest: Option<(usize, f64, [f64; 4])> = None;
    // Fewer whole cups than this can't reach the amount with the smaller measures.
    let fewest = ((need - 48.0) / 48.0).floor().max(0.0) as u32;
    for whole in (fewest..=(tsp / 48.0).ceil() as u32).rev() {
        for frac in CUP_PARTS {
            let cups = whole as f64 + frac;
            for t in TBSP {
                for s in TSP {
                    for p in [0.0, 1.0] {
                        let total = cups * 48.0 + t * 3.0 + s + p * PINCH_TSP;
                        if total < need - 1e-9 || total <= 0.0 {
                            continue;
                        }
                        let m = [cups, t, s, p];
                        let parts = m.iter().filter(|x| **x > 0.0).count();
                        if total <= within
                            && simple.is_none_or(|b| (parts, total) < (b.0, b.1 - 1e-9))
                        {
                            simple = Some((parts, total, m));
                        }
                        if closest.is_none_or(|b| {
                            total < b.1 - 1e-9 || (total < b.1 + 1e-9 && parts < b.0)
                        }) {
                            closest = Some((parts, total, m));
                        }
                    }
                }
            }
        }
    }
    let Some((_, _, [cups, t, s, p])) = simple.or(closest) else {
        return vec![Quantity::new(tsp, Unit::Tsp)];
    };
    [
        (cups, Unit::Cup),
        (t, Unit::Tbsp),
        (s, Unit::Tsp),
        (p, Unit::Pinch),
    ]
    .into_iter()
    .filter(|(a, _)| *a > 0.0)
    .map(|(a, u)| Quantity::new(a, u))
    .collect()
}

fn round_to(a: f64, step: f64) -> f64 {
    (a / step).round() * step
}

fn is_multiple(a: f64, step: f64) -> bool {
    ((a / step) - (a / step).round()).abs() < 1e-6
}

/// Cups round to the nearest quarter or third.
fn round_cup(a: f64) -> f64 {
    let whole = a.floor();
    let frac = a - whole;
    let best = [0.0, 0.25, 1.0 / 3.0, 0.5, 2.0 / 3.0, 0.75, 1.0]
        .into_iter()
        .min_by(|x, y| (x - frac).abs().total_cmp(&(y - frac).abs()))
        .unwrap();
    whole + best
}

const GLYPHS: &[(f64, &str)] = &[
    (0.125, "⅛"),
    (0.25, "¼"),
    (1.0 / 3.0, "⅓"),
    (0.375, "⅜"),
    (0.5, "½"),
    (0.625, "⅝"),
    (2.0 / 3.0, "⅔"),
    (0.75, "¾"),
    (0.875, "⅞"),
];

/// "1½", "¾", "2"; falls back to a trimmed decimal when no kitchen fraction fits. A positive amount never
/// reads as "0" (some sources record traces such as 0.004 oz).
pub fn format_amount(a: f64) -> String {
    if a > 0.0 && a < 0.01 {
        return "<0.01".to_string();
    }
    let whole = a.floor();
    let frac = a - whole;
    // Within 2% of a kitchen fraction reads as that fraction (a published 0.99 TBSP is 1 TBSP); a positive
    // amount never reads as 0.
    if frac < 0.02 && whole >= 1.0 {
        return format!("{whole}");
    }
    if frac > 0.98 {
        return format!("{}", whole + 1.0);
    }
    match GLYPHS.iter().find(|(v, _)| (v - frac).abs() < 0.021) {
        Some((_, g)) if whole == 0.0 => (*g).to_string(),
        Some((_, g)) => format!("{whole}{g}"),
        None => {
            let s = format!("{a:.2}");
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        }
    }
}

/// The amount as it is: a kitchen fraction only where it is one (within a source's two-decimal rounding, so
/// 0.33 is ⅓), else up to two decimals.
///
/// ```
/// use mise_core::quantity::format_exact;
///
/// assert_eq!(format_exact(0.33), "⅓");
/// assert_eq!(format_exact(2.25), "2¼");
/// // Not a kitchen fraction, so not rounded to one: the shopping list adds amounts up exactly.
/// assert_eq!(format_exact(1.3), "1.3");
/// ```
pub fn format_exact(a: f64) -> String {
    let whole = a.floor();
    let frac = a - whole;
    if frac < 0.005 || frac > 0.995 {
        return format!("{}", a.round());
    }
    match GLYPHS.iter().find(|(v, _)| (v - frac).abs() < 0.005) {
        Some((_, g)) if whole == 0.0 => (*g).to_string(),
        Some((_, g)) => format!("{whole}{g}"),
        None => decimal(a),
    }
}

/// Up to two decimals, trailing zeros dropped; never "0" for a positive amount.
pub fn decimal(a: f64) -> String {
    if a > 0.0 && a < 0.005 {
        return "0.01".to_string();
    }
    let s = format!("{a:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

impl Quantity {
    /// Like the display, but the amount exactly as it is: "1.3 cups", "2¼ oz".
    pub fn exact(&self) -> String {
        self.worded(format_exact(self.amount))
    }

    fn worded(&self, n: String) -> String {
        let plural = self.amount > 1.0 + 1e-9;
        let unit = match &self.unit {
            Unit::Tsp => "tsp".to_string(),
            Unit::Tbsp => "TBSP".to_string(),
            Unit::Cup => if plural { "cups" } else { "cup" }.to_string(),
            Unit::FlOz => "fl oz".to_string(),
            Unit::Pint => if plural { "pints" } else { "pint" }.to_string(),
            Unit::Quart => if plural { "quarts" } else { "quart" }.to_string(),
            Unit::Ml => "ml".to_string(),
            Unit::L => "L".to_string(),
            Unit::Oz => "oz".to_string(),
            Unit::Lb => "lb".to_string(),
            Unit::G => "g".to_string(),
            Unit::Kg => "kg".to_string(),
            Unit::Pinch => if plural { "pinches" } else { "pinch" }.to_string(),
            Unit::Count(noun) if noun.is_empty() => return n,
            Unit::Count(noun) => {
                if plural {
                    self::plural(noun)
                } else {
                    noun.clone()
                }
            }
        };
        format!("{n} {unit}")
    }
}

impl fmt::Display for Quantity {
    /// In the house style of the seed's step text: "1½ TBSP", "¾ cup", "2 cups", "1 tsp", "10 oz".
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.worded(format_amount(self.amount)))
    }
}

/// Read a number at the start of `s` as recipes write it: "2", "1.5", "½", "1½", "1 1⁄2", "3/4", "1 ½", "1-1/2".
/// A slash with spaces round it ("1 / 2") makes a fraction only where it reads as a recipe's: less than one, in
/// halves, thirds, quarters, eighths or sixteenths; "serves 4 / 6" is 4. Returns the value and how many bytes it
/// used.
pub fn parse_number(s: &str) -> Option<(f64, usize)> {
    let glyph = |c: char| {
        GLYPHS
            .iter()
            .find(|(_, g)| g.starts_with(c))
            .map(|(v, _)| *v)
    };
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    let digits = &s[..i];
    if i == 0 {
        // A lone glyph or a fraction like "3/4" can't start here without digits; a glyph can.
        let c = s.chars().next()?;
        return glyph(c).map(|v| (v, c.len_utf8()));
    }
    let mut value: f64 = digits.parse().ok()?;
    // Decimal.
    if s[i..].starts_with('.') && s[i + 1..].starts_with(|c: char| c.is_ascii_digit()) {
        let mut j = i + 1;
        while j < bytes.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
        return Some((s[..j].parse().ok()?, j));
    }
    // "3/4", "3⁄4" or "3 / 4" directly. Text extracted from printed cards sometimes loses the space in a mixed
    // number: "11⁄2" is 1½ and "31⁄4" is 3¼ (a recipe never writes 5½ as eleven halves).
    if let Some((den, used, spaced)) = fraction_tail(&s[i..])
        && (!spaced || recipe_fraction(value, den))
    {
        let n = value as u64;
        if !spaced && n >= 10 && den <= 16.0 && !n.is_multiple_of(10) && ((n % 10) as f64) < den {
            return Some(((n / 10) as f64 + (n % 10) as f64 / den, i + used));
        }
        return Some((value / den, i + used));
    }
    // "1-1/2", "2-¾": a hyphen joining a whole number to its fraction. A range never runs down to less than its
    // start, so this is one and a half, not one to a half.
    if let Some(after) = s[i..].strip_prefix('-')
        && let Some((part, used)) = fraction(after)
        && part < 1.0
    {
        return Some((value + part, i + 1 + used));
    }
    // Mixed number: "1½", "1 ½", "1 1⁄2".
    let rest = &s[i..];
    let trimmed = rest.trim_start_matches(' ');
    let skipped = rest.len() - trimmed.len();
    if skipped <= 1 {
        if let Some(c) = trimmed.chars().next()
            && let Some(v) = glyph(c)
        {
            return Some((value + v, i + skipped + c.len_utf8()));
        }
        if skipped == 1 {
            let mut j = 0;
            let tb = trimmed.as_bytes();
            while j < tb.len() && tb[j].is_ascii_digit() {
                j += 1;
            }
            if j > 0
                && let Some((den, used, spaced)) = fraction_tail(&trimmed[j..])
                && let Ok(num) = trimmed[..j].parse::<f64>()
                && (!spaced || recipe_fraction(num, den))
            {
                value += num / den;
                return Some((value, i + skipped + j + used));
            }
        }
    }
    Some((value, i))
}

/// The denominators recipes write: halves, thirds, quarters, eighths, and sixteenths for a pinch.
const RECIPE_DENOMINATORS: [f64; 5] = [2.0, 3.0, 4.0, 8.0, 16.0];

/// Whether a fraction written with spaces round its slash reads as a recipe's amount: less than one, over a
/// denominator recipes use. "1 / 2 cup" is half a cup, but "serves 4 / 6" and "3 / 2" are not fractions.
fn recipe_fraction(num: f64, den: f64) -> bool {
    num < den && RECIPE_DENOMINATORS.contains(&den)
}

/// "/4", "⁄4" (fraction slash) or "∕4" (division slash, in some extracted text) → (4, bytes used, whether spaces
/// stand round the slash, as in " / 4"). A spaced fraction counts only where [`recipe_fraction`] says it is one.
fn fraction_tail(s: &str) -> Option<(f64, usize, bool)> {
    let spaced = |t: &str| t.len() - t.trim_start_matches(' ').len();
    let before = spaced(s);
    let sep = match s[before..].chars().next()? {
        '/' => 1,
        c @ ('⁄' | '∕') => c.len_utf8(),
        _ => return None,
    };
    let after = spaced(&s[before + sep..]);
    let start = before + sep + after;
    let n = s[start..].bytes().take_while(u8::is_ascii_digit).count();
    if n == 0 {
        return None;
    }
    let den: f64 = s[start..start + n].parse().ok()?;
    (den > 0.0).then_some((den, start + n, before + after > 0))
}

/// A fraction at the start of `s`: a glyph ("¾") or digits over digits ("1/2", "1 ⁄ 2"), with the bytes it used.
fn fraction(s: &str) -> Option<(f64, usize)> {
    if let Some(c) = s.chars().next()
        && let Some((v, _)) = GLYPHS.iter().find(|(_, g)| g.starts_with(c))
    {
        return Some((*v, c.len_utf8()));
    }
    let n = s.bytes().take_while(u8::is_ascii_digit).count();
    let num: f64 = s.get(..n).filter(|d| !d.is_empty())?.parse().ok()?;
    let (den, used, spaced) = fraction_tail(&s[n..])?;
    (!spaced || recipe_fraction(num, den)).then_some((num / den, n + used))
}

/// Number words used in step text ("juice from one lemon wedge (two wedges for 4)").
pub fn number_word(w: &str) -> Option<f64> {
    Some(match w.to_lowercase().as_str() {
        "a" | "an" | "one" | "whole" | "a whole" => 1.0,
        "two" => 2.0,
        "three" => 3.0,
        "four" => 4.0,
        "five" => 5.0,
        "six" => 6.0,
        "eight" => 8.0,
        "half" | "half a" | "a half" | "one-half" => 0.5,
        "a third" | "one-third" | "one third" => 1.0 / 3.0,
        "a quarter" | "one-quarter" | "a fourth" | "one-fourth" => 0.25,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(a: f64, u: Unit) -> Quantity {
        Quantity::new(a, u)
    }

    #[test]
    fn parses_numbers_as_written() {
        assert_eq!(parse_number("2 TBSP"), Some((2.0, 1)));
        assert_eq!(parse_number("½ cup"), Some((0.5, '½'.len_utf8())));
        assert_eq!(parse_number("1½ cups").map(|x| x.0), Some(1.5));
        assert_eq!(parse_number("1 1⁄2 tsp").map(|x| x.0), Some(1.5));
        assert_eq!(parse_number("1⁄2 TBSP").map(|x| x.0), Some(0.5));
        assert_eq!(parse_number("3/4 tsp").map(|x| x.0), Some(0.75));
        assert_eq!(parse_number("1.5 oz").map(|x| x.0), Some(1.5));
        assert_eq!(parse_number("1 ½ cups").map(|x| x.0), Some(1.5));
        assert_eq!(parse_number("10 oz").map(|x| x.0), Some(10.0));
        assert_eq!(parse_number("cup"), None);
        assert_eq!(parse_number("11⁄2 tsp").map(|x| x.0), Some(1.5));
        assert_eq!(parse_number("31⁄4 cups").map(|x| x.0), Some(3.25));
        assert_eq!(
            parse_number("12⁄3 cups").map(|x| x.0),
            Some(1.0 + 2.0 / 3.0)
        );
        assert_eq!(parse_number("1⁄2 tsp").map(|x| x.0), Some(0.5));
        assert_eq!(parse_number("1∕3 cup").map(|x| x.0), Some(1.0 / 3.0));
    }

    #[test]
    fn a_spaced_slash_makes_a_fraction_only_where_a_recipe_would() {
        /// The number read and what is left after it.
        fn read(s: &str) -> Option<(f64, &str)> {
            parse_number(s).map(|(v, used)| (v, &s[used..]))
        }
        assert_eq!(read("1 / 2 cup"), Some((0.5, " cup")));
        assert_eq!(read("3 ⁄ 4 tsp"), Some((0.75, " tsp")));
        assert_eq!(read("1 / 16 tsp"), Some((1.0 / 16.0, " tsp")));
        assert_eq!(read("1 1 / 2 cups"), Some((1.5, " cups")));
        assert_eq!(read("2-1 / 4 cups"), Some((2.25, " cups")));
        // Not a recipe's fraction: the first number stands alone.
        assert_eq!(read("4 / 6 servings"), Some((4.0, " / 6 servings")));
        assert_eq!(read("3 / 2 cups"), Some((3.0, " / 2 cups")));
        assert_eq!(read("1 / 5 cup"), Some((1.0, " / 5 cup")));
        assert_eq!(read("1 4 / 6 cups"), Some((1.0, " 4 / 6 cups")));
        // Glued forms are left as they were, over any denominator.
        assert_eq!(read("3/4 cup"), Some((0.75, " cup")));
        assert_eq!(read("5⁄6 cup"), Some((5.0 / 6.0, " cup")));
        assert_eq!(read("11⁄2 tsp"), Some((1.5, " tsp")));
        assert_eq!(read("3/2 cups"), Some((1.5, " cups")));
    }

    #[test]
    fn recognises_units() {
        assert_eq!(Unit::parse("TBSP"), Some(Unit::Tbsp));
        assert_eq!(Unit::parse("teaspoon (tsp)"), Some(Unit::Tsp));
        assert_eq!(Unit::parse("tablespoon (tbsp)"), Some(Unit::Tbsp));
        assert_eq!(Unit::parse("ounce(oz)"), Some(Unit::Oz));
        assert_eq!(Unit::parse("cloves"), Some(Unit::Count("clove".into())));
        assert_eq!(Unit::parse("pick"), Some(Unit::Count(String::new())));
        assert_eq!(Unit::parse("minutes"), None);
    }

    #[test]
    fn rounds_to_measurable_amounts() {
        assert_eq!(q(0.3, Unit::Tsp).rounded(), q(0.25, Unit::Tsp));
        assert_eq!(q(1.4, Unit::Tsp).rounded(), q(1.5, Unit::Tsp));
        assert_eq!(q(4.5, Unit::Tsp).rounded(), q(1.5, Unit::Tbsp));
        assert_eq!(q(1.2, Unit::Tbsp).rounded(), q(1.0, Unit::Tbsp));
        assert_eq!(q(1.25, Unit::Tbsp).rounded(), q(1.5, Unit::Tbsp));
        assert_eq!(q(0.25, Unit::Tbsp).rounded(), q(0.75, Unit::Tsp));
        assert_eq!(q(0.7, Unit::Cup).rounded(), q(2.0 / 3.0, Unit::Cup));
        assert_eq!(q(0.125, Unit::Cup).rounded(), q(2.0, Unit::Tbsp));
        assert_eq!(q(7.3, Unit::Oz).rounded(), q(7.5, Unit::Oz));
        assert_eq!(q(0.03, Unit::Oz).rounded(), q(0.03, Unit::Oz));
        assert_eq!(q(0.03, Unit::Tsp).rounded(), q(1.0, Unit::Pinch));
        assert_eq!(format_amount(0.99), "1");
        assert_eq!(format_amount(0.016), "0.02");
        assert_eq!(format_amount(2.52), "2½");
        assert_eq!(
            q(1.3, Unit::Count("clove".into())).rounded(),
            q(1.5, Unit::Count("clove".into()))
        );
        assert_eq!(
            q(0.7, Unit::Count("lime".into())).rounded(),
            q(0.75, Unit::Count("lime".into()))
        );
        assert_eq!(
            q(0.035, Unit::Count("thumb".into())).rounded(),
            q(0.04, Unit::Count("thumb".into()))
        );
    }

    #[test]
    fn measures_up_in_standard_spoons_and_cups() {
        let m = |a: f64, u: Unit| q(a, u).measured().to_string();
        assert_eq!(m(1.05, Unit::Tsp), "1 tsp + 1 pinch");
        assert_eq!(m(1.0, Unit::Tsp), "1 tsp");
        assert_eq!(m(0.9, Unit::Tsp), "1 tsp");
        assert_eq!(m(0.3, Unit::Tsp), "¼ tsp + 1 pinch");
        assert_eq!(m(4.5, Unit::Tsp), "1½ TBSP");
        assert_eq!(m(2.6, Unit::Tbsp), "2½ TBSP + ½ tsp");
        assert_eq!(m(1.1, Unit::Cup), "1 cup + 1½ TBSP");
        assert_eq!(m(3.7, Unit::Cup), "3¾ cups");
        assert_eq!(m(0.03, Unit::Tsp), "1 pinch");
        // Of two that add up the same, the bigger measures.
        assert_eq!(m(13.0, Unit::Tsp), "¼ cup + 1 tsp");
        // A source's ⅓ and ⅔ cup stored as 0.33 and 0.67 are those, and 0.495 cup (between them) is ½ cup.
        assert_eq!(m(0.33, Unit::Cup), "⅓ cup");
        assert_eq!(m(0.67, Unit::Cup), "⅔ cup");
        assert_eq!(m(0.495, Unit::Cup), "½ cup");
        assert_eq!(
            q(1.05, Unit::Tsp).measured().in_unit(&Unit::Tsp),
            Some(1.0625)
        );
    }

    #[test]
    fn measures_weights_and_counts_up() {
        let m = |a: f64, u: Unit| q(a, u).measured().to_string();
        assert_eq!(m(7.3, Unit::Oz), "7½ oz");
        assert_eq!(m(7.0, Unit::Oz), "7 oz");
        assert_eq!(m(0.6, Unit::Oz), "¾ oz");
        assert_eq!(m(1.12, Unit::Lb), "1 lb 2 oz");
        assert_eq!(m(1.2, Unit::Count("clove".into())), "1½ cloves");
        assert_eq!(m(0.3, Unit::Count("lime".into())), "½ lime");
        assert_eq!(m(2.2, Unit::Pinch), "3 pinches");
        assert_eq!(m(212.0, Unit::G), "215 g");
    }

    #[test]
    fn tidies_published_amounts_without_changing_them() {
        assert_eq!(q(3.0, Unit::Tsp).tidied().to_string(), "1 TBSP");
        assert_eq!(q(6.0, Unit::Tsp).tidied().to_string(), "2 TBSP");
        assert_eq!(q(2.25, Unit::Tsp).tidied().to_string(), "2¼ tsp");
        assert_eq!(q(0.06, Unit::Tsp).tidied().to_string(), "1 pinch");
        assert_eq!(q(0.068, Unit::Tsp).tidied().to_string(), "1 pinch");
        assert_eq!(q(0.12, Unit::Tsp).tidied().to_string(), "2 pinches");
        assert_eq!(q(0.18, Unit::Tsp).tidied().to_string(), "3 pinches");
        assert_eq!(q(0.125, Unit::Tsp).tidied().to_string(), "⅛ tsp");
        assert_eq!(q(0.5, Unit::Tsp).tidied().to_string(), "½ tsp");
    }

    #[test]
    fn formats_in_house_style() {
        assert_eq!(q(1.5, Unit::Tbsp).to_string(), "1½ TBSP");
        assert_eq!(q(0.75, Unit::Cup).to_string(), "¾ cup");
        assert_eq!(q(2.0, Unit::Cup).to_string(), "2 cups");
        assert_eq!(q(0.125, Unit::Tsp).to_string(), "⅛ tsp");
        assert_eq!(q(2.0, Unit::Count("clove".into())).to_string(), "2 cloves");
        assert_eq!(q(2.0, Unit::Count("bunch".into())).to_string(), "2 bunches");
        assert_eq!(q(2.0, Unit::Count("box".into())).to_string(), "2 boxes");
        assert_eq!(q(1.5, Unit::Count("loaf".into())).to_string(), "1½ loaves");
        assert_eq!(q(2.0, Unit::Count("whole".into())).to_string(), "2 whole");
        assert_eq!(q(0.3, Unit::Oz).to_string(), "0.3 oz");
        assert_eq!(q(0.004, Unit::Oz).to_string(), "<0.01 oz");
    }

    #[test]
    fn compares_across_units() {
        assert!(q(3.0, Unit::Tsp).same_as(&q(1.0, Unit::Tbsp)));
        assert!(q(0.25, Unit::Cup).same_as(&q(4.0, Unit::Tbsp)));
        assert!(!q(1.0, Unit::Tbsp).same_as(&q(1.0, Unit::Oz)));
    }

    #[test]
    fn pounds_measure_up_to_the_next_half_ounce() {
        let m = |a: f64| q(a, Unit::Lb).measured().to_string();
        // A quarter pound reads in pounds; anything else is pounds and the ounces over, as the shopping list writes it.
        assert_eq!(m(1.5), "1½ lb");
        assert_eq!(m(1.25), "1¼ lb");
        assert_eq!(m(1.875), "1 lb 14 oz");
        assert_eq!(m(1.01), "1 lb ½ oz");
        assert_eq!(m(2.21), "2 lb 3½ oz");
        // Under a pound, ounces.
        assert_eq!(m(0.6), "10 oz");
        assert_eq!(m(0.75), "¾ lb");
    }

    #[test]
    fn quarts_and_pints_are_volumes_and_sticks_and_packets_count() {
        let cups = |word: &str| Unit::parse(word).and_then(|u| q(1.0, u).in_unit(&Unit::Cup));
        assert_eq!(cups("quart"), Some(4.0));
        assert_eq!(cups("quarts"), Some(4.0));
        assert_eq!(cups("qt"), Some(4.0));
        assert_eq!(cups("pint"), Some(2.0));
        assert_eq!(cups("pints"), Some(2.0));
        assert_eq!(cups("pt"), Some(2.0));
        assert_eq!(Unit::parse("sticks"), Some(Unit::Count("stick".into())));
        assert_eq!(Unit::parse("packet"), Some(Unit::Count("packet".into())));
        assert_eq!(Unit::parse("packets"), Some(Unit::Count("packet".into())));
    }

    use proptest::prelude::*;

    /// A fraction below one as (numerator, denominator). Numerators stay single digits: "11⁄2" is how extracted
    /// text writes 1½, so two-digit numerators read another way on purpose.
    fn fraction() -> impl Strategy<Value = (u32, u32)> {
        (2u32..=16).prop_flat_map(|d| (1..d.min(10), Just(d)))
    }

    /// A fraction below one over a denominator recipes write, which may have spaces round its slash.
    fn recipe_fraction() -> impl Strategy<Value = (u32, u32)> {
        prop::sample::select(vec![2u32, 3, 4, 8, 16]).prop_flat_map(|d| (1..d.min(10), Just(d)))
    }

    /// The slashes recipes write a fraction with: solidus, fraction slash, division slash.
    fn slash() -> impl Strategy<Value = &'static str> {
        prop::sample::select(vec!["/", "⁄", "∕"])
    }

    /// Nothing, or a space.
    fn gap() -> impl Strategy<Value = &'static str> {
        prop::sample::select(vec!["", " "])
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    proptest! {
        #[test]
        fn a_glued_fraction_reads_over_any_denominator((n, d) in fraction(), slash in slash()) {
            let text = format!("{n}{slash}{d} cup");
            let (value, used) = parse_number(&text).unwrap();
            prop_assert!(close(value, f64::from(n) / f64::from(d)), "{text:?} read as {value}");
            prop_assert_eq!(&text[used..], " cup");
        }

        #[test]
        fn a_spaced_slash_is_a_fraction_only_as_a_recipe_writes_one(
            n in 1u32..=24, d in 1u32..=24, slash in slash(),
        ) {
            let text = format!("{n} {slash} {d} people");
            let (value, _) = parse_number(&text).unwrap();
            let fraction = n < d && [2, 3, 4, 8, 16].contains(&d);
            let want = if fraction { f64::from(n) / f64::from(d) } else { f64::from(n) };
            prop_assert!(close(value, want), "{text:?} read as {value}, not {want}");
        }

        #[test]
        fn a_fraction_reads_the_same_with_spaces_around_its_slash(
            (n, d) in recipe_fraction(), slash in slash(), before in gap(), after in gap(),
        ) {
            let text = format!("{n}{before}{slash}{after}{d} cup");
            let (value, used) = parse_number(&text).unwrap();
            prop_assert!(close(value, f64::from(n) / f64::from(d)), "{text:?} read as {value}");
            prop_assert_eq!(&text[used..], " cup");
        }

        #[test]
        fn a_mixed_number_reads_whole_however_it_is_joined(
            whole in 1u32..=20, (n, d) in recipe_fraction(), slash in slash(),
            join in prop::sample::select(vec![" ", "-"]), before in gap(), after in gap(),
        ) {
            // "1 1/2", "1-1/2", "1 1 / 2", "1-1 ⁄ 2".
            let text = format!("{whole}{join}{n}{before}{slash}{after}{d} cups");
            let (value, used) = parse_number(&text).unwrap();
            let want = f64::from(whole) + f64::from(n) / f64::from(d);
            prop_assert!(close(value, want), "{text:?} read as {value}, not {want}");
            prop_assert_eq!(&text[used..], " cups");
        }

        #[test]
        fn pounds_measure_up_by_less_than_half_an_ounce(hundredths in 25u32..=5000) {
            let lb = f64::from(hundredths) / 100.0;
            let measured = q(lb, Unit::Lb).measured().in_unit(&Unit::Oz).unwrap();
            let oz = lb * 16.0;
            prop_assert!(measured >= oz * (1.0 - SLACK), "{lb} lb measured as {measured} oz");
            prop_assert!(measured < oz + 0.5, "{lb} lb measured as {measured} oz");
        }

        #[test]
        fn a_measure_is_never_under_by_more_than_a_sources_stored_decimals(
            thousandths in 1u32..=2_000_000,
            unit in prop::sample::select(vec![Unit::Tsp, Unit::Tbsp, Unit::Cup, Unit::Oz, Unit::Lb, Unit::G, Unit::Ml]),
        ) {
            // ⅔ cup stored as 0.67 is ⅔ cup; the tolerance that allows is relative, so it holds at any size.
            let a = f64::from(thousandths) / 1000.0;
            let total = q(a, unit.clone()).measured().in_unit(&unit).unwrap();
            prop_assert!(total >= a * (1.0 - SLACK) - 1e-9, "{a} {unit:?} measured as {total}");
        }
    }
}
