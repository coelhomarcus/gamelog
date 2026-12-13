//! Import of the owner's original catalogue, a CSV export of a spreadsheet.
//!
//! Columns: title, start date, finish date, platform, notes. Dates are `dd/mm/yyyy`.
//! A row with a finish date is a finished playthrough; a row without one is a game being
//! played right now.

use std::collections::HashMap;

use chrono::NaiveDate;
use gamelog_shared::{FinishedInput, GameInput, GameStatus, ImportReport};

use crate::{
    db::Db,
    error::{Error, Result},
};

/// Rows that share a title but are different games. Every other repeated title is a replay.
const DISTINCT_GAMES: &[(&str, &str, &str)] = &[("God of War", "PS4", "God of War (2018)")];

type ParsedGame = (GameInput, Vec<FinishedInput>);

pub async fn import_csv(db: &Db, content: &str) -> Result<ImportReport> {
    let (games, warnings) = parse(content)?;
    let rows: usize = games.iter().map(|(_, entries)| entries.len()).sum();
    let (games_created, finished_created) = db.import(&games).await?;
    Ok(ImportReport {
        games_created,
        finished_created,
        rows_skipped: rows - finished_created,
        warnings,
    })
}

fn parse(content: &str) -> Result<(Vec<ParsedGame>, Vec<String>)> {
    let mut reader = csv::ReaderBuilder::new()
        .flexible(true)
        .trim(csv::Trim::All)
        .from_reader(content.trim_start_matches('\u{feff}').as_bytes());

    let mut games: Vec<ParsedGame> = Vec::new();
    let mut index_by_title: HashMap<String, usize> = HashMap::new();
    let mut warnings = Vec::new();

    for (index, record) in reader.records().enumerate() {
        let line = index + 2;
        let record = record.map_err(|e| Error::Invalid(format!("line {line}: {e}")))?;
        let field = |column: usize| record.get(column).filter(|value| !value.is_empty());

        let Some(raw_title) = field(0) else { continue };
        let platform = field(3).map(str::to_owned);
        let title = resolve_title(raw_title, platform.as_deref());
        let started_on = parse_date(field(1), line)?;
        let finished_on = parse_date(field(2), line)?;
        let notes = field(4).unwrap_or_default().to_owned();

        if let (Some(start), Some(finish)) = (started_on, finished_on)
            && finish < start
        {
            warnings.push(format!(
                "{title}: finished on {} but started on {}",
                finish.format("%d/%m/%Y"),
                start.format("%d/%m/%Y")
            ));
        }

        let position = *index_by_title.entry(title.clone()).or_insert_with(|| {
            let game = GameInput {
                title,
                platform: platform.clone(),
                ..Default::default()
            };
            games.push((game, Vec::new()));
            games.len() - 1
        });
        let (game, entries) = &mut games[position];
        if finished_on.is_some() {
            entries.push(FinishedInput {
                started_on,
                finished_on,
                platform,
                notes,
                ..Default::default()
            });
        } else {
            game.status = Some(GameStatus::Playing);
            game.started_on = started_on;
            game.platform = platform;
            game.notes = notes;
        }
    }
    Ok((games, warnings))
}

fn resolve_title(title: &str, platform: Option<&str>) -> String {
    DISTINCT_GAMES
        .iter()
        .find(|(name, system, _)| *name == title && Some(*system) == platform)
        .map_or(title, |(_, _, resolved)| resolved)
        .to_owned()
}

fn parse_date(value: Option<&str>, line: usize) -> Result<Option<NaiveDate>> {
    value
        .map(|value| {
            NaiveDate::parse_from_str(value, "%d/%m/%Y")
                .map_err(|_| Error::Invalid(format!("line {line}: invalid date \"{value}\"")))
        })
        .transpose()
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "Nome,Início,Término,Versão,Observação\n";

    fn parse_rows(rows: &str) -> (Vec<ParsedGame>, Vec<String>) {
        parse(&format!("{HEADER}{rows}")).unwrap()
    }

    #[test]
    fn unfinished_rows_become_games_being_played() {
        let (games, _) = parse_rows("Final Fantasy VII Rebirth,27/07/2026,,PS5,\n");
        assert_eq!(games[0].0.status, Some(GameStatus::Playing));
        assert!(games[0].1.is_empty());
    }

    #[test]
    fn replays_share_a_game_but_distinct_games_do_not() {
        let (games, _) = parse_rows(
            "Resident Evil 7: Biohazard,14/03/2024,15/03/2024,PC,\n\
             Resident Evil 7: Biohazard,27/11/2018,22/12/2018,PS4,\n\
             God of War,20/05/2026,21/05/2026,PS2,PCSX2\n\
             God of War,04/06/2019,23/07/2019,PS4,\n",
        );
        let summary: Vec<_> = games
            .iter()
            .map(|(game, entries)| (game.title.as_str(), entries.len()))
            .collect();
        assert_eq!(
            summary,
            [
                ("Resident Evil 7: Biohazard", 2),
                ("God of War", 1),
                ("God of War (2018)", 1)
            ]
        );
    }

    #[test]
    fn keeps_commas_unicode_and_suspicious_dates() {
        let (games, warnings) = parse_rows(
            "\"No, I'm Not A Human\",05/10/2025,05/10/2025,PC,\"Final 3,4\"\n\
             心霊物件 | Haunted Property,08/06/2025,08/06/2025,PC,\n\
             Resident Evil 4,03/05/2023,05/04/2023,PC,\n",
        );
        assert_eq!(games[0].0.title, "No, I'm Not A Human");
        assert_eq!(games[0].1[0].notes, "Final 3,4");
        assert_eq!(games[1].0.title, "心霊物件 | Haunted Property");
        assert_eq!(warnings.len(), 1);
        assert_eq!(games[2].1.len(), 1);
    }

    #[test]
    fn invalid_dates_name_the_line() {
        let error = parse(&format!("{HEADER}Game,2026-01-01,,PC,\n")).unwrap_err();
        assert!(error.to_string().contains("line 2"));
    }
}
