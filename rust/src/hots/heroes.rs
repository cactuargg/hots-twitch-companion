// HeroesToolChest/heroes-data build 93640, MIT (see THIRD_PARTY_NOTICES.txt).
// Source blob b9592de561672ae3dca2f70de724b9f2fdb6eee5.
use std::collections::HashMap;
use std::sync::LazyLock;

const HEROES: &[(&str, [&str; 4])] = &[
    ("Abat", ["Abathur", "Абатур", "Abathur", "Abathur"]),
    ("Alar", ["Alarak", "Аларак", "Alarak", "Alarak"]),
    (
        "Alex",
        ["Alexstrasza", "Алекстраза", "Alexstrasza", "Alexstrasza"],
    ),
    ("Amaz", ["Cassia", "Кассия", "Amazon", "Cassia"]),
    ("HANA", ["Ana", "Ана", "Ana", "Ana"]),
    ("Andu", ["Anduin", "Андуин", "Anduin", "Anduin"]),
    ("Anub", ["Anub'arak", "Ануб'арак", "Anubarak", "Anubarak"]),
    ("Arts", ["Artanis", "Артанис", "Artanis", "Artanis"]),
    ("Arth", ["Arthas", "Артас", "Arthas", "Arthas"]),
    ("Auri", ["Auriel", "Ауриэль", "Auriel", "Auriel"]),
    ("Azmo", ["Azmodan", "Азмодан", "Azmodan", "Azmodan"]),
    ("Barb", ["Sonya", "Соня", "Barbarian", "Sonya"]),
    ("Butc", ["The Butcher", "Мясник", "Butcher", "TheButcher"]),
    ("Chen", ["Chen", "Чэнь", "Chen", "Chen"]),
    ("CCho", ["Cho", "Чо", "Cho", "Chogall"]),
    ("Chro", ["Chromie", "Хроми", "Chromie", "Chromie"]),
    ("Crus", ["Johanna", "Джоанна", "Crusader", "Johanna"]),
    ("DVA0", ["D.Va", "D.Va", "DVa", "DVa"]),
    (
        "DEAT",
        ["Deathwing", "Смертокрыл", "Deathwing", "Deathwing"],
    ),
    ("DECK", ["Deckard", "Декард", "Deckard", "Deckard"]),
    ("Deha", ["Dehaka", "Дехака", "Dehaka", "Dehaka"]),
    ("Demo", ["Valla", "Валла", "DemonHunter", "Valla"]),
    ("Diab", ["Diablo", "Диабло", "Diablo", "Diablo"]),
    ("Drya", ["Lunara", "Лунара", "Dryad", "Lunara"]),
    (
        "Faer",
        ["Brightwing", "Светик", "FaerieDragon", "Brightwing"],
    ),
    ("Fals", ["Falstad", "Фалстад", "Falstad", "Falstad"]),
    ("FENX", ["Fenix", "Феникс", "Fenix", "Fenix"]),
    ("Fire", ["Blaze", "Блэйз", "Firebat", "Blaze"]),
    ("Gall", ["Gall", "Галл", "Gall", "Gall"]),
    ("Garr", ["Garrosh", "Гаррош", "Garrosh", "Garrosh"]),
    ("Genj", ["Genji", "Гэндзи", "Genji", "Genji"]),
    ("Genn", ["Greymane", "Седогрив", "Greymane", "Greymane"]),
    ("Guld", ["Gul'dan", "Гул'дан", "Guldan", "Guldan"]),
    ("Hanz", ["Hanzo", "Хандзо", "Hanzo", "Hanzo"]),
    ("HOGG", ["Hogger", "Дробитель", "Hogger", "Hogger"]),
    ("Illi", ["Illidan", "Иллидан", "Illidan", "Illidan"]),
    ("IMPE", ["Imperius", "Империй", "Imperius", "Imperius"]),
    ("Jain", ["Jaina", "Джайна", "Jaina", "Jaina"]),
    ("Junk", ["Junkrat", "Крысавчик", "Junkrat", "Junkrat"]),
    ("Kael", ["Kael'thas", "Кель'тас", "Kaelthas", "Kaelthas"]),
    (
        "KelT",
        ["Kel'Thuzad", "Кел'Тузад", "KelThuzad", "KelThuzad"],
    ),
    ("Kerr", ["Kerrigan", "Керриган", "Kerrigan", "Kerrigan"]),
    ("L90E", ["E.T.C.", "E.T.C.", "L90ETC", "ETC"]),
    ("Leor", ["Leoric", "Леорик", "Leoric", "Leoric"]),
    ("LiLi", ["Li Li", "Ли Ли", "LiLi", "LiLi"]),
    (
        "Lost",
        [
            "The Lost Vikings",
            "Потерявшиеся викинги",
            "LostVikings",
            "LostVikings",
        ],
    ),
    ("Luci", ["Lúcio", "Лусио", "Lucio", "Lucio"]),
    ("Maie", ["Maiev", "Майев", "Maiev", "Maiev"]),
    ("MalG", ["Mal'Ganis", "Мал'Ганис", "MalGanis", "MalGanis"]),
    ("Malf", ["Malfurion", "Малфурион", "Malfurion", "Malfurion"]),
    ("MALT", ["Malthael", "Малтаэль", "Malthael", "Malthael"]),
    (
        "Medi",
        ["Lt. Morales", "Лейтенант Моралес", "Medic", "LtMorales"],
    ),
    ("Mdvh", ["Medivh", "Медив", "Medivh", "Medivh"]),
    ("HMEI", ["Mei", "Мэй", "MeiOW", "Mei"]),
    ("MEPH", ["Mephisto", "Мефисто", "Mephisto", "Mephisto"]),
    ("Monk", ["Kharazim", "Каразим", "Monk", "Kharazim"]),
    ("Mura", ["Muradin", "Мурадин", "Muradin", "Muradin"]),
    ("Murk", ["Murky", "Мурчаль", "Murky", "Murky"]),
    ("Necr", ["Xul", "Зул", "Necromancer", "Xul"]),
    ("NXHU", ["Qhira", "Кахира", "NexusHunter", "Qhira"]),
    ("Nova", ["Nova", "Нова", "Nova", "Nova"]),
    ("ORPH", ["Orphea", "Орфея", "Orphea", "Orphea"]),
    ("Prob", ["Probius", "Пробиус", "Probius", "Probius"]),
    ("Ragn", ["Ragnaros", "Рагнарос", "Ragnaros", "Ragnaros"]),
    ("Rayn", ["Raynor", "Рейнор", "Raynor", "Raynor"]),
    ("Rehg", ["Rehgar", "Регар", "Rehgar", "Rehgar"]),
    ("Rexx", ["Rexxar", "Рексар", "Rexxar", "Rexxar"]),
    ("Samu", ["Samuro", "Самуро", "Samuro", "Samuro"]),
    (
        "Sgth",
        ["Sgt. Hammer", "Сержант Кувалда", "SgtHammer", "SgtHammer"],
    ),
    ("Stit", ["Stitches", "Стежок", "Stitches", "Stitches"]),
    ("STUK", ["Stukov", "Стуков", "Stukov", "Stukov"]),
    ("Sylv", ["Sylvanas", "Сильвана", "Sylvanas", "Sylvanas"]),
    ("Tass", ["Tassadar", "Тассадар", "Tassadar", "Tassadar"]),
    ("Thra", ["Thrall", "Тралл", "Thrall", "Thrall"]),
    ("Tink", ["Gazlowe", "Газлоу", "Tinker", "Gazlowe"]),
    ("Tra0", ["Tracer", "Трейсер", "Tracer", "Tracer"]),
    ("Tych", ["Tychus", "Тайкус", "Tychus", "Tychus"]),
    ("Tyrl", ["Tyrael", "Тираэль", "Tyrael", "Tyrael"]),
    ("Tyrd", ["Tyrande", "Тиранда", "Tyrande", "Tyrande"]),
    ("Uthe", ["Uther", "Утер", "Uther", "Uther"]),
    ("VALE", ["Valeera", "Валира", "Valeera", "Valeera"]),
    ("Vari", ["Varian", "Вариан", "Varian", "Varian"]),
    ("WHIT", ["Whitemane", "Вайтмейн", "Whitemane", "Whitemane"]),
    ("Witc", ["Nazeebo", "Назибо", "WitchDoctor", "Nazeebo"]),
    ("Wiza", ["Li-Ming", "Ли-Мин", "Wizard", "LiMing"]),
    ("YREL", ["Yrel", "Ирель", "Yrel", "Yrel"]),
    ("Zaga", ["Zagara", "Загара", "Zagara", "Zagara"]),
    ("Zary", ["Zarya", "Заря", "Zarya", "Zarya"]),
    ("Zera", ["Zeratul", "Зератул", "Zeratul", "Zeratul"]),
    ("ZULJ", ["Zul'jin", "Зул'джин", "Zuljin", "Zuljin"]),
];

