//! One playthrough per finish, just as in the diary. Only dated finishes belong to a year.
use chrono::{Datelike as _, Local, NaiveDate};
use std::collections::{BTreeMap, HashMap, HashSet};
use uroboros_shared::{GameStatus, Library};

#[derive(Default)]
pub(super) struct Stats {
    pub added: [usize; 12],
    pub finished: [usize; 12],
    pub days: BTreeMap<NaiveDate, usize>,
    pub ratings: [usize; 10],
    pub titles: usize,
    pub undated: usize,
    pub platforms: Vec<(String, usize)>,
    pub developers: Vec<(String, usize)>,
    pub backlog: usize,
    pub timed: usize,
    pub seconds: u64,
}

fn ranking(counts: HashMap<&str, usize>) -> Vec<(String, usize)> {
    let mut rows: Vec<_> = counts
        .into_iter()
        .map(|(name, n)| (name.to_owned(), n))
        .collect();
    rows.sort_unstable_by(|(a, x), (b, y)| y.cmp(x).then_with(|| a.cmp(b)));
    rows.truncate(3);
    rows
}

impl Stats {
    pub fn new(library: &Library, year: i32) -> Self {
        let mut stats = Self::default();
        let mut platforms = HashMap::new();
        let mut developers = HashMap::new();
        let mut titles = HashSet::new();
        let mut games = HashMap::new();
        for game in &library.games {
            games.insert(game.id, &game.data);
            let date = game.created_at.with_timezone(&Local);
            if date.year() == year && game.data.status != Some(GameStatus::Wishlist) {
                stats.added[date.month0() as usize] += 1;
            }
            if game.data.status == Some(GameStatus::Backlog) {
                stats.backlog += 1;
                if let Some(seconds) = game
                    .time_to_beat
                    .as_ref()
                    .and_then(|t| t.main)
                    .filter(|s| *s > 0)
                {
                    stats.timed += 1;
                    stats.seconds += u64::from(seconds);
                }
            }
        }
        for entry in &library.finished {
            let f = &entry.data;
            let Some(date) = f.finished_on else {
                stats.undated += 1;
                continue;
            };
            if date.year() != year {
                continue;
            }
            titles.insert(f.game_id);
            *stats.days.entry(date).or_default() += 1;
            stats.finished[date.month0() as usize] += 1;
            if let Some(r @ 1..=10) = f.rating {
                stats.ratings[usize::from(r - 1)] += 1;
            }
            let game = games.get(&f.game_id);
            if let Some(name) = f
                .played_on
                .as_deref()
                .or(f.platform.as_deref())
                .or_else(|| game.and_then(|g| g.platform.as_deref()))
                .filter(|v| !v.trim().is_empty())
            {
                *platforms.entry(name).or_default() += 1;
            }
            if let Some(name) = game
                .and_then(|g| g.developer.as_deref())
                .filter(|s| !s.trim().is_empty())
            {
                *developers.entry(name).or_default() += 1;
            }
        }
        stats.titles = titles.len();
        stats.platforms = ranking(platforms);
        stats.developers = ranking(developers);
        stats
    }

    pub fn average(&self) -> String {
        let n: usize = self.ratings.iter().sum();
        if n == 0 {
            return "—".into();
        }
        let sum: usize = self
            .ratings
            .iter()
            .enumerate()
            .map(|(i, count)| (i + 1) * count)
            .sum();
        format!("{:.1}", sum as f64 / n as f64).replace('.', ",")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uroboros_shared::{FinishedEntry, FinishedInput};
    #[test]
    fn replay_and_leap_day_count_without_duplicate_titles() {
        let day = NaiveDate::from_ymd_opt(2024, 2, 29);
        let finished = [
            (day, 10),
            (day, 7),
            (None, 1),
            (NaiveDate::from_ymd_opt(2025, 1, 1), 5),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, (finished_on, rating))| FinishedEntry {
            id: i as i64,
            data: FinishedInput {
                game_id: 1,
                finished_on,
                rating: Some(rating),
                platform: Some("PS1".into()),
                played_on: Some("PC".into()),
                ..Default::default()
            },
        })
        .collect();
        let library = Library {
            games: vec![],
            platform_games: vec![],
            finished,
        };
        let stats = Stats::new(&library, 2024);
        assert_eq!(stats.days[&day.unwrap()], 2);
        assert_eq!(stats.titles, 1);
        assert_eq!(stats.undated, 1);
        assert_eq!(stats.finished[1], 2);
        assert_eq!(stats.platforms, vec![("PC".into(), 2)]);
        assert_eq!(stats.average(), "8,5");
        assert_eq!(Stats::new(&library, 2023).average(), "—");
    }
}
