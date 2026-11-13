use crate::model::Lang;

struct Row {
    mcc: u16,
    iso: &'static str,
    en: &'static str,
    it: &'static str,
}

const ROWS: &[Row] = &[
    Row {
        mcc: 202,
        iso: "GR",
        en: "Greece",
        it: "Grecia",
    },
    Row {
        mcc: 204,
        iso: "NL",
        en: "Netherlands",
        it: "Paesi Bassi",
    },
    Row {
        mcc: 206,
        iso: "BE",
        en: "Belgium",
        it: "Belgio",
    },
    Row {
        mcc: 208,
        iso: "FR",
        en: "France",
        it: "Francia",
    },
    Row {
        mcc: 212,
        iso: "MC",
        en: "Monaco",
        it: "Monaco",
    },
    Row {
        mcc: 214,
        iso: "ES",
        en: "Spain",
        it: "Spagna",
    },
    Row {
        mcc: 216,
        iso: "HU",
        en: "Hungary",
        it: "Ungheria",
    },
    Row {
        mcc: 218,
        iso: "BA",
        en: "Bosnia and Herzegovina",
        it: "Bosnia ed Erzegovina",
    },
    Row {
        mcc: 219,
        iso: "HR",
        en: "Croatia",
        it: "Croazia",
    },
    Row {
        mcc: 220,
        iso: "RS",
        en: "Serbia",
        it: "Serbia",
    },
    Row {
        mcc: 222,
        iso: "IT",
        en: "Italy",
        it: "Italia",
    },
    Row {
        mcc: 223,
        iso: "IT",
        en: "Italy",
        it: "Italia",
    },
    Row {
        mcc: 224,
        iso: "IT",
        en: "Italy",
        it: "Italia",
    },
    Row {
        mcc: 226,
        iso: "RO",
        en: "Romania",
        it: "Romania",
    },
    Row {
        mcc: 228,
        iso: "CH",
        en: "Switzerland",
        it: "Svizzera",
    },
    Row {
        mcc: 230,
        iso: "CZ",
        en: "Czechia",
        it: "Cechia",
    },
    Row {
        mcc: 231,
        iso: "SK",
        en: "Slovakia",
        it: "Slovacchia",
    },
    Row {
        mcc: 232,
        iso: "AT",
        en: "Austria",
        it: "Austria",
    },
    Row {
        mcc: 234,
        iso: "GB",
        en: "United Kingdom",
        it: "Regno Unito",
    },
    Row {
        mcc: 235,
        iso: "GB",
        en: "United Kingdom",
        it: "Regno Unito",
    },
    Row {
        mcc: 238,
        iso: "DK",
        en: "Denmark",
        it: "Danimarca",
    },
    Row {
        mcc: 240,
        iso: "SE",
        en: "Sweden",
        it: "Svezia",
    },
    Row {
        mcc: 242,
        iso: "NO",
        en: "Norway",
        it: "Norvegia",
    },
    Row {
        mcc: 244,
        iso: "FI",
        en: "Finland",
        it: "Finlandia",
    },
    Row {
        mcc: 250,
        iso: "RU",
        en: "Russia",
        it: "Russia",
    },
    Row {
        mcc: 255,
        iso: "UA",
        en: "Ukraine",
        it: "Ucraina",
    },
    Row {
        mcc: 259,
        iso: "MD",
        en: "Moldova",
        it: "Moldavia",
    },
    Row {
        mcc: 260,
        iso: "PL",
        en: "Poland",
        it: "Polonia",
    },
    Row {
        mcc: 262,
        iso: "DE",
        en: "Germany",
        it: "Germania",
    },
    Row {
        mcc: 263,
        iso: "DE",
        en: "Germany",
        it: "Germania",
    },
    Row {
        mcc: 264,
        iso: "DE",
        en: "Germany",
        it: "Germania",
    },
    Row {
        mcc: 265,
        iso: "DE",
        en: "Germany",
        it: "Germania",
    },
    Row {
        mcc: 268,
        iso: "PT",
        en: "Portugal",
        it: "Portogallo",
    },
    Row {
        mcc: 270,
        iso: "LU",
        en: "Luxembourg",
        it: "Lussemburgo",
    },
    Row {
        mcc: 272,
        iso: "IE",
        en: "Ireland",
        it: "Irlanda",
    },
    Row {
        mcc: 276,
        iso: "AL",
        en: "Albania",
        it: "Albania",
    },
    Row {
        mcc: 278,
        iso: "MT",
        en: "Malta",
        it: "Malta",
    },
    Row {
        mcc: 284,
        iso: "BG",
        en: "Bulgaria",
        it: "Bulgaria",
    },
    Row {
        mcc: 292,
        iso: "SM",
        en: "San Marino",
        it: "San Marino",
    },
    Row {
        mcc: 293,
        iso: "SI",
        en: "Slovenia",
        it: "Slovenia",
    },
    Row {
        mcc: 294,
        iso: "MK",
        en: "North Macedonia",
        it: "Macedonia del Nord",
    },
    Row {
        mcc: 295,
        iso: "LI",
        en: "Liechtenstein",
        it: "Liechtenstein",
    },
    Row {
        mcc: 302,
        iso: "CA",
        en: "Canada",
        it: "Canada",
    },
    Row {
        mcc: 310,
        iso: "US",
        en: "United States",
        it: "Stati Uniti",
    },
    Row {
        mcc: 311,
        iso: "US",
        en: "United States",
        it: "Stati Uniti",
    },
    Row {
        mcc: 312,
        iso: "US",
        en: "United States",
        it: "Stati Uniti",
    },
    Row {
        mcc: 313,
        iso: "US",
        en: "United States",
        it: "Stati Uniti",
    },
    Row {
        mcc: 314,
        iso: "US",
        en: "United States",
        it: "Stati Uniti",
    },
    Row {
        mcc: 315,
        iso: "US",
        en: "United States",
        it: "Stati Uniti",
    },
    Row {
        mcc: 316,
        iso: "US",
        en: "United States",
        it: "Stati Uniti",
    },
    Row {
        mcc: 334,
        iso: "MX",
        en: "Mexico",
        it: "Messico",
    },
    Row {
        mcc: 425,
        iso: "IL",
        en: "Israel",
        it: "Israele",
    },
    Row {
        mcc: 440,
        iso: "JP",
        en: "Japan",
        it: "Giappone",
    },
    Row {
        mcc: 441,
        iso: "JP",
        en: "Japan",
        it: "Giappone",
    },
    Row {
        mcc: 450,
        iso: "KR",
        en: "South Korea",
        it: "Corea del Sud",
    },
    Row {
        mcc: 460,
        iso: "CN",
        en: "China",
        it: "Cina",
    },
    Row {
        mcc: 505,
        iso: "AU",
        en: "Australia",
        it: "Australia",
    },
    Row {
        mcc: 530,
        iso: "NZ",
        en: "New Zealand",
        it: "Nuova Zelanda",
    },
    Row {
        mcc: 655,
        iso: "ZA",
        en: "South Africa",
        it: "Sudafrica",
    },
    Row {
        mcc: 722,
        iso: "AR",
        en: "Argentina",
        it: "Argentina",
    },
    Row {
        mcc: 724,
        iso: "BR",
        en: "Brazil",
        it: "Brasile",
    },
];

