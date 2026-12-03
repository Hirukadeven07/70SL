//! Decide whether an ad is a 4x4 / SUV / double-cab vehicle *for sale*, and
//! which body category it belongs to.
//!
//! The listing sites mix in spare parts, rentals, "wanted" posts, leasing
//! offers and toys; all of those are rejected here so the scrapers never
//! store them.

use once_cell::sync::Lazy;
use regex::Regex;

use crate::model::BodyType;

fn words(patterns: &[&str]) -> Regex {
    Regex::new(&format!(r"(?i)\b(?:{})\b", patterns.join("|"))).unwrap()
}

/// Anything matching this is not a vehicle-for-sale ad.
static EXCLUDE: Lazy<Regex> = Lazy::new(|| {
    words(&[
        // parts & accessories
        r"spare\s*parts?",
        r"used\s*parts?",
        r"for\s*parts",
        r"parts?\s*(?:for|available|shop)",
        r"head\s*(?:lamps?|lights?)",
        r"tail\s*(?:lamps?|lights?)",
        r"fog\s*(?:lamps?|lights?)",
        r"lamps?",
        r"grill(?:e|es|s)?",
        r"body\s*kits?",
        r"conversion\s*kits?",
        r"side\s*steps?",
        r"wheel\s*arch(?:es)?",
        r"wheel\s*covers?",
        r"alloy\s*wheels?",
        r"rims?",
        r"tyres?",
        r"tires?",
        r"clutch(?:\s*kit)?",
        r"air\s*filters?",
        r"shock\s*absorbers?",
        r"bumpers?",
        r"buffers?",
        r"gear\s*box",
        r"gearbox",
        r"radiators?",
        r"seat\s*covers?",
        r"floor\s*mats?",
        r"roof\s*racks?",
        r"snorkel",
        r"winch",
        r"nudge\s*bar",
        r"roll\s*bar",
        r"tonneau",
        r"android\s*(?:player|screen)",
        r"dvd\s*player",
        r"batter(?:y|ies)",
        r"mirrors?\s*(?:cover|set)",
        r"door\s*visors?",
        r"engine\s*(?:for\s*sale|only|parts?)",
        r"bonnet",
        r"half\s*cut",
        r"cut\s*piece",
        // rentals & services
        r"rent(?:al|als|ing)?",
        r"for\s*hire",
        r"hire",
        r"wedding\s*cars?",
        r"cab\s*service",
        r"taxi",
        r"tours?",
        r"safari\s*jeep\s*(?:service|tours?)",
        r"repairs?",
        r"service\s*center",
        r"car\s*wash",
        r"tinting",
        // wanted / buying
        r"wanted",
        r"want\s*to\s*buy",
        r"to\s*buy",
        r"looking\s*for",
        r"we\s*buy",
        r"buying",
        // finance-only
        r"easy\s*leasing",
        r"leasing\s*(?:facilit(?:y|ies)|offers?|only)",
        r"easy\s*loans?",
        r"vehicle\s*loans?",
        r"finance\s*(?:available|facilit(?:y|ies))",
        // toys
        r"toys?",
        r"die\s*cast",
        r"diecast",
        r"rc\s*cars?",
        r"scale\s*model",
        r"kids?\s*(?:car|jeep)",
    ])
});

static DOUBLE_CAB: Lazy<Regex> = Lazy::new(|| {
    words(&[
        r"double\s*-?\s*cab",
        r"d\s*/\s*cab",
        r"dcab",
        r"dual\s*cab",
        r"crew\s*cab",
        r"twin\s*cab",
        r"double\s*cabin",
    ])
});

static SINGLE_CAB: Lazy<Regex> = Lazy::new(|| {
    words(&[
        r"single\s*-?\s*cab",
        r"s\s*/\s*cab",
        r"extra\s*cab",
        r"king\s*cab",
        r"cab\s*chassis",
    ])
});

static PICKUP_WORD: Lazy<Regex> =
    Lazy::new(|| words(&[r"pick\s*-?\s*ups?", r"pikups?", r"pickups?"]));

/// Models sold in Sri Lanka predominantly as double-cab pickups.
static PICKUP_MODEL: Lazy<Regex> = Lazy::new(|| {
    words(&[
        r"hilux",
        r"vigo",
        r"revo",
        r"rocco",
        r"ranger",
        r"d\s*-?\s*max",
        r"navara",
        r"frontier",
        r"triton",
        r"l\s*200",
        r"strada",
        r"bt\s*-?\s*50",
        r"tunland",
        r"great\s*wall\s*wingle",
        r"wingle",
        r"tata\s*xenon",
        r"xenon",
        r"scorpio\s*pik\s*-?\s*up",
        r"hilux\s*champ",
        r"gladiator",
        r"amarok",
        r"tacoma",
        r"tundra",
        r"maxus\s*t60",
        r"t60",
    ])
});

static FOUR_BY_FOUR_WORD: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?i)(?:\b4\s*[x×]\s*4\b|\b4\s*wd\b|\bawd\b|\b4\s*matic\b|\bfour\s*wheel\s*drive\b)",
    )
    .unwrap()
});