#[derive(Default)]
struct Catalog {
    by_code: HashMap<&'static str, [&'static str; 4]>,
    by_name: HashMap<String, &'static str>,
    search: HashMap<String, String>,
}

static CATALOG: LazyLock<Catalog> = LazyLock::new(|| {
    let mut catalog = Catalog::default();
    for &(code, names) in HEROES {
        catalog.by_code.insert(code, names);
        for name in names {
            catalog.by_name.insert(normalized(name), code);
        }
        catalog
            .search
            .insert(names[0].to_lowercase(), names.join("\0").to_lowercase());
    }
    catalog
});

pub fn hero_name(code: &str, language: &str) -> String {
    CATALOG
        .by_code
        .get(code.trim())
        .map(|hero| hero[usize::from(language == "ru")].to_owned())
        .unwrap_or_default()
}

fn normalized(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

pub fn hero_matches(code: &str, name: &str) -> bool {
    CATALOG.by_name.get(&normalized(name)).copied() == Some(code.trim())
}

// Keep the original lowercase English keys, including punctuation. Unknown
// heroes retain their original comparison rules and are never guessed.
pub(crate) fn hero_key(name: &str) -> String {
    CATALOG
        .by_name
        .get(&normalized(name))
        .map(|code| CATALOG.by_code[*code][0].to_lowercase())
        .unwrap_or_else(|| name.trim().to_lowercase())
}

pub(crate) fn hero_search_names(key: &str) -> &'static str {
    CATALOG
        .search
        .get(key)
        .map(String::as_str)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_has_unique_aliases_and_stable_keys() {
        for &(code, names) in HEROES {
            for alias in names {
                let key = hero_key(alias);
                assert_eq!(key, names[0].to_lowercase());
                assert!(hero_matches(code, alias));
                assert!(hero_search_names(&key).contains(&alias.to_lowercase()));
            }
        }
        for (alias, key) in [
            ("Ли-Мин", "li-ming"),
            ("Wizard", "li-ming"),
            ("ETC", "e.t.c."),
            ("Lucio", "lúcio"),
            (" Brand-New ", "brand-new"),
            ("Brand New", "brand new"),
            ("???", "???"),
        ] {
            assert_eq!(hero_key(alias), key);
        }
    }
}
