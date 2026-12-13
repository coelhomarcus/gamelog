//! Dialog to choose a cover or a banner from the sources that offer them.

use gamelog_shared::{Artwork, ArtworkGame, ArtworkKind, ArtworkSource, GameInput};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon, WindowExt as _,
    button::Button,
    h_flex,
    input::{Input, InputEvent, InputState},
    scroll::ScrollableElement as _,
    spinner::Spinner,
    v_flex,
};
use gpui_kit::{prelude::*, *};

use super::game_form::text_input;
use crate::{
    api::{ApiError, ApiResult},
    images::{self, ImageSize},
    state::{AppState, change, flatten},
    theme::{self, color},
    widgets::{chip, empty_state},
};

pub struct ArtworkPicker {
    game_id: i64,
    game: GameInput,
    source: ArtworkSource,
    kind: ArtworkKind,
    title: Entity<InputState>,
    /// Set once the user searches. Until then the Steam app id, when there is one, is a safer
    /// way to find the game than its title.
    searched: bool,
    /// Games of the source with that title.
    matches: Vec<ArtworkGame>,
    /// Which of them the images are of.
    selected: Option<i64>,
    /// `None` while loading.
    images: Option<ApiResult<Vec<Artwork>>>,
    request: Option<Task<()>>,
    _typing: Subscription,
}

