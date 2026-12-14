//! Text shown to the user, in Brazilian Portuguese.

use chrono::{DateTime, Datelike, NaiveDate, Utc, Weekday};
use uroboros_shared::{
    AccountList, DatePrecision, FinishedInput, GameStatus, Platform, Provider, Release, ShelfKind,
};

use crate::config::Scheme;

pub const MONTHS: [&str; 12] = [
    "jan", "fev", "mar", "abr", "mai", "jun", "jul", "ago", "set", "out", "nov", "dez",
];

const FULL_MONTHS: [&str; 12] = [
    "janeiro",
    "fevereiro",
    "março",
    "abril",
    "maio",
    "junho",
    "julho",
    "agosto",
    "setembro",
    "outubro",
    "novembro",
    "dezembro",
];

/// When a game comes out, saying no more than the store does.
pub fn release(release: Release) -> String {
    let Some(date) = release.date else {
        return "Sem data".into();
    };
    let month = MONTHS[date.month0() as usize];
    match release.precision {
        DatePrecision::Day => format!("{} {month} {}", date.day(), date.year()),
        DatePrecision::Month => format!("{month} {}", date.year()),
        DatePrecision::Quarter => format!("{}º tri {}", date.month0() / 3 + 1, date.year()),
        DatePrecision::Year => date.year().to_string(),
    }
}

/// The part of the calendar a release falls in: its month, or the whole period the store gives.
pub fn release_period(release: Release) -> String {
    let Some(date) = release.date else {
        return "Sem data".into();
    };
    match release.precision {
        DatePrecision::Day | DatePrecision::Month => {
            format!(
                "{} de {}",
                capitalized(FULL_MONTHS[date.month0() as usize]),
                date.year()
            )
        }
        DatePrecision::Quarter => {
            format!("{}º trimestre de {}", date.month0() / 3 + 1, date.year())
        }
        DatePrecision::Year => format!("Em {}", date.year()),
    }
}

fn capitalized(word: &str) -> String {
    let mut chars = word.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// Label for one game.
pub fn status(status: GameStatus) -> &'static str {
    match status {
        GameStatus::Playing => "Jogando",
        GameStatus::Backlog => "Backlog",
        GameStatus::Wishlist => "Desejado",
        GameStatus::Paused => "Pausado",
        GameStatus::Dropped => "Largado",
    }
}

/// Label for a group of games.
pub fn status_group(status: GameStatus) -> &'static str {
    match status {
        GameStatus::Playing => "Jogando",
        GameStatus::Backlog => "Backlog",
        GameStatus::Wishlist => "Desejados",
        GameStatus::Paused => "Pausados",
        GameStatus::Dropped => "Largados",
    }
}

pub fn provider(provider: Provider) -> &'static str {
    match provider {
        Provider::Igdb => "IGDB",
        Provider::Vndb => "VNDB",
        Provider::Steam => "Steam",
    }
}

pub fn platform(platform: Platform) -> &'static str {
    match platform {
        Platform::Steam => "Steam",
        Platform::Playstation => "PlayStation",
        Platform::Vndb => "VNDB",
        Platform::Jast => "JAST Store",
    }
}

pub fn scheme(scheme: Scheme) -> &'static str {
    match scheme {
        Scheme::Carbon => "Carbon Dark",
        Scheme::Purple => "Roxo",
    }
}

/// Label for a list of an account. "Zerado" is kept for the list the user curates here.
pub fn shelf(kind: ShelfKind) -> &'static str {
    match kind {
        ShelfKind::Featured => "Destaques",
        ShelfKind::Deals => "Em promoção",
        ShelfKind::Hot => "Em alta esta semana",
        ShelfKind::TopSellers => "Mais vendidos",
        ShelfKind::NewReleases => "Lançamentos",
        ShelfKind::Upcoming => "Em breve",
        ShelfKind::HighlyRated => "Mais bem avaliados",
        ShelfKind::Free => "Gratuitos para jogar",
    }
}

pub fn account_list(platform: Platform, list: AccountList) -> &'static str {
    match list {
        AccountList::Library if platform == Platform::Vndb => "Sem situação",
        AccountList::Library => "Na conta",
        AccountList::Playing => "Lendo",
        AccountList::Finished => "Terminados",
        AccountList::Paused => "Pausados",
        AccountList::Dropped => "Largados",
        AccountList::Wishlist => "Wishlist",
    }
}

pub fn date(date: NaiveDate) -> String {
    date.format("%d/%m/%Y").to_string()
}

/// "Hoje" or "Ontem". None for any other day.
pub fn recent_day(date: NaiveDate, today: NaiveDate) -> Option<&'static str> {
    match (today - date).num_days() {
        0 => Some("Hoje"),
        1 => Some("Ontem"),
        _ => None,
    }
}

/// "6 de dezembro".
pub fn day_and_month(date: NaiveDate) -> String {
    format!("{} de {}", date.day(), FULL_MONTHS[date.month0() as usize])
}

