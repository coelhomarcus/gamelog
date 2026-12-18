//! What the page of a game shows that is read when it opens: its art, news, achievements,
//! description, translation and time to beat.

use std::time::Instant;

use gpui_kit::{App, Context};
use uroboros_backend::integrations::box_source;
use uroboros_backend::sync::{BoxIndex, BoxPhase};
use uroboros_shared::{
    AccountList, BoxArt, Library, LogoPlace, PageArt, Platform, TranslationRequest,
};

use super::{
    Achievements, AppState, Loaded, Lookup, NEWS_LIFETIME, Presentation, Translated, flatten,
};
use crate::api::Subject;

/// Publish each answer independently. Never borrow a side or a disc from
/// another edition. The user's saved choice takes precedence in box_of().
fn merge_boxes(
    previous: &[BoxArt],
    mut found: Vec<BoxArt>,
    supplement: bool,
    system: Option<&str>,
) -> Vec<BoxArt> {
    let kept = previous
        .iter()
        .filter(|art| box_source(art).is_some() != supplement)
        .cloned();
    if supplement {
        found.splice(0..0, kept);
    } else {
        found.extend(kept);
    }
    found.sort_by_key(|art| art.system.is_some() && art.system.as_deref() != system);
    found
}

impl AppState {
    /// What the page of a game shows besides the catalogue. Each is read once.
    pub(super) fn load_game_page(&mut self, id: i64, cx: &mut Context<Self>) {
        self.look_up_time_to_beat(id, false, cx);
        self.load_achievements(Subject::Game(id), false, cx);
        self.load_presentation(Subject::Game(id), cx);
        self.load_boxes(id, cx);
        let app = self.steam_app_of(id);
        if let Some(title) = self.game(id).map(|game| game.data.title.clone()) {
            self.load_page_art(title, app, cx);
        }
        if let Some(app_id) = app {
            self.load_owners(app_id, cx);
            self.load_news(app_id, cx);
        }
        if let Some(title_id) = self.playstation_title_of(id) {
            self.load_players(title_id, cx);
        }
    }

    /// The title id of the game on the PlayStation account, which played games have and wishes
    /// do not: they have the id of the store.
    pub fn playstation_title_of(&self, id: i64) -> Option<String> {
        self.platform_games_of(id)
            .find(|game| {
                game.platform == Platform::Playstation && game.list != AccountList::Wishlist
            })
            .map(|game| game.external_id.clone())
    }