pub fn label(id: u32, directory_country: &str, lang: Lang) -> String {
    let written = directory_country.trim();
    if !written.is_empty() {
        return present_name(written, lang);
    }
    from_mcc(mcc_of(id), lang).unwrap_or_default()
}

fn mcc_of(id: u32) -> u16 {
    let mut n = id;
    if n == 0 {
        return 0;
    }
    while n >= 1000 {
        n /= 10;
    }
    n as u16
}

fn from_mcc(mcc: u16, lang: Lang) -> Option<String> {
    ROWS.iter()
        .find(|row| row.mcc == mcc)
        .map(|row| show(row, lang))
}

fn present_name(name: &str, lang: Lang) -> String {
    if let Some(row) = ROWS.iter().find(|row| {
        row.en.eq_ignore_ascii_case(name)
            || row.it.eq_ignore_ascii_case(name)
            || row.iso.eq_ignore_ascii_case(name)
    }) {
        show(row, lang)
    } else {
        name.to_string()
    }
}

fn show(row: &Row, lang: Lang) -> String {
    let name = if lang == Lang::It { row.it } else { row.en };
    match flag(row.iso) {
        Some(flag) => format!("{flag} {name}"),
        None => name.to_string(),
    }
}

fn flag(iso: &str) -> Option<String> {
    let mut chars = iso.chars().filter(|ch| ch.is_ascii_alphabetic());
    let a = chars.next()?;
    let b = chars.next()?;
    let mark = |ch: char| char::from_u32(0x1F1E6 + (ch.to_ascii_uppercase() as u32 - 'A' as u32));
    Some(format!("{}{}", mark(a)?, mark(b)?))
}

pub fn split_flag(label: &str) -> (Option<String>, &str) {
    if let Some((symbol, name)) = label.split_once(' ') {
        if symbol.chars().count() == 2
            && symbol
                .chars()
                .all(|ch| ('\u{1f1e6}'..='\u{1f1ff}').contains(&ch))
        {
            let iso: String = symbol
                .chars()
                .map(|ch| char::from(b'a' + (ch as u32 - 0x1f1e6) as u8))
                .collect();
            return (Some(format!("https://flagcdn.com/w40/{iso}.png")), name);
        }
    }
    (None, label)
}
