//! The catalogue as a plain list to keep or open in a spreadsheet: one line for each time a game was
//! finished, and one for each game never finished. Unlike a backup, nothing reads it back.

use std::collections::HashMap;

use anyhow::Result;
use chrono::NaiveDate;
use serde::Serialize;
use uroboros_shared::{Backup, Game};

use crate::{format, systems};

/// The kinds of file the list is saved as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Csv,
    Json,
}

impl Kind {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Csv => "csv",
            Self::Json => "json",
        }
    }

    pub fn write(self, backup: &Backup) -> Result<String> {
        let rows = rows(backup);
        Ok(match self {
            Self::Csv => csv(&rows),
            Self::Json => serde_json::to_string_pretty(&rows)?,
        })
    }
}

/// One line of the list. The names are those the user reads in the file.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Row {
    #[serde(rename = "jogo")]
    pub title: String,
    #[serde(rename = "estante")]
    pub shelf: Option<&'static str>,
    #[serde(rename = "plataforma")]
    pub platform: Option<String>,
    pub played_on: Option<String>,
    #[serde(rename = "inicio")]
    pub started_on: Option<NaiveDate>,
    #[serde(rename = "termino")]
    pub finished_on: Option<NaiveDate>,
    /// Out of five stars, in halves, as the app shows it.
    #[serde(rename = "nota")]
    pub stars: Option<f32>,
    /// Of every session of the game, not only of this time it was finished.
    #[serde(rename = "horas_jogadas")]
    pub hours: Option<f32>,
    #[serde(rename = "desenvolvedora")]
    pub developer: Option<String>,
    #[serde(rename = "lancamento")]
    pub release_date: Option<NaiveDate>,
    #[serde(rename = "generos")]
    pub genres: Vec<String>,
    #[serde(rename = "anotacoes")]
    pub notes: String,
}

const HEADER: [&str; 12] = [
    "Jogo",
    "Estante",
    "Plataforma",
    "Onde jogou",
    "Início",
    "Término",
    "Nota",
    "Horas jogadas",
    "Desenvolvedora",
    "Lançamento",
    "Gêneros",
    "Anotações",
];

pub fn rows(backup: &Backup) -> Vec<Row> {
    // As the accounts count them, like the page of the game.
    let mut minutes: HashMap<i64, i64> = HashMap::new();
    for account in &backup.platform_games {
        if let Some(game_id) = account.game_id {
            *minutes.entry(game_id).or_default() += account.playtime_minutes.max(0);
        }
    }
    let games: HashMap<i64, &Game> = backup.games.iter().map(|game| (game.id, game)).collect();
    let row = |game: &Game| Row {
        title: game.data.title.clone(),
        shelf: game.data.status.map(format::status),
        platform: system_name(game.data.platform.as_deref()),
        played_on: None,
        started_on: game.data.started_on,
        finished_on: None,
        stars: None,
        hours: (minutes.get(&game.id).copied())
            .filter(|minutes| *minutes > 0)
            .map(|minutes| (minutes as f32 / 6.).round() / 10.),
        developer: game.data.developer.clone(),
        release_date: game.data.release_date,
        genres: game.data.genres.clone(),
        notes: game.data.notes.trim().to_owned(),
    };
    let mut rows: Vec<Row> = Vec::new();
    for entry in &backup.finished {
        let Some(game) = games.get(&entry.data.game_id) else {
            continue;
        };
        let finished = &entry.data;
        let base = row(game);
        rows.push(Row {
            platform: system_name(finished.platform.as_deref()).or(base.platform.clone()),
            played_on: system_name(finished.played_on.as_deref()),
            started_on: finished.started_on.or(base.started_on),
            finished_on: finished.finished_on,
            stars: finished.rating.map(|rating| f32::from(rating) / 2.),
            notes: [finished.notes.trim(), &base.notes]
                .into_iter()
                .filter(|notes| !notes.is_empty())
                .collect::<Vec<_>>()
                .join("\n\n"),
            ..base
        });
    }
    let finished: Vec<i64> = backup
        .finished
        .iter()
        .map(|entry| entry.data.game_id)
        .collect();
    rows.extend(
        (backup.games.iter())
            .filter(|game| !finished.contains(&game.id))
            .map(row),
    );
    rows.sort_by(|a, b| {
        (a.title.to_lowercase().cmp(&b.title.to_lowercase()))
            .then(a.finished_on.cmp(&b.finished_on))
    });
    rows
}

/// What the app calls a system, from the code a game keeps.
fn system_name(code: Option<&str>) -> Option<String> {
    let code = code?.trim();
    if code.is_empty() {
        return None;
    }
    Some(systems::find(code).map_or_else(|| code.to_owned(), |system| system.name.to_owned()))
}