pub fn weekday(date: NaiveDate) -> &'static str {
    match date.weekday() {
        Weekday::Mon => "segunda-feira",
        Weekday::Tue => "terça-feira",
        Weekday::Wed => "quarta-feira",
        Weekday::Thu => "quinta-feira",
        Weekday::Fri => "sexta-feira",
        Weekday::Sat => "sábado",
        Weekday::Sun => "domingo",
    }
}

pub fn short_date(date: NaiveDate) -> String {
    format!("{:02} {}", date.day(), MONTHS[date.month0() as usize])
}

/// Empty input means "no date"; `Err` means the text is not a date.
pub fn parse_date(text: &str) -> Result<Option<NaiveDate>, ()> {
    if !text.contains(|c: char| c.is_ascii_digit()) {
        return Ok(None);
    }
    NaiveDate::parse_from_str(text.trim(), "%d/%m/%Y")
        .ok()
        .filter(|date| date.year() >= 1970)
        .map(Some)
        .ok_or(())
}

pub fn playtime(minutes: i64) -> String {
    match minutes {
        ..=0 => "Nunca jogado".into(),
        1..=59 => format!("{minutes} min"),
        _ => format!("{} h", minutes / 60),
    }
}

/// How long a session lasted: "45 min", "2 h", "2 h 5 min".
pub fn minutes(minutes: i64) -> String {
    let minutes = minutes.max(0);
    match (minutes / 60, minutes % 60) {
        (0, minutes) => format!("{minutes} min"),
        (hours, 0) => format!("{hours} h"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}

/// A time to beat, to the nearest half hour, as players read it: "12,5 h".
pub fn hours(seconds: u32) -> String {
    let halves = (seconds + 900) / 1800;
    match halves {
        0 => format!("{} min", (seconds + 30) / 60),
        _ if halves.is_multiple_of(2) => format!("{} h", halves / 2),
        _ => format!("{},5 h", halves / 2),
    }
}

/// A size on disk as Windows shows it, in powers of 1024 and with a decimal comma: "22,3 GB".
pub fn bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut size = bytes as f64;
    let mut unit = 0;
    while size >= 1024.0 && unit < UNITS.len() - 1 {
        size /= 1024.0;
        unit += 1;
    }
    let shown = if unit == 0 || size >= 100.0 {
        format!("{size:.0}")
    } else {
        format!("{size:.1}").replace('.', ",")
    };
    format!("{shown} {}", UNITS[unit])
}

/// The part of something already done, as a whole number. Never 100 before the end.
pub fn percent(share: f32) -> u32 {
    (share * 100.) as u32
}

/// How long until a download ends: "40 s", "12 min", "2 h 5 min".
pub fn remaining(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{seconds} s"),
        _ => minutes((seconds / 60) as i64),
    }
}

pub fn count(count: usize, singular: &str, plural: &str) -> String {
    format!("{count} {}", if count == 1 { singular } else { plural })
}

/// How long ago something happened: "há 3 h".
pub fn ago(then: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let minutes = (now - then).num_minutes();
    match minutes {
        ..=0 => "agora há pouco".into(),
        1..60 => format!("há {minutes} min"),
        60..1440 => format!("há {} h", minutes / 60),
        1440..43_200 => format!("há {}", days(minutes / 1440)),
        43_200..525_600 => format!("há {}", count((minutes / 43_200) as usize, "mês", "meses")),
        _ => format!("há {}", count((minutes / 525_600) as usize, "ano", "anos")),
    }
}

/// "431.299".
pub fn thousands(number: u32) -> String {
    let digits = number.to_string();
    let mut text = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push('.');
        }
        text.push(digit);
    }
    text
}

/// Days spent on a playthrough, counting both ends. `None` when the dates are out of order.
pub fn days_between(start: NaiveDate, finish: NaiveDate) -> Option<i64> {
    let days = (finish - start).num_days() + 1;
    (days > 0).then_some(days)
}

/// [`days_between`] the start and the end of a playthrough, when both are known.
pub fn duration(entry: &FinishedInput) -> Option<i64> {
    days_between(entry.started_on?, entry.finished_on?)
}

pub fn days(days: i64) -> String {
    count(days as usize, "dia", "dias")
}

/// Case-insensitive search that ignores the accents of Portuguese and romanised titles.
pub fn matches(title: &str, query: &str) -> bool {
    let query = fold(query.trim());
    query.is_empty() || fold(title).contains(&query)
}

pub fn fold(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' | 'ō' => 'o',
            'ú' | 'ù' | 'û' | 'ü' | 'ū' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            other => other,
        })
        .collect()
}

/// Small words that are common in English and never Portuguese, and the other way round.
const ENGLISH_WORDS: [&str; 20] = [
    "the", "and", "of", "to", "is", "you", "your", "in", "with", "for", "that", "this", "it",
    "are", "on", "an", "from", "be", "by", "their",
];
const PORTUGUESE_WORDS: [&str; 20] = [
    "de", "que", "não", "uma", "um", "com", "para", "é", "os", "do", "da", "dos", "das", "em",
    "na", "seu", "sua", "por", "mais", "você",
];