impl ArtworkPicker {
    pub fn open(game_id: i64, game: GameInput, window: &mut Window, cx: &mut App) {
        let title = text_input(&game.title, "Nome do jogo", window, cx);
        let status = AppState::get(cx).integrations;
        let picker = cx.new(|cx| {
            let mut picker = Self {
                game_id,
                game,
                source: if status.iidb && !status.steamgriddb {
                    ArtworkSource::Iidb
                } else {
                    ArtworkSource::Steamgriddb
                },
                kind: ArtworkKind::Cover,
                _typing: cx.subscribe(&title, |this: &mut Self, _, event, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.search(cx);
                    }
                }),
                title,
                searched: false,
                matches: vec![],
                selected: None,
                images: None,
                request: None,
            };
            picker.find_game(cx);
            picker
        });
        window.open_dialog(cx, move |dialog, _, _| {
            dialog
                .title("Trocar imagens")
                .w(px(820.))
                .centered()
                // Enter searches, so it must not close the dialog as it does by default.
                .on_ok(|_, _, _| false)
                .child(picker.clone())
        });
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        if self.title.read(cx).value().trim().is_empty() {
            return;
        }
        self.searched = true;
        self.find_game(cx);
    }

    /// Finds the game at the source, then its images.
    fn find_game(&mut self, cx: &mut Context<Self>) {
        self.matches.clear();
        self.selected = None;
        let knows_steam = self.source == ArtworkSource::Steamgriddb;
        if !self.searched && knows_steam && self.game.steam_app_id.is_some() {
            return self.fetch_images(cx);
        }
        let Some(api) = AppState::get(cx).api() else {
            return;
        };
        let source = self.source;
        let title = match self.searched {
            true => self.title.read(cx).value().trim().to_owned(),
            false => self.game.title.clone(),
        };
        let request = api.spawn(move |api| api.artwork_games(source, title));
        self.images = None;
        self.request = Some(cx.spawn(async move |this, cx| {
            let found = flatten(request.await);
            this.update(cx, |this, cx| match found {
                Ok(games) => {
                    this.selected = games.first().map(|game| game.id);
                    this.matches = games;
                    match this.selected {
                        Some(_) => this.fetch_images(cx),
                        None => this.show(Ok(vec![]), cx),
                    }
                }
                Err(error) => this.show(Err(error), cx),
            })
            .ok();
        }));
        cx.notify();
    }

    fn fetch_images(&mut self, cx: &mut Context<Self>) {
        let Some(api) = AppState::get(cx).api() else {
            return;
        };
        let (source, kind, selected) = (self.source, self.kind, self.selected);
        let (title, app_id) = (self.game.title.clone(), self.game.steam_app_id);
        let request = api.spawn(move |api| api.artwork(source, kind, selected, title, app_id));
        self.images = None;
        self.request = Some(cx.spawn(async move |this, cx| {
            let images = flatten(request.await);
            this.update(cx, |this, cx| this.show(images, cx)).ok();
        }));
        cx.notify();
    }

    fn show(&mut self, images: ApiResult<Vec<Artwork>>, cx: &mut Context<Self>) {
        self.images = Some(images);
        cx.notify();
    }

    fn set_source(&mut self, source: ArtworkSource, cx: &mut Context<Self>) {
        if self.source != source {
            self.source = source;
            self.find_game(cx);
        }
    }

    fn set_kind(&mut self, kind: ArtworkKind, cx: &mut Context<Self>) {
        if self.kind == kind {
            return;
        }
        self.kind = kind;
        // The game may still be on its way, or may not have been found.
        if self.selected.is_some() {
            self.fetch_images(cx);
        } else {
            self.find_game(cx);
        }
    }

    fn choose(&self, artwork: &Artwork, window: &mut Window, cx: &mut App) {
        let mut game = self.game.clone();
        match self.kind {
            ArtworkKind::Cover => {
                game.cover_url = Some(artwork.url.clone());
                game.cover_explicit = artwork.explicit;
            }
            ArtworkKind::Hero => game.hero_url = Some(artwork.url.clone()),
        }
        let id = self.game_id;
        window.close_dialog(cx);
        change(window, cx, "Imagem trocada", move |api| async move {
            api.update_game(id, game).await
        });
    }

    fn options(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let kinds = [
            (ArtworkKind::Cover, "cover", "Capas"),
            (ArtworkKind::Hero, "hero", "Banners"),
        ];
        let sources = [ArtworkSource::Steamgriddb, ArtworkSource::Iidb];
        h_flex()
            .flex_none()
            .justify_between()
            .child(
                h_flex()
                    .gap_2()
                    .children(kinds.into_iter().map(|(kind, id, label)| {
                        chip(id, label, self.kind == kind)
                            .on_click(cx.listener(move |this, _, _, cx| this.set_kind(kind, cx)))
                    })),
            )
            .child(h_flex().gap_2().children(sources.into_iter().map(|source| {
                chip(
                    source_name(source),
                    source_name(source),
                    self.source == source,
                )
                .on_click(cx.listener(move |this, _, _, cx| this.set_source(source, cx)))
            })))
    }

    fn search_field(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        h_flex()
            .flex_none()
            .gap_2()
            .child(
                div().flex_1().child(
                    Input::new(&self.title).prefix(
                        Icon::new(IconName::Search)
                            .size_4()
                            .text_color(color(theme::MUTED)),
                    ),
                ),
            )
            .child(
                Button::new("search")
                    .label("Buscar")
                    .on_click(cx.listener(|this, _, _, cx| this.search(cx))),
            )
    }

    /// The games found, to correct the choice when the first one is not the right one.
    fn games(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        if self.matches.is_empty() {
            return None;
        }
        let games: Vec<_> = self
            .matches
            .iter()
            .map(|game| {
                let id = game.id;
                let label = match game.year {
                    Some(year) => format!("{} ({year})", game.name),
                    None => game.name.clone(),
                };
                chip(("game", id as u64), label, self.selected == Some(id)).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.selected = Some(id);
                        this.fetch_images(cx);
                    },
                ))
            })
            .collect();
        Some(
            div()
                .id("games")
                .flex_none()
                .max_h(px(104.))
                .overflow_y_scroll()
                .child(h_flex().flex_wrap().gap_2().children(games)),
        )
    }

    fn gallery(&self, cx: &mut Context<Self>) -> AnyElement {
        let source = source_name(self.source);
        let images = match &self.images {
            None => {
                return h_flex()
                    .flex_1()
                    .justify_center()
                    .child(Spinner::new())
                    .into_any_element();
            }
            Some(Err(ApiError::NotConfigured(_))) => {
                let variable = match self.source {
                    ArtworkSource::Steamgriddb => "STEAMGRIDDB_API_KEY",
                    ArtworkSource::Iidb => "IIDB_API_KEY",
                };
                return empty_state(
                    IconName::KeyRound,
                    format!("Falta a chave do {source}"),
                    format!(
                        "Adicione {variable} no servidor. O passo a passo está em Configurações."
                    ),
                )
                .into_any_element();
            }
            Some(Err(error)) => {
                return empty_state(
                    IconName::TriangleAlert,
                    "Não foi possível buscar imagens",
                    error.to_string(),
                )
                .into_any_element();
            }
            Some(Ok(images)) => images,
        };
        let show_explicit = AppState::get(cx).config.show_explicit_covers;
        let images: Vec<Artwork> = images
            .iter()
            .filter(|image| show_explicit || !image.explicit)
            .cloned()
            .collect();
        if images.is_empty() {
            return empty_state(
                IconName::ImageOff,
                "Nenhuma imagem",
                format!(
                    "O {source} não tem imagens para esse jogo. Busque por outro nome, como o título em inglês, ou troque a fonte."
                ),
            )
            .into_any_element();
        }
        let (width, height) = match self.kind {
            ArtworkKind::Cover => (px(136.), px(204.)),
            ArtworkKind::Hero => (px(370.), px(120.)),
        };
        let tiles: Vec<_> = images
            .into_iter()
            .enumerate()
            .map(|(index, artwork)| {
                let image = images::load(&artwork.thumb_url, ImageSize::Cover, cx);
                div()
                    .id(("artwork", index))
                    .w(width)
                    .h(height)
                    .rounded(px(8.))
                    .overflow_hidden()
                    .bg(color(theme::RAISED))
                    .cursor_pointer()
                    .hover(|this| this.opacity(0.8))
                    .children(image.map(|image| {
                        img(image)
                            .size_full()
                            .rounded(px(8.))
                            .object_fit(ObjectFit::Cover)
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.choose(&artwork, window, cx);
                    }))
            })
            .collect();
        v_flex()
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .child(h_flex().flex_none().flex_wrap().gap_3().children(tiles))
            .into_any_element()
    }
}

impl Render for ArtworkPicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .h(px(580.))
            .pt_2()
            .gap_4()
            .child(self.options(cx))
            .child(self.search_field(cx))
            .children(self.games(cx))
            .child(self.gallery(cx))
    }
}

fn source_name(source: ArtworkSource) -> &'static str {
    match source {
        ArtworkSource::Steamgriddb => "SteamGridDB",
        ArtworkSource::Iidb => "iiDB",
    }
}