/// As Excel opens it in Portuguese without asking: fields apart by `;`, decimals with a comma and a
/// mark at the start that says the text is UTF-8, or the accents come out wrong.
fn csv(rows: &[Row]) -> String {
    let mut text = String::from('\u{feff}');
    let mut line = |fields: Vec<String>| {
        let fields: Vec<String> = fields.iter().map(|field| quoted(field)).collect();
        text.push_str(&fields.join(";"));
        text.push_str("\r\n");
    };
    line(HEADER.map(str::to_owned).to_vec());
    for row in rows {
        let date = |date: Option<NaiveDate>| date.map(|date| date.to_string()).unwrap_or_default();
        let number = |value: Option<f32>| value.map(decimal).unwrap_or_default();
        line(vec![
            row.title.clone(),
            row.shelf.unwrap_or_default().to_owned(),
            row.platform.clone().unwrap_or_default(),
            row.played_on.clone().unwrap_or_default(),
            date(row.started_on),
            date(row.finished_on),
            number(row.stars),
            number(row.hours),
            row.developer.clone().unwrap_or_default(),
            date(row.release_date),
            row.genres.join(", "),
            row.notes.clone(),
        ]);
    }
    text
}

/// "4,5", and "4" for a whole number.
fn decimal(value: f32) -> String {
    let text = format!("{value:.1}");
    text.strip_suffix(".0")
        .map_or_else(|| text.replace('.', ","), str::to_owned)
}

fn quoted(field: &str) -> String {
    if field.contains([';', '"', '\n', '\r']) {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use chrono::Utc;
    use uroboros_shared::{
        BACKUP_VERSION, FinishedEntry, FinishedInput, GameInput, GameStatus, Platform, PlatformGame,
    };

    use super::*;

    fn game(id: i64, title: &str) -> Game {
        let now = Utc::now();
        Game {
            id,
            data: GameInput {
                title: title.into(),
                ..GameInput::default()
            },
            time_to_beat: None,
            created_at: now,
            updated_at: now,
        }
    }

    fn date(day: u32) -> Option<NaiveDate> {
        NaiveDate::from_ymd_opt(2024, 3, day)
    }

    fn backup() -> Backup {
        let mut outer = game(1, "Outer Wilds");
        outer.data.notes = "Melhor jogo".into();
        outer.data.platform = Some("pc".into());
        let mut zelda = game(2, "Zelda; \"Breath\"");
        zelda.data.status = Some(GameStatus::Playing);
        zelda.data.started_on = date(1);
        let finished = |id, finished_on, rating| FinishedEntry {
            id,
            data: FinishedInput {
                game_id: 1,
                finished_on,
                rating,
                notes: format!("Vez {id}"),
                ..FinishedInput::default()
            },
        };
        let mut steam = PlatformGame::new(Platform::Steam, "753640".into(), "Outer Wilds".into());
        steam.game_id = Some(1);
        steam.playtime_minutes = 150;
        Backup {
            version: BACKUP_VERSION,
            created_at: Utc::now(),
            games: vec![zelda, outer],
            finished: vec![
                finished(2, date(20), Some(10)),
                finished(1, date(10), Some(9)),
            ],
            platform_games: vec![steam],
            hidden_platform_games: Vec::new(),
            account_artwork: Vec::new(),
            collections: Vec::new(),
            up_next: Vec::new(),
            gallery: Vec::new(),
        }
    }

    #[test]
    fn lists_each_playthrough_and_each_game_never_finished() {
        let rows = rows(&backup());
        let titles: Vec<_> = rows.iter().map(|row| row.title.as_str()).collect();
        assert_eq!(titles, ["Outer Wilds", "Outer Wilds", "Zelda; \"Breath\""]);
        assert_eq!(rows[0].finished_on, date(10));
        assert_eq!(rows[0].stars, Some(4.5));
        assert_eq!(rows[0].hours, Some(2.5));
        assert_eq!(rows[0].notes, "Vez 1\n\nMelhor jogo");
        assert_eq!(rows[1].stars, Some(5.));
        assert_eq!(rows[2].shelf, Some("Jogando"));
        assert_eq!(rows[2].started_on, date(1));
        assert_eq!(rows[2].hours, None);
    }

    #[test]
    fn writes_a_csv_excel_opens_in_portuguese() {
        let text = Kind::Csv.write(&backup()).unwrap();
        let lines: Vec<_> = text.split("\r\n").collect();
        assert!(lines[0].starts_with("\u{feff}Jogo;Estante;Plataforma;Onde jogou;Início"));
        assert!(lines[1].starts_with("Outer Wilds;;"));
        assert!(lines[1].contains(";2024-03-10;4,5;2,5;"));
        assert!(lines[2].contains(";5;"));
        assert!(text.contains("\"Zelda; \"\"Breath\"\"\";Jogando;"));
    }

    #[test]
    fn writes_json_with_the_same_fields() {
        let text = Kind::Json.write(&backup()).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value[0]["jogo"], "Outer Wilds");
        assert_eq!(value[0]["termino"], "2024-03-10");
        assert_eq!(value[0]["nota"], 4.5);
        assert_eq!(value[2]["estante"], "Jogando");
    }
}