/// Whether a text reads as English rather than Portuguese, by the small words each uses most. It
/// only decides whether translating the text is offered.
pub fn looks_english(text: &str) -> bool {
    let (mut english, mut portuguese) = (0, 0);
    for word in text.split(|c: char| !c.is_alphanumeric()) {
        let word = word.to_lowercase();
        english += usize::from(ENGLISH_WORDS.contains(&word.as_str()));
        portuguese += usize::from(PORTUGUESE_WORDS.contains(&word.as_str()));
    }
    english > portuguese
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_how_long_a_session_lasted() {
        assert_eq!(minutes(45), "45 min");
        assert_eq!(minutes(120), "2 h");
        assert_eq!(minutes(125), "2 h 5 min");
    }

    #[test]
    fn shows_sizes_on_disk() {
        assert_eq!(bytes(512), "512 B");
        assert_eq!(bytes(23_972_777_816), "22,3 GB");
        assert_eq!(bytes(150 * 1024 * 1024), "150 MB");
    }

    #[test]
    fn tells_english_from_portuguese() {
        assert!(looks_english(
            "Explore a vast ruined kingdom of insects and heroes. Descend into the world of Hallownest."
        ));
        assert!(!looks_english(
            "Explore um vasto reino em ruínas de insetos e heróis. Desça ao mundo de Hallownest."
        ));
        assert!(
            !looks_english("Hollow Knight"),
            "a name alone is no reason to translate"
        );
    }

    #[test]
    fn separates_thousands() {
        assert_eq!(thousands(7), "7");
        assert_eq!(thousands(431), "431");
        assert_eq!(thousands(12_345), "12.345");
        assert_eq!(thousands(1_431_299), "1.431.299");
    }

    #[test]
    fn tells_how_long_ago() {
        let now = DateTime::from_timestamp(1_700_000_000, 0).unwrap();
        let before = |minutes| ago(now - chrono::Duration::minutes(minutes), now);
        assert_eq!(before(0), "agora há pouco");
        assert_eq!(before(59), "há 59 min");
        assert_eq!(before(60), "há 1 h");
        assert_eq!(before(1440), "há 1 dia");
        assert_eq!(before(60 * 24 * 65), "há 2 meses");
        assert_eq!(before(60 * 24 * 364), "há 12 meses");
        assert_eq!(before(60 * 24 * 365), "há 1 ano");
    }

    #[test]
    fn parses_dates() {
        assert_eq!(parse_date(""), Ok(None));
        assert_eq!(parse_date("__/__/____"), Ok(None));
        assert_eq!(
            parse_date("05/12/2026"),
            Ok(NaiveDate::from_ymd_opt(2026, 12, 5))
        );
        assert_eq!(parse_date("31/02/2026"), Err(()));
        assert_eq!(parse_date("05/12/20"), Err(()));
    }

    #[test]
    fn counts_days_and_rejects_reversed_dates() {
        let day = |d| NaiveDate::from_ymd_opt(2026, 1, d).unwrap();
        assert_eq!(days_between(day(1), day(1)), Some(1));
        assert_eq!(days_between(day(1), day(7)), Some(7));
        assert_eq!(days_between(day(7), day(1)), None);
    }

    #[test]
    fn rounds_times_to_beat_to_half_hours() {
        assert_eq!(hours(600), "10 min");
        assert_eq!(hours(36000), "10 h");
        assert_eq!(hours(37800), "10,5 h");
        assert_eq!(hours(38600), "10,5 h");
        assert_eq!(hours(39000), "11 h");
    }

    #[test]
    fn search_ignores_case_and_accents() {
        assert!(matches("ABZÛ", "abzu"));
        assert!(matches("心霊物件 | Haunted Property", "心霊"));
        assert!(!matches("Stray", "strays"));
    }

    #[test]
    fn says_no_more_of_a_release_than_the_store() {
        let date = NaiveDate::from_ymd_opt(2027, 5, 20).unwrap();
        let within = |precision| Release::within(date, precision);
        assert_eq!(release(within(DatePrecision::Day)), "20 mai 2027");
        assert_eq!(release(within(DatePrecision::Month)), "mai 2027");
        assert_eq!(release(within(DatePrecision::Quarter)), "2º tri 2027");
        assert_eq!(release(within(DatePrecision::Year)), "2027");
        assert_eq!(release(Release::coming()), "Sem data");
        assert_eq!(release_period(within(DatePrecision::Day)), "Maio de 2027");
        assert_eq!(
            release_period(within(DatePrecision::Quarter)),
            "2º trimestre de 2027"
        );
        assert_eq!(release_period(within(DatePrecision::Year)), "Em 2027");
    }
}
