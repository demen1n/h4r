//! Hero portraits: which picture belongs to a portrait id of the maps.

use crate::heroes::MODEL_ALIGNMENTS;

const LIFE: usize = 0;
const ORDER: usize = 1;
const DEATH: usize = 2;
const CHAOS: usize = 3;
const NATURE: usize = 4;
const MIGHT: usize = 5;

/// All portraits in the order of their ids, in runs of the same alignment (index into
/// [`crate::creatures::TOWN_TYPES`]). The exe has one record for each at VA `0x989ad8`:
/// alignment and keyword. The keyword is also the hero's row in `table.heroes`; the ids fit
/// the class and gender of the heroes on the installed maps.
const PORTRAITS: [(usize, &[&str]); 31] = [
    (
        CHAOS,
        &[
            "aidan", "ajit", "ajwar", "althea", "andria", "atella", "calistar", "charzir", "dace",
            "darkstorm", "devin", "flaren", "flaym", "gretchin", "gruezak", "gundross", "hafir",
            "helice", "hoogula", "iboz", "isa", "jael", "jeddite", "kardd", "kaspar", "kineta",
            "lorelei", "maddox", "madmarik", "mastero", "mayweda", "mered", "nazibar", "nefafareen",
            "norzok", "octavia", "pythia", "rana", "ritzil", "rufus", "sephinroth", "sizz",
            "tacitia", "ungoliant", "valynne", "xyron", "yorpix", "yoru",
        ],
    ),
    (
        DEATH,
        &[
            "aglion", "aislinn", "archilus", "arkenvoss", "ash", "ayden", "calh", "castrata",
            "charna", "damala", "docata", "draezerak", "endan", "felina", "fiona", "gargareen",
            "grok", "harkenraz", "hastner", "hexx", "hsine", "jarvis", "jessika", "kurtos",
            "lamentia", "luna", "malafar", "malustar", "masqua", "mezizto", "moander", "oddrema",
            "panur", "paskovich", "rab", "reeva", "sandro", "sark", "shriek", "straker", "tamika",
            "thessa", "vidomina", "vilexica", "winsela", "xerxon", "yxia", "zaajuu", "sleeping",
            "dead",
        ],
    ),
    (
        LIFE,
        &[
            "adelaide", "araja", "archimemnon", "bakrus", "bloomberg", "caitlin", "christian",
            "corita", "dallas", "dalt", "dorine", "frini", "gail", "ingham", "jerwall", "julia",
            "karth", "kathleen", "lemmar", "leslie", "marcius", "maureen", "michael", "mierna",
            "mirlanda", "nanette", "nevon", "olwa", "orlain", "orrin", "oyssin", "pirvian",
            "proetho", "rex mundi", "rion", "sanya", "sigrid", "sir mullich", "sorsha", "tamara",
            "thera", "tyris", "valli", "valoryn", "verdish", "virgil", "winifred", "zambu",
        ],
    ),
    (
        MIGHT,
        &[
            "abegga", "bofmog", "bron", "colwa", "crag hack", "dogwoggle", "drenka", "hagnar",
            "jadne", "khorrun", "krellion", "lanya", "mick", "nef", "oroon", "ranella", "shiva",
            "tazar", "toadeater", "trome", "vix", "wegg", "yog", "yutena",
        ],
    ),
    (
        NATURE,
        &[
            "aeris", "aleta", "anium", "arebell", "avanine", "blackdog", "braebar", "brook",
            "callis", "coronius", "derden", "eleece", "elleshar", "enathrae", "erensar", "farnivon",
            "fatrim", "gem", "gill", "gue", "gwedmyr", "ignatius", "ilia", "iscandel", "ivor",
            "jenova", "kaliki", "kamiana", "kyrre", "labetha", "lindette", "lowell", "melodia",
            "mephala", "merlith", "neska", "oris", "pyral", "regina", "ryland", "saleena", "sannah",
            "shyn", "theritos", "tonwen", "trinni", "vialle", "yesterfox",
        ],
    ),
    (
        ORDER,
        &[
            "abagael", "aenain", "aine", "alem", "astral", "aycora", "brendemar", "brissa",
            "calyphona", "cyra", "danika", "daremyth", "davius", "fafner", "fynelda", "grindan",
            "grum", "grunkie", "gurvilin", "hally", "hedegraus", "iona", "jubal", "malcom",
            "melody", "merrox", "minasli", "mudgeon", "neela", "nobblenot", "oaryn", "olivaster",
            "petula", "piquedram", "qubar", "raven", "redwar", "rissa", "segwen", "sharah",
            "solymr", "suzieque", "teddor", "theodorus", "tina", "ufretin", "urnaka", "verno",
        ],
    ),
    (CHAOS, &["tawni_balfour", "cyrca", "pete_girly"]),
    (NATURE, &["elwin", "gramin", "lord_harke"]),
    (ORDER, &["emilia_nighthaven", "gavin_magnus", "tharj", "genevieve", "pherlon"]),
    (LIFE, &["lord_lysander", "desette", "kentaine", "worton"]),
    (MIGHT, &["waerjak"]),
    (DEATH, &["suraze", "gauldoth", "kalibarr"]),
    (CHAOS, &["swift"]),
    (NATURE, &["snowjay"]),
    (MIGHT, &["kel", "ferret"]),
    (LIFE, &["mardigo", "nathaniel", "equila", "isabeau"]),
    (NATURE, &["gathran"]),
    (ORDER, &["sylas zanj", "paulus"]),
    (DEATH, &["baenefa", "norticus", "varduum"]),
    (CHAOS, &["scorage", "erica fade"]),
    (NATURE, &["shaera"]),
    (ORDER, &["bohb"]),
    (NATURE, &["agraynel"]),
    (CHAOS, &["kozuss"]),
    (LIFE, &["alita eventide"]),
    (MIGHT, &["dogwoggle_campaign"]),
    (CHAOS, &["spazz_maticus"]),
    (DEATH, &["baron_tarkin"]),
    (MIGHT, &["mongo"]),
    (NATURE, &["erutan_revol"]),
    (ORDER, &["mysterio_the_magnificent"]),
];

