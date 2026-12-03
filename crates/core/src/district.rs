//! Map free-form location text ("Nittambuwa", "Malabe, Colombo",
//! "Kandy City") to one of Sri Lanka's 25 administrative districts.
//!
//! The frontend's district filter and map both key on the lower-case
//! district name, so every listing should resolve to one of [`DISTRICTS`].

use once_cell::sync::Lazy;
use std::collections::HashMap;

pub const DISTRICTS: [&str; 25] = [
    "colombo",
    "gampaha",
    "kalutara",
    "kandy",
    "matale",
    "nuwara eliya",
    "galle",
    "matara",
    "hambantota",
    "jaffna",
    "kilinochchi",
    "mannar",
    "mullaitivu",
    "vavuniya",
    "trincomalee",
    "batticaloa",
    "ampara",
    "badulla",
    "monaragala",
    "ratnapura",
    "kegalle",
    "kurunegala",
    "puttalam",
    "anuradhapura",
    "polonnaruwa",
];

/// Towns and suburbs (as used on ikman / riyasewana) grouped by district.
const TOWNS: &[(&str, &[&str])] = &[
    (
        "colombo",
        &[
            "colombo 1",
            "colombo 2",
            "colombo 3",
            "colombo 4",
            "colombo 5",
            "colombo 6",
            "colombo 7",
            "colombo 8",
            "colombo 9",
            "colombo 10",
            "colombo 11",
            "colombo 12",
            "colombo 13",
            "colombo 14",
            "colombo 15",
            "fort",
            "pettah",
            "kollupitiya",
            "bambalapitiya",
            "wellawatte",
            "wellawatta",
            "havelock town",
            "kirulapone",
            "narahenpita",
            "borella",
            "dematagoda",
            "maradana",
            "grandpass",
            "mattakkuliya",
            "mutwal",
            "kotahena",
            "cinnamon gardens",
            "dehiwala",
            "mount lavinia",
            "dehiwala-mount lavinia",
            "ratmalana",
            "moratuwa",
            "piliyandala",
            "kesbewa",
            "boralesgamuwa",
            "maharagama",
            "nugegoda",
            "kotte",
            "sri jayawardenepura kotte",
            "rajagiriya",
            "battaramulla",
            "pelawatte",
            "thalawathugoda",
            "talawatugoda",
            "malabe",
            "kaduwela",
            "athurugiriya",
            "homagama",
            "padukka",
            "avissawella",
            "hanwella",
            "kottawa",
            "pannipitiya",
            "nawala",
            "wellampitiya",
            "kolonnawa",
            "angoda",
            "mulleriyawa",
            "kohuwala",
            "kalubowila",
            "pamankada",
            "hokandara",
            "pitakotte",
            "ethul kotte",
            "mirihana",
            "madiwela",
            "polgasowita",
            "kahathuduwa",
            "meegoda",
            "godagama",
            "rathmalana",
            "attidiya",
            "bellanwila",
            "katubedda",
            "angulana",
            "egoda uyana",
            "koswatta",
            "battaramulla town",
            "nawinna",
            "delkanda",
            "wijerama",
            "gangodawila",
            "udahamulla",
            "embuldeniya",
            "kalalgoda",
            "jambugasmulla",
            "mampe",
            "siddamulla",
            "kiriwattuduwa",
        ],
    ),
    (
        "gampaha",
        &[
            "gampaha",
            "negombo",
            "katunayake",
            "seeduwa",
            "ja-ela",
            "ja ela",
            "jaela",
            "wattala",
            "kelaniya",
            "kadawatha",
            "ragama",
            "kiribathgoda",
            "kandana",
            "minuwangoda",
            "divulapitiya",
            "mirigama",
            "nittambuwa",
            "veyangoda",
            "kirindiwela",
            "dompe",
            "biyagama",
            "delgoda",
            "ganemulla",
            "yakkala",
            "kochchikade",
            "hendala",
            "mabola",
            "peliyagoda",
            "welisara",
            "mahara",
            "kalagedihena",
            "kaduwela road",
            "imbulgoda",
            "weliweriya",
            "radawana",
            "pugoda",
            "ekala",
            "hunupitiya",
            "makola",
            "sapugaskanda",
            "thudella",
            "kapuwatta",
            "batuwatta",
            "nedimala",
            "attanagalla",
            "andiambalama",
            "badalgama",
            "kotugoda",
            "dunagaha",
            "pamunugama",
            "uswetakeiyawa",
            "bopitiya",
        ],
    ),
    (
        "kalutara",
        &[
            "kalutara",
            "panadura",
            "horana",
            "beruwala",
            "aluthgama",
            "alutgama",
            "matugama",
            "bandaragama",
            "wadduwa",
            "ingiriya",
            "bulathsinhala",
            "agalawatta",
            "payagala",
            "maggona",
            "dodangoda",
            "millaniya",
            "keselwatta",
            "pinwatta",
            "moronthuduwa",
            "walallawita",
            "palindanuwara",
        ],
    ),
    (
        "kandy",
        &[
            "kandy",
            "kandy city",
            "peradeniya",
            "katugastota",
            "gampola",
            "nawalapitiya",
            "kundasale",
            "digana",
            "akurana",
            "pilimatalawa",
            "kadugannawa",
            "gelioya",
            "galagedara",
            "wattegama",
            "teldeniya",
            "menikhinna",
            "ampitiya",
            "pallekele",
            "tennekumbura",
            "madawala",
            "pussellawa",
            "hanguranketha",
            "kengalla",
            "harispattuwa",
            "kurunduwatta",
            "gurudeniya",
            "polgolla",
            "deltota",
            "doluwa",
            "panwila",
            "ududumbara",
            "galaha",
        ],
    ),
    (
        "matale",
        &[
            "matale",
            "dambulla",
            "sigiriya",
            "galewela",
            "naula",
            "ukuwela",
            "rattota",
            "palapathwela",
            "yatawatta",
            "pallepola",
            "wilgamuwa",
            "laggala",
        ],
    ),
    (
        "nuwara eliya",
        &[
            "nuwara eliya",
            "hatton",
            "talawakele",
            "nanu oya",
            "ragala",
            "walapane",
            "maskeliya",
            "ginigathena",
            "kotagala",
            "bogawantalawa",
            "agarapathana",
            "kandapola",
            "hanguranketa",
            "dayagama",
        ],
    ),
    (
        "galle",
        &[
            "galle",
            "hikkaduwa",
            "ambalangoda",
            "elpitiya",
            "baddegama",
            "karapitiya",
            "bentota",
            "balapitiya",
            "ahangama",
            "habaraduwa",
            "koggala",
            "unawatuna",
            "neluwa",
            "udugama",
            "yakkalamulla",
            "imaduwa",
            "nagoda",
            "batapola",
            "uragasmanhandiya",
            "kosgoda",
            "induruwa",
            "ahungalla",
            "rathgama",
            "dodanduwa",
            "poddala",
            "wakwella",
        ],
    ),
    (
        "matara",
        &[
            "matara",
            "weligama",
            "akuressa",
            "dikwella",
            "hakmana",
            "kamburupitiya",
            "deniyaya",
            "mirissa",
            "devinuwara",
            "dondra",
            "kekanadura",
            "morawaka",
            "pasgoda",
            "thihagoda",
            "kotapola",
            "mulatiyana",
            "malimbada",
            "pitabeddara",
            "kirinda puhulwella",
        ],
    ),
    (
        "hambantota",
        &[
            "hambantota",
            "tangalle",
            "tissamaharama",
            "ambalantota",
            "beliatta",
            "weeraketiya",
            "walasmulla",
            "sooriyawewa",
            "suriyawewa",
            "middeniya",
            "lunugamvehera",
            "kataragama",
            "angunakolapelessa",
            "okewela",
        ],
    ),
    (
        "jaffna",
        &[
            "jaffna",
            "chavakachcheri",
            "point pedro",
            "nallur",
            "kopay",
            "chunnakam",
            "manipay",
            "tellippalai",
            "karainagar",
            "velanai",
            "kayts",
            "uduvil",
            "sandilipay",
            "nelliady",
        ],
    ),
    (
        "kilinochchi",
        &["kilinochchi", "paranthan", "pallai", "poonakary"],
    ),
    (
        "mannar",
        &["mannar", "madhu", "murunkan", "nanattan", "pesalai"],
    ),
    (
        "mullaitivu",
        &[
            "mullaitivu",
            "puthukudiyiruppu",
            "oddusuddan",
            "mankulam",
            "thunukkai",
        ],
    ),
    (
        "vavuniya",
        &["vavuniya", "cheddikulam", "nedunkerny", "omanthai"],
    ),
    (
        "trincomalee",
        &[
            "trincomalee",
            "kinniya",
            "kantale",
            "kantalai",
            "mutur",
            "muttur",
            "nilaveli",
            "kuchchaveli",
            "seruvila",
            "gomarankadawala",
            "morawewa",
        ],
    ),
    (
        "batticaloa",
        &[
            "batticaloa",
            "kattankudy",
            "eravur",
            "valachchenai",
            "kaluwanchikudy",
            "chenkalady",
            "oddamavadi",
            "vakarai",
            "araiyampathy",
        ],
    ),
    (
        "ampara",
        &[
            "ampara",
            "kalmunai",
            "akkaraipattu",
            "sammanthurai",
            "pottuvil",
            "dehiattakandiya",
            "uhana",
            "maha oya",
            "padiyathalawa",
            "sainthamaruthu",
            "addalachchenai",
            "nintavur",
            "damana",
            "lahugala",
            "arugam bay",
        ],
    ),
    (
        "badulla",
        &[
            "badulla",
            "bandarawela",
            "haputale",
            "welimada",
            "mahiyanganaya",
            "diyatalawa",
            "ella",
            "passara",
            "hali ela",
            "lunugala",
            "uva paranagama",
            "kandaketiya",
            "soranathota",
            "meegahakiula",
            "haldummulla",
            "ridimaliyadda",
            "rideemaliyadda",
        ],
    ),
    (
        "monaragala",
        &[
            "monaragala",
            "moneragala",
            "wellawaya",
            "bibile",
            "buttala",
            "kataragama road",
            "siyambalanduwa",
            "medagama",
            "thanamalwila",
            "badalkumbura",
            "madulla",
            "sevanagala",
        ],
    ),
    (
        "ratnapura",
        &[
            "ratnapura",
            "embilipitiya",
            "balangoda",
            "pelmadulla",
            "eheliyagoda",
            "kuruwita",
            "kahawatta",
            "rakwana",
            "godakawela",
            "kalawana",
            "nivithigala",
            "opanayaka",
            "kolonna",
            "weligepola",
            "ayagama",
            "kiriella",
            "elapatha",
        ],
    ),
    (
        "kegalle",
        &[
            "kegalle",
            "mawanella",
            "warakapola",
            "rambukkana",
            "ruwanwella",
            "yatiyantota",
            "deraniyagala",
            "dehiowita",
            "kitulgala",
            "aranayaka",
            "galigamuwa",
            "bulathkohupitiya",
            "pinnawala",
            "hemmathagama",
            "karawanella",
        ],
    ),
    (
        "kurunegala",
        &[
            "kurunegala",
            "kuliyapitiya",
            "pannala",
            "narammala",
            "wariyapola",
            "polgahawela",
            "alawwa",
            "ibbagamuwa",
            "mawathagama",
            "nikaweratiya",
            "giriulla",
            "hettipola",
            "melsiripura",
            "galgamuwa",
            "bingiriya",
            "maho",
            "pothuhera",
            "kobeigane",
            "rideegama",
            "dambadeniya",
            "katupotha",
            "ganewatta",
            "polpithigama",
            "wellawa",
            "bamunakotuwa",
            "udubaddawa",
        ],
    ),
    (
        "puttalam",
        &[
            "puttalam",
            "chilaw",
            "wennappuwa",
            "marawila",
            "nattandiya",
            "dankotuwa",
            "madampe",
            "anamaduwa",
            "kalpitiya",
            "mundel",
            "nainamadama",
            "mahawewa",
            "palavi",
            "norochcholai",
            "arachchikattuwa",
            "pallama",
            "kirimetiyana",
        ],
    ),
    (
        "anuradhapura",
        &[
            "anuradhapura",
            "kekirawa",
            "medawachchiya",
            "tambuttegama",
            "thambuttegama",
            "eppawala",
            "mihintale",
            "nochchiyagama",
            "galenbindunuwewa",
            "kahatagasdigiliya",
            "horowpothana",
            "talawa",
            "padaviya",
            "kebithigollewa",
            "habarana",
            "galnewa",
            "rajanganaya",
            "thirappane",
        ],
    ),
    (
        "polonnaruwa",
        &[
            "polonnaruwa",
            "kaduruwela",
            "hingurakgoda",
            "medirigiriya",
            "minneriya",
            "aralaganwila",
            "welikanda",
            "dimbulagala",
            "bakamuna",
            "manampitiya",
            "giritale",
        ],
    ),
];