    /// Reads which PlayStation friends played a title. Once per run unless it failed, and only
    /// with PlayStation connected.
    fn load_players(&mut self, title_id: String, cx: &mut Context<Self>) {
        if !self.integrations.playstation
            || matches!(
                self.players.get(&title_id),
                Some(Loaded::Pending | Loaded::Ready(_))
            )
        {
            return;
        }
        let Some(api) = self.api.clone() else { return };
        self.players.insert(title_id.clone(), Loaded::Pending);
        cx.notify();
        let asked = title_id.clone();
        let request = api.spawn(move |api| api.friends_playing(asked));
        cx.spawn(async move |this, cx| {
            let result = flatten(request.await);
            this.update(cx, |this, cx| {
                let entry = match result {
                    Ok(found) => Loaded::Ready(found),
                    Err(error) => Loaded::Failed(error.to_string().into()),
                };
                this.players.insert(title_id, entry);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Looks for the logo and the banner of a game. Once per run, unless it failed.
    fn load_page_art(&mut self, title: String, app: Option<i64>, cx: &mut Context<Self>) {
        let key = (title, app);
        if let Some(Loaded::Pending | Loaded::Ready(_)) = self.page_art.get(&key) {
            return;
        }
        let Some(api) = self.api.clone() else { return };
        self.page_art.insert(key.clone(), Loaded::Pending);
        cx.notify();
        let title = key.0.clone();
        let request = api.spawn(move |api| api.page_art(title, app));
        cx.spawn(async move |this, cx| {
            let result = flatten(request.await);
            this.update(cx, |this, cx| {
                let entry = match result {
                    Ok(art) => Loaded::Ready(art),
                    Err(error) => Loaded::Failed(error.to_string().into()),
                };
                this.page_art.insert(key, entry);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The visual novel a catalogue game is on VNDB: its own, or the one of the account linked to it.
    pub fn novel_of(&self, game_id: i64) -> Option<String> {
        self.game(game_id)?.data.vndb_id.clone().or_else(|| {
            self.platform_games_of(game_id)
                .find(|game| game.platform == Platform::Vndb)
                .map(|game| game.external_id.clone())
        })
    }

    /// Keep the on-disk index and any edition the user chose. Invalidate
    /// pending lookups so a late response cannot repopulate the view.
    pub fn set_boxes_enabled(
        &mut self,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        if self.config.show_3d_boxes == enabled {
            return Ok(());
        }
        let mut config = self.config.clone();
        config.show_3d_boxes = enabled;
        config.save()?;
        self.config = config;
        if let Some(api) = &self.api {
            api.backend().enable_boxes(enabled);
        }
        if enabled {
            self.load_box_previews(cx);
            if let Some(id) = self.page_game(self.route) {
                self.load_boxes(id, cx);
            }
        } else {
            self.box_revision += 1;
            self.box_index = BoxIndex::default();
            self.boxes.clear();
            self.box_previews.clear();
        }
        cx.notify();
        Ok(())
    }

    /// The library is usable immediately. Only the metadata of the first
    /// edition is read ahead, never the images of an entire catalogue.
    pub(super) fn load_box_previews(&mut self, cx: &mut Context<Self>) {
        if !self.config.show_3d_boxes {
            return;
        }
        let Some(api) = self.api.clone() else { return };
        // Price and account updates have their own lifetime. Only a new
        // catalogue lookup or index supersedes the batch in flight.
        self.box_revision += 1;
        if self.library.games.is_empty() {
            self.box_previews.clear();
            return;
        }
        let revision = self.box_revision;
        let request = api.spawn(crate::api::Api::box_previews);
        cx.spawn(async move |this, cx| {
            let Ok(previews) = flatten(request.await) else {
                return;
            };
            this.update(cx, |this, cx| {
                if this.box_revision == revision {
                    this.box_previews = previews;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Each time the boxes of LaunchBox are read, looks again for those of the games whose pages were
    /// opened: one opened while they were on their way, the first time the app runs or after an
    /// update that reads them again, found none, and would show no box until it opened again.
    pub(super) fn look_again_for_boxes(
        &mut self,
        mut read: tokio::sync::watch::Receiver<BoxIndex>,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            while read.changed().await.is_ok() {
                let index = read.borrow_and_update().clone();
                let looked = this.update(cx, |this, cx| {
                    if !this.config.show_3d_boxes {
                        return;
                    }
                    let refreshed = index.phase == BoxPhase::Ready
                        && index.last_read != this.box_index.last_read;
                    this.box_index = index;
                    cx.notify();
                    if !refreshed {
                        return;
                    }
                    this.load_box_previews(cx);
                    let games: Vec<_> = this.boxes.keys().copied().collect();
                    for game_id in games {
                        this.load_boxes(game_id, cx);
                    }
                });
                if looked.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Looks for the boxes a game was sold in. Again each time its page opens: what is known of them
    /// is on this computer, and the first time the app runs it is still on its way.
    fn load_boxes(&mut self, game_id: i64, cx: &mut Context<Self>) {
        if !self.config.show_3d_boxes {
            return;
        }
        let Some(api) = self.api.clone() else { return };
        // Track even the first request in flight when the index is replaced.
        self.boxes.entry(game_id).or_default();
        let revision = self.box_revision;
        let novel = self.novel_of(game_id);
        let local = api.spawn(move |api| api.game_boxes(game_id, novel));
        // Index refreshes can revisit old pages. Only query GameTDB for the open one.
        let online = (self.page_game(self.route) == Some(game_id))
            .then(|| api.spawn(move |api| api.additional_boxes(game_id)));
        for (supplement, request) in [(false, Some(local)), (true, online)] {
            let Some(request) = request else { continue };
            cx.spawn(async move |this, cx| {
                let Ok(found) = flatten(request.await) else {
                    return;
                };
                this.update(cx, |this, cx| {
                    if this.box_revision != revision {
                        return;
                    }
                    let system = this.game(game_id).and_then(|g| g.data.platform.as_deref());
                    let combined = merge_boxes(this.boxes_of(game_id), found, supplement, system);
                    if this.boxes_of(game_id) != combined {
                        this.boxes.insert(game_id, combined);
                        cx.notify();
                    }
                })
                .ok();
            })
            .detach();
        }
    }

    /// Those found for a game, the best first.
    pub fn boxes_of(&self, game_id: i64) -> &[BoxArt] {
        self.boxes.get(&game_id).map_or(&[], Vec::as_slice)
    }

    /// The box of a game: the one the user chose, or the best of those found.
    pub fn box_of(&self, game_id: i64) -> Option<&BoxArt> {
        if !self.config.show_3d_boxes {
            return None;
        }
        // A legacy selection that required signed downloads is no longer usable.
        // Leave the saved game intact and fall back to its indexed editions.
        let chosen = self
            .game(game_id)?
            .data
            .box_art
            .as_ref()
            .filter(|art| !art.front.url.contains("/api2/mediaJeu.php?"));
        chosen
            .or_else(|| self.boxes_of(game_id).first())
            .or_else(|| self.box_previews.get(&game_id))
    }

    /// Reads what the developer of a Steam game announced, unless it was read a moment ago.
    fn load_news(&mut self, app_id: i64, cx: &mut Context<Self>) {
        let is_fresh = |(since, news): &(Instant, Loaded<_>)| match news {
            Loaded::Pending => true,
            Loaded::Ready(_) => since.elapsed() < NEWS_LIFETIME,
            Loaded::Failed(_) => false,
        };
        if self.news.get(&app_id).is_some_and(is_fresh) {
            return;
        }
        let Some(api) = self.api.clone() else { return };
        // What was shown stays until the new answer arrives.
        let shown = match self.news.remove(&app_id) {
            Some((_, news @ Loaded::Ready(_))) => news,
            _ => Loaded::Pending,
        };
        self.news.insert(app_id, (Instant::now(), shown));
        cx.notify();
        let request = api.spawn(move |api| api.steam_news(app_id));
        cx.spawn(async move |this, cx| {
            let result = flatten(request.await);
            this.update(cx, |this, cx| {
                let news = match result {
                    Ok(news) => Loaded::Ready(news),
                    Err(_) if matches!(this.news.get(&app_id), Some((_, Loaded::Ready(_)))) => {
                        return;
                    }
                    Err(error) => Loaded::Failed(error.to_string().into()),
                };
                this.news.insert(app_id, (Instant::now(), news));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The game whose page is open.
    pub fn page_subject(&self) -> Option<Subject> {
        self.page_game(self.route).map(Subject::Game)
    }

    /// The logo on the page open now: the one the user chose, or the one found for the game.
    pub fn page_logo(&self) -> Option<String> {
        let Subject::Game(id) = self.page_subject()? else {
            return None;
        };
        let data = &self.game(id)?.data;
        let (title, app, chosen) = (&data.title, self.steam_app_of(id), &data.logo_url);
        (chosen.clone()).or_else(|| self.art_found(title, app).logo_url)
    }

    /// What was found for a game the user chose nothing for, as far as it has been looked for.
    pub fn art_found(&self, title: &str, app: Option<i64>) -> PageArt {
        match self.page_art.get(&(title.to_owned(), app)) {
            Some(Loaded::Ready(art)) => art.clone(),
            _ => PageArt::default(),
        }
    }

    /// Lets the user place the logo on the page open now.
    pub fn place_logo(place: LogoPlace, cx: &mut App) {
        Self::global(cx).update(cx, |state, cx| {
            state.placing_logo = state.page_subject().map(|subject| (subject, place));
            cx.notify();
        });
    }

    pub fn stop_placing_logo(cx: &mut App) {
        Self::global(cx).update(cx, |state, cx| {
            state.placing_logo = None;
            cx.notify();
        });
    }

    /// The Steam app of a catalogue game: its own, or that of a Steam game linked to it.
    pub fn steam_app_of(&self, game_id: i64) -> Option<i64> {
        self.game(game_id)?.data.steam_app_id.or_else(|| {
            self.platform_games_of(game_id)
                .filter(|game| game.platform == Platform::Steam)
                .find_map(|game| game.external_id.parse().ok())
        })
    }

    /// Reads which Steam friends own an app. Once per run unless it failed, and only with Steam
    /// connected.
    pub fn load_owners(&mut self, app_id: i64, cx: &mut Context<Self>) {
        if !self.integrations.steam
            || matches!(
                self.owners.get(&app_id),
                Some(Loaded::Pending | Loaded::Ready(_))
            )
        {
            return;
        }
        let Some(api) = self.api.clone() else { return };
        self.owners.insert(app_id, Loaded::Pending);
        cx.notify();
        let request = api.spawn(move |api| api.friends_owning(app_id));
        cx.spawn(async move |this, cx| {
            let result = flatten(request.await);
            this.update(cx, |this, cx| {
                let entry = match result {
                    Ok(found) => Loaded::Ready(found),
                    Err(error) => Loaded::Failed(error.to_string().into()),
                };
                this.owners.insert(app_id, entry);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Reads the achievements of a game from its accounts. Once per run unless `again`,
    /// and only for a game linked to an account that has them.
    pub fn load_achievements(&mut self, subject: Subject, again: bool, cx: &mut Context<Self>) {
        // An account no longer connected would only answer that it is not.
        let is_read = |platform| match platform {
            Platform::Steam => self.integrations.steam,
            Platform::Playstation => self.integrations.playstation,
            Platform::Vndb => false,
        };
        let has_source = match &subject {
            Subject::Game(id) => self
                .platform_games_of(*id)
                .any(|game| game.list != AccountList::Wishlist && is_read(game.platform)),
            Subject::Account(platform, _) => is_read(*platform),
        };
        let known = self.achievements.get(&subject);
        if !has_source
            || matches!(known, Some(Achievements::Pending))
            || (!again && known.is_some())
        {
            return;
        }
        let Some(api) = self.api.clone() else { return };
        self.achievements
            .insert(subject.clone(), Achievements::Pending);
        cx.notify();
        let asked = subject.clone();
        let request = api.spawn(move |api| api.achievements(asked));
        cx.spawn(async move |this, cx| {
            let result = flatten(request.await);
            this.update(cx, |this, cx| {
                let entry = match result {
                    Ok(report) => Achievements::Ready(report),
                    Err(error) => Achievements::Failed(error.to_string().into()),
                };
                this.achievements.insert(subject, entry);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Reads the screenshots and the description of a game. Once per run, unless it failed.
    pub fn load_presentation(&mut self, subject: Subject, cx: &mut Context<Self>) {
        if let Some(Presentation::Pending | Presentation::Ready(_)) =
            self.presentations.get(&subject)
        {
            return;
        }
        let Some(api) = self.api.clone() else { return };
        self.presentations
            .insert(subject.clone(), Presentation::Pending);
        cx.notify();
        let asked = subject.clone();
        let request = api.spawn(move |api| api.showcase(asked));
        cx.spawn(async move |this, cx| {
            let result = flatten(request.await);
            this.update(cx, |this, cx| {
                let entry = match result {
                    Ok(showcase) => Presentation::Ready(Box::new(showcase)),
                    Err(error) => Presentation::Failed(error.to_string().into()),
                };
                this.presentations.insert(subject, entry);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Forgets the presentations of games that now point to another page of a store.
    pub(super) fn forget_old_presentations(&mut self, before: &Library, cx: &mut Context<Self>) {
        // Edits to notes, playthroughs or shelves leave the box lookup intact.
        let mut changed = before.games.len() != self.library.games.len();
        for old in &before.games {
            let same = self.game(old.id).is_some_and(|new| {
                let (a, b) = (&old.data, &new.data);
                a.title == b.title
                    && a.platform == b.platform
                    && a.release_date == b.release_date
                    && a.vndb_id == b.vndb_id
                    && a.box_art.is_some() == b.box_art.is_some()
            });
            if !same {
                changed = true;
                self.boxes.remove(&old.id);
                self.box_previews.remove(&old.id);
            }
        }
        if changed {
            self.load_box_previews(cx);
        }
        let pages = |library: &Library, id: i64| {
            let game = library.games.iter().find(|game| game.id == id)?;
            let data = &game.data;
            Some((data.steam_app_id, data.igdb_id, data.vndb_id.clone()))
        };
        let library = &self.library;
        self.presentations.retain(|subject, _| match subject {
            Subject::Game(id) => pages(before, *id) == pages(library, *id),
            Subject::Account(..) => true,
        });
        // A game of an account the user just added to the diary has its page now.
        if let Some(id) = self.page_game(self.route) {
            self.load_game_page(id, cx);
        }
    }

    /// Looks for a translation of a text made before, which costs nothing.
    pub fn look_up_translation(&mut self, text: &str, cx: &mut Context<Self>) {
        let text = text.trim();
        if self.integrations.deepl && !self.translations.contains_key(text) {
            self.request_translation(text.to_owned(), true, cx);
        }
    }

    /// Puts a text into Portuguese, through the translator only if it never was.
    pub fn translate(&mut self, text: &str, cx: &mut Context<Self>) {
        let text = text.trim().to_owned();
        if !matches!(
            self.translations.get(&text),
            Some(Translated::Ready(_) | Translated::Pending)
        ) {
            self.request_translation(text, false, cx);
        }
    }

    fn request_translation(&mut self, text: String, cached_only: bool, cx: &mut Context<Self>) {
        let Some(api) = self.api.clone() else { return };
        let entry = if cached_only {
            Translated::Checking
        } else {
            Translated::Pending
        };
        self.translations.insert(text.clone(), entry);
        cx.notify();
        let request = TranslationRequest {
            text: text.clone(),
            cached_only,
        };
        let request = api.spawn(move |api| api.translate(request));
        cx.spawn(async move |this, cx| {
            let result = flatten(request.await);
            this.update(cx, |this, cx| {
                // A user request can finish before the earlier cache lookup.
                if cached_only
                    && !matches!(this.translations.get(&text), Some(Translated::Checking))
                {
                    return;
                }
                let entry = match result {
                    Ok(Some(found)) => Translated::Ready(found.text),
                    Ok(None) => Translated::Untranslated,
                    // Only a look in the cache failed: the user can still ask.
                    Err(_) if cached_only => Translated::Untranslated,
                    Err(error) => Translated::Failed(error.to_string().into()),
                };
                this.translations.insert(text, entry);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Asks the server for the time to beat of a game. Unless `again`, only once per run and
    /// only for a game without one, so that opening a page does not cost a lookup every time.
    pub fn look_up_time_to_beat(&mut self, id: i64, again: bool, cx: &mut Context<Self>) {
        let asked = self.time_lookups.get(&id);
        let known = self
            .game(id)
            .is_some_and(|game| game.time_to_beat.is_some());
        if asked == Some(&Lookup::Pending) || (!again && (asked.is_some() || known)) {
            return;
        }
        let Some(api) = self.api.clone() else { return };
        self.time_lookups.insert(id, Lookup::Pending);
        cx.notify();
        let request = api.spawn(move |api| async move { api.find_time_to_beat(id).await });
        cx.spawn(async move |this, cx| {
            let result = flatten(request.await);
            this.update(cx, |this, cx| {
                let outcome = match result {
                    Ok(found) => {
                        if let Some(game) = this.library.games.iter_mut().find(|g| g.id == id) {
                            game.time_to_beat = found.time_to_beat;
                            this.revision += 1;
                        }
                        Lookup::Done
                    }
                    Err(error) => Lookup::Failed(error.to_string().into()),
                };
                this.time_lookups.insert(id, outcome);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

#[cfg(test)]
mod box_tests {
    use super::*;
    use uroboros_shared::BoxImage;

    fn edition(url: &str, system: &str) -> BoxArt {
        BoxArt {
            front: BoxImage {
                url: url.to_owned(),
                explicit: false,
            },
            system: Some(system.to_owned()),
            region: None,
            back: None,
            spine: None,
            disc: None,
            cart_front: None,
            cart_back: None,
        }
    }

    #[test]
    fn box_order_is_independent_of_network_timing_and_index_refreshes() {
        let local = edition("https://images.launchbox-app.com/one.jpg", "GC");
        let other = edition("https://images.launchbox-app.com/two.jpg", "WII");
        let online = edition("https://art.gametdb.com/wii/cover/US/GMSE01.png", "GC");
        let index = vec![local.clone(), other.clone()];
        let extra = vec![online.clone()];
        let expected = vec![local, online, other];
        let system = Some("GC");
        let merged = merge_boxes(&index, extra.clone(), true, system);
        assert_eq!(merged, expected);
        assert_eq!(merge_boxes(&extra, index.clone(), false, system), expected);
        assert_eq!(merge_boxes(&merged, index, false, system), expected);
        assert_eq!(merge_boxes(&merged, extra, true, system), expected);
    }
}
