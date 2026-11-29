//! Which protein an ingredient is, for the "Protein" option of a dish (Chicken / Pork / Shrimp ...).

use crate::text::normalize_name;

/// Ingredients that mention a protein but are not one: stocks, sauces, seasonings.
const NOT_A_PROTEIN: &[&str] = &[
    "stock",
    "broth",
    "concentrate",
    "demi",
    "glace",
    "base",
    "bouillon",
    "seasoning",
    "sauce",
    "gravy",
    "powder",
    "flavor",
    "flavour",
    "spice",
    "blend",
    "rub",
    "fat",
    "dressing",
    "soup",
    "ramen",
];

/// The animal or food a name says, checked in order: the first match wins, so "chicken sausage" is Chicken.
const PROTEINS: &[(&[&str], &str)] = &[
    (
        &[
            "impossible",
            "beyond",
            "plant based",
            "plant-based",
            "vegan",
        ],
        "Plant-based",
    ),
    (&["chicken"], "Chicken"),
    (&["turkey"], "Turkey"),
    (
        &[
            "pork",
            "bacon",
            "chorizo",
            "prosciutto",
            "pancetta",
            "ham",
            "bratwurst",
        ],
        "Pork",
    ),
    (
        &["beef", "sirloin", "ribeye", "rib eye", "bavette", "brisket"],
        "Beef",
    ),
    (&["lamb"], "Lamb"),
    (&["duck"], "Duck"),
    (&["shrimp", "prawn"], "Shrimp"),
    (&["salmon"], "Salmon"),
    (&["scallop"], "Scallops"),
    (
        &[
            "tilapia",
            "cod",
            "barramundi",
            "trout",
            "steelhead",
            "sea bass",
            "mahi",
            "haddock",
            "fish",
            "pollock",
            "swordfish",
            "tuna",
        ],
        "Fish",
    ),
    (&["tofu"], "Tofu"),
];

/// Cuts and forms that say which animal only when the name names none: "steak" alone is beef, but a salmon steak is
/// salmon and a pork tenderloin is pork.
const CUTS: &[(&[&str], &str)] = &[
    (&["steak", "tenderloin", "meatball"], "Beef"),
    (&["sausage"], "Pork"),
];

/// The protein a food counts as, for the dish's "Protein" option.
///
/// ```
/// use mise_core::proteins::protein_of;
///
/// assert_eq!(protein_of("Boneless Chicken Thighs"), Some("Chicken"));
/// // Stocks, sauces and seasonings mention a protein without being one.
/// assert_eq!(protein_of("Chicken Stock"), None);
/// assert_eq!(protein_of("Onion"), None);
/// ```
pub fn protein_of(food_name: &str) -> Option<&'static str> {
    let name = format!(" {} ", normalize_name(food_name));
    if NOT_A_PROTEIN
        .iter()
        .any(|w| name.contains(&format!(" {w} ")) || name.contains(&format!(" {w}s ")))
    {
        return None;
    }
    let named = |list: &[(&[&str], &'static str)]| {
        list.iter().find_map(|(words, label)| {
            words
                .iter()
                .any(|w| name.contains(&format!(" {w} ")) || name.contains(&format!(" {w}s ")))
                .then_some(*label)
        })
    };
    named(PROTEINS).or_else(|| named(CUTS))
}

/// An amount converted to ounces, when the unit allows it.
pub fn ounces(amount: f64, unit: &str) -> Option<f64> {
    match normalize_name(unit).as_str() {
        "ounce" | "ounces" | "oz" => Some(amount),
        "pound" | "pounds" | "lb" | "lbs" => Some(amount * 16.0),
        "gram" | "grams" | "g" => Some(amount / 28.35),
        "kilogram" | "kilograms" | "kg" => Some(amount * 35.27),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proteins() {
        assert_eq!(protein_of("Chopped Chicken Breast"), Some("Chicken"));
        assert_eq!(protein_of("Pork Tenderloin"), Some("Pork"));
        assert_eq!(protein_of("Beef Tenderloin Filets"), Some("Beef"));
        assert_eq!(protein_of("Italian Chicken Sausage Mix"), Some("Chicken"));
        assert_eq!(protein_of("Italian Pork Sausage"), Some("Pork"));
        assert_eq!(protein_of("Shrimp"), Some("Shrimp"));
        assert_eq!(protein_of("Barramundi"), Some("Fish"));
        assert_eq!(protein_of("Impossible Burger Patties"), Some("Plant-based"));
        assert_eq!(protein_of("Bavette Steak"), Some("Beef"));
    }

    #[test]
    fn not_proteins() {
        assert_eq!(protein_of("Chicken Stock Concentrate"), None);
        assert_eq!(protein_of("Beef Demi-Glace"), None);
        assert_eq!(protein_of("Pork Ramen Stock Concentrate"), None);
        assert_eq!(protein_of("Zucchini"), None);
        assert_eq!(protein_of("Hamburger Buns"), None);
    }

    #[test]
    fn a_cut_names_the_animal_only_when_nothing_else_does() {
        assert_eq!(protein_of("Salmon Steaks"), Some("Salmon"));
        assert_eq!(protein_of("Tuna Steak"), Some("Fish"));
        assert_eq!(protein_of("Lamb Meatballs"), Some("Lamb"));
        assert_eq!(protein_of("Tofu Steaks"), Some("Tofu"));
        assert_eq!(protein_of("Flank Steak"), Some("Beef"));
        assert_eq!(protein_of("Meatballs"), Some("Beef"));
        assert_eq!(protein_of("Sausage Links"), Some("Pork"));
    }

    use proptest::prelude::*;

    proptest! {
        #[test]
        fn the_animal_wins_over_the_cut(
            (animal, label) in prop::sample::select(vec![
                ("Chicken", "Chicken"),
                ("Turkey", "Turkey"),
                ("Pork", "Pork"),
                ("Beef", "Beef"),
                ("Lamb", "Lamb"),
                ("Duck", "Duck"),
                ("Salmon", "Salmon"),
                ("Cod", "Fish"),
                ("Trout", "Fish"),
                ("Swordfish", "Fish"),
                ("Tuna", "Fish"),
                ("Tofu", "Tofu"),
            ]),
            cut in prop::sample::select(vec![
                "Steak", "Steaks", "Tenderloin", "Meatballs", "Sausage", "Sausages", "Fillets",
            ]),
            before in prop::sample::select(vec!["", "Boneless ", "Wild ", "Italian "]),
        ) {
            let name = format!("{before}{animal} {cut}");
            prop_assert_eq!(protein_of(&name), Some(label), "{}", name);
        }
    }

    #[test]
    fn ounce_conversion() {
        assert_eq!(ounces(10.0, "ounce"), Some(10.0));
        assert_eq!(ounces(1.0, "pound"), Some(16.0));
        assert_eq!(ounces(2.0, "unit"), None);
    }
}