static LOOKUP: Lazy<HashMap<&'static str, &'static str>> = Lazy::new(|| {
    let mut m = HashMap::new();
    for d in DISTRICTS {
        m.insert(d, d);
    }
    for (district, towns) in TOWNS {
        for t in *towns {
            m.entry(*t).or_insert(*district);
        }
    }
    // Common alternative spellings.
    for (alias, d) in [
        ("nuwaraeliya", "nuwara eliya"),
        ("n'eliya", "nuwara eliya"),
        ("moneragala", "monaragala"),
        ("rathnapura", "ratnapura"),
        ("trinco", "trincomalee"),
        ("kegalla", "kegalle"),
        ("anuradapura", "anuradhapura"),
        ("baticaloa", "batticaloa"),
    ] {
        m.insert(alias, d);
    }
    m
});

fn key(s: &str) -> String {
    s.to_lowercase()
        .replace(['(', ')', '.'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Resolve free-form location text to a district name, if possible.
pub fn resolve_district(raw: &str) -> Option<String> {
    let full = key(raw);
    if full.is_empty() {
        return None;
    }
    // "Malabe, Colombo" – prefer the most specific part that is an explicit
    // district, then any part that is a known town.
    let parts: Vec<String> = full
        .split([',', '/', '|', '-'])
        .map(|p| p.trim().trim_end_matches(" sri lanka").trim().to_string())
        .filter(|p| !p.is_empty() && p != "sri lanka")
        .collect();
    for p in parts.iter().rev() {
        if let Some(d) = DISTRICTS.iter().find(|d| **d == p) {
            return Some((*d).to_string());
        }
    }
    for candidate in std::iter::once(&full).chain(parts.iter()) {
        if let Some(d) = LOOKUP.get(candidate.as_str()) {
            return Some((*d).to_string());
        }
        // "Kandy City", "Gampaha Town", "Colombo 05" ...
        let trimmed = candidate
            .trim_end_matches(" city")
            .trim_end_matches(" town")
            .trim_end_matches(" district");
        if let Some(d) = LOOKUP.get(trimmed) {
            return Some((*d).to_string());
        }
        if let Some(n) = trimmed.strip_prefix("colombo ") {
            if n.trim_start_matches('0').parse::<u8>().is_ok() {
                return Some("colombo".into());
            }
        }
        // First word only ("Negombo Road", "Kurunegala North").
        if let Some(first) = trimmed.split(' ').next() {
            if let Some(d) = LOOKUP.get(first) {
                return Some((*d).to_string());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_towns_and_districts() {
        let cases = [
            ("Colombo", Some("colombo")),
            ("Malabe", Some("colombo")),
            ("Malabe, Colombo", Some("colombo")),
            ("Nittambuwa", Some("gampaha")),
            ("Elpitiya", Some("galle")),
            ("Kandy City", Some("kandy")),
            ("Colombo 05", Some("colombo")),
            ("Nuwara Eliya", Some("nuwara eliya")),
            ("Moneragala", Some("monaragala")),
            ("Kurunegala North", Some("kurunegala")),
            ("Ja-Ela", Some("gampaha")),
            ("Atlantis", None),
            ("", None),
        ];
        for (input, want) in cases {
            assert_eq!(resolve_district(input).as_deref(), want, "{input}");
        }
    }

    #[test]
    fn every_district_resolves_to_itself() {
        for d in DISTRICTS {
            assert_eq!(resolve_district(d).as_deref(), Some(d));
        }
    }
}