/// The picture of a portrait id: the group of layers without the size at its end (such as
/// `portraits.life`; there are `.52` and `.82`), and the layer's name in lower case. `None`
/// for a hero without a portrait (-1).
pub fn portrait_picture(portrait: i16) -> Option<(String, &'static str)> {
    let mut id = usize::try_from(portrait).ok()?;
    for (alignment, names) in PORTRAITS {
        if let Some(name) = names.get(id) {
            return Some((format!("portraits.{}", MODEL_ALIGNMENTS[alignment]), name));
        }
        id -= names.len();
    }
    None
}

/// The portrait of a row of `table.heroes`, by its keyword.
pub fn portrait_by_keyword(keyword: &str) -> Option<usize> {
    let mut names = PORTRAITS.iter().flat_map(|(_, names)| names.iter());
    names.position(|name| name.eq_ignore_ascii_case(keyword))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portraits_by_id() {
        let picture = |id| portrait_picture(id).map(|(group, name)| format!("{group}/{name}"));
        assert_eq!(picture(0).as_deref(), Some("portraits.chaos/aidan"));
        assert_eq!(picture(47).as_deref(), Some("portraits.chaos/yoru"));
        assert_eq!(picture(172).as_deref(), Some("portraits.nature/anium"));
        assert_eq!(picture(310).as_deref(), Some("portraits.nature/erutan_revol"));
        assert_eq!(picture(311).as_deref(), Some("portraits.order/mysterio_the_magnificent"));
        assert_eq!(picture(312), None);
        assert_eq!(portrait_by_keyword("Anium"), Some(172));
        assert_eq!(portrait_by_keyword("generic"), None);
        assert_eq!(picture(-1), None);
    }
}