/// Body-on-frame off-roaders that are 4x4 by default.
static OFFROAD_MODEL: Lazy<Regex> = Lazy::new(|| {
    words(&[
        r"land\s*cruiser",
        r"landcruiser",
        r"prado",
        r"hilux\s*surf",
        r"surf",
        r"4\s*runner",
        r"fj\s*cruiser",
        r"pajero",
        r"montero",
        r"shogun",
        r"wrangler",
        r"defender",
        r"patrol",
        r"safari",
        r"terrano",
        r"jimny",
        r"gypsy",
        r"samurai",
        r"g\s*-?\s*class",
        r"g\s*wagon",
        r"lx\s*\d{3}",
        r"gx\s*\d{3}",
        r"fortuner",
        r"everest",
        r"mu\s*-?\s*x",
        r"discovery",
        r"range\s*rover",
        r"bolero",
        r"thar",
        r"sequoia",
        r"tahoe",
        r"land\s*rover",
        r"mahindra\s*scorpio",
        r"scorpio",
        r"rocky",
        r"feroza",
        r"trooper",
        r"bighorn",
        r"rodeo",
        r"vitara",
        r"escudo",
    ])
});

static HILUX_SURF: Lazy<Regex> = Lazy::new(|| words(&[r"hilux\s*surf"]));

static SUV_WORD: Lazy<Regex> =
    Lazy::new(|| words(&[r"suvs?", r"jeeps?", r"crossover", r"4\s*[x×]\s*4"]));

/// Classify an ad. Returns `None` when it is not a relevant vehicle for sale.
///
/// * `title`     – the ad title.
/// * `body_hint` – the site's body/category label, e.g. "SUV / 4x4", "Pickup".
/// * `model`     – the model field if the site exposes one.
pub fn classify(title: &str, body_hint: Option<&str>, model: Option<&str>) -> Option<BodyType> {
    if EXCLUDE.is_match(title) {
        return None;
    }
    let hint = body_hint.unwrap_or("");
    let text = format!("{title} {}", model.unwrap_or(""));

    if DOUBLE_CAB.is_match(&text) {
        return Some(BodyType::DoubleCab);
    }

    if HILUX_SURF.is_match(&text) {
        return Some(BodyType::FourByFour);
    }

    let explicit_4x4 = FOUR_BY_FOUR_WORD.is_match(&text);
    let single = SINGLE_CAB.is_match(&text);
    let pickupish =
        PICKUP_WORD.is_match(&text) || PICKUP_WORD.is_match(hint) || PICKUP_MODEL.is_match(&text);

    if pickupish {
        if single {
            // Single/extra-cab utes only qualify when they are explicitly 4x4.
            return explicit_4x4.then_some(BodyType::FourByFour);
        }
        return Some(BodyType::DoubleCab);
    }
    if single {
        return explicit_4x4.then_some(BodyType::FourByFour);
    }
    if explicit_4x4 || OFFROAD_MODEL.is_match(&text) {
        return Some(BodyType::FourByFour);
    }
    if SUV_WORD.is_match(&text) || SUV_WORD.is_match(hint) {
        return Some(BodyType::Suv);
    }
    None
}

/// Title-only relevance check (used by the cleanup tool).
pub fn is_relevant_title(title: &str) -> bool {
    classify(title, None, None).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use BodyType::*;

    fn c(t: &str) -> Option<BodyType> {
        classify(t, None, None)
    }

    #[test]
    fn double_cabs() {
        assert_eq!(c("Toyota Hilux Double Cab 2019"), Some(DoubleCab));
        assert_eq!(c("Isuzu D-Max 2016 4WD"), Some(DoubleCab));
        assert_eq!(c("Ford Ranger Wildtrak 2020"), Some(DoubleCab));
        assert_eq!(c("Nissan Navara D/Cab"), Some(DoubleCab));
        assert_eq!(
            classify("Toyota Hilux 2020", Some("SUV / 4x4"), Some("hilux")),
            Some(DoubleCab)
        );
        assert_eq!(
            classify("Mitsubishi L200 2012", Some("Pickup"), None),
            Some(DoubleCab)
        );
    }

    #[test]
    fn four_by_fours() {
        assert_eq!(c("Toyota Land Cruiser Prado 2017"), Some(FourByFour));
        assert_eq!(c("Jeep Wrangler 2015 SUV (Used)"), Some(FourByFour));
        assert_eq!(c("Toyota Hilux Surf 1995"), Some(FourByFour));
        assert_eq!(c("Mitsubishi Montero Sport 4WD 2015"), Some(FourByFour));
        assert_eq!(c("Honda CR-V AWD 2018"), Some(FourByFour));
        assert_eq!(c("Tata Single Cab 4x4"), Some(FourByFour));
    }

    #[test]
    fn suvs() {
        assert_eq!(c("Jeep Compass Longitude SUV"), Some(Suv));
        assert_eq!(
            classify("Honda Vezel 2016", Some("SUV / 4x4"), None),
            Some(Suv)
        );
        assert_eq!(c("Kia Sportage jeep"), Some(Suv));
    }

    #[test]
    fn rejects_non_vehicle_and_non_sale_ads() {
        for t in [
            "Toyota Hilux Revo Head Lamp",
            "Prado 150 grille",
            "Hilux Vigo body kit",
            "Montero side steps",
            "Land Cruiser for rent",
            "Prado for hire with driver",
            "Wanted Toyota Hilux",
            "Want to buy Montero",
            "Easy leasing for 4x4",
            "Hilux 4x4 tyres 265/65 R17",
            "Defender diecast model",
            "Toyota Hilux single cab 2015",
            "Toyota Corolla 2018",
            "Sisil 190L Double Door Refrigerator",
            "Wedding car hire",
        ] {
            assert_eq!(c(t), None, "{t}");
        }
    }

    #[test]
    fn does_not_trip_on_substrings() {
        // "ranger" must not match "range rover", "surf" must not match "surface"
        assert_eq!(c("Land Rover Range Rover Sport 2014"), Some(FourByFour));
        assert_eq!(c("Microsoft Surface Pro"), None);
        assert_eq!(c("Rental agreement"), None);
    }
}
