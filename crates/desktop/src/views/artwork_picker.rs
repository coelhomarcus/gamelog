//! Dialog to choose a cover or a banner from the sources that offer them.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon, IndexPath, WindowExt as _,
    button::Button,
    h_flex,
    input::{Input, InputEvent, InputState},
    scroll::ScrollableElement as _,
    searchable_list::{SearchableListItem, SearchableVec},
    select::{Select, SelectEvent, SelectState},
    spinner::Spinner,
    v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{
    AccountArtwork, Artwork, ArtworkGame, ArtworkKind, ArtworkSource, ChosenArtwork, GameInput,
    Platform, PlatformGame,
};

use super::game_form::text_input;
use crate::{
    api::{ApiError, ApiResult},
    images::{self, ImageSize},
    state::{AppState, change, flatten},
    theme::{self, color},
    widgets::{choice, choices, dialog_body_height, empty_state},
};

type GameSelect = SelectState<SearchableVec<GameOption>>;

/// A game of the source, told from others of the same name by its year.
#[derive(Clone)]
struct GameOption {
    id: i64,
    label: SharedString,
}

impl From<ArtworkGame> for GameOption {
    fn from(game: ArtworkGame) -> Self {
        let label = match game.year {
            Some(year) => format!("{} ({year})", game.name),
            None => game.name,
        };
        Self {
            id: game.id,
            label: label.into(),
        }
    }
}

impl SearchableListItem for GameOption {
    type Value = i64;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &i64 {
        &self.id
    }
}

/// Whose images they are, and so where the one chosen is kept.
#[derive(Clone)]
enum Target {
    Game(i64),
    /// A game of the library that is not in the catalogue.
    Account(Box<PlatformGame>),
    /// The shortcut of a game: what is done with the address of the icon chosen.
    Icon(OnIcon),
}

pub struct ArtworkPicker {
    target: Target,
    game: GameInput,
    source: ArtworkSource,
    kind: ArtworkKind,
    title: Entity<InputState>,
    /// Set once the user searches. Until then the Steam app id, when there is one, is a safer
    /// way to find the game than its title.
    searched: bool,
    /// The games of the source with that title, to correct the choice when the first one is not
    /// the right one. `None` when there are none to choose from.
    games: Option<Entity<GameSelect>>,
    /// Which of them the images are of.
    selected: Option<i64>,
    /// `None` while loading.
    images: Option<ApiResult<Vec<Artwork>>>,
    request: Option<Task<()>>,
    _typing: Subscription,
}

type OnIcon = Rc<dyn Fn(String, &mut Window, &mut App)>;

const CHANGED: &str = "Imagem trocada";

fn give(game: &PlatformGame, artwork: ChosenArtwork, window: &mut Window, cx: &mut App) {
    let request = AccountArtwork {
        platform: game.platform,
        external_id: game.external_id.clone(),
        artwork,
    };
    change(window, cx, CHANGED, move |api| async move {
        api.set_account_artwork(request).await
    });
}

impl ArtworkPicker {
    pub fn open(game_id: i64, game: GameInput, window: &mut Window, cx: &mut App) {
        Self::open_with(Target::Game(game_id), game, window, cx);
    }

    pub fn open_account(account: PlatformGame, window: &mut Window, cx: &mut App) {
        let game = GameInput {
            title: account.name.clone(),
            steam_app_id: (account.platform == Platform::Steam)
                .then(|| account.external_id.parse().ok())
                .flatten(),
            ..GameInput::default()
        };
        Self::open_with(Target::Account(Box::new(account)), game, window, cx);
    }

    /// The icons of SteamGridDB, for the shortcut of a game: the one chosen goes to `on_icon`.
    pub fn open_icons(
        game: GameInput,
        on_icon: impl Fn(String, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        Self::open_with(Target::Icon(Rc::new(on_icon)), game, window, cx);
    }

    fn open_with(target: Target, game: GameInput, window: &mut Window, cx: &mut App) {
        let for_icon = matches!(target, Target::Icon(_));
        let title = text_input(&game.title, "Nome do jogo", window, cx);
        let status = AppState::get(cx).integrations;
        let picker = cx.new(|cx| {
            let mut picker = Self {
                target,
                game,
                // Only SteamGridDB has icons.
                source: if status.iidb && !status.steamgriddb && !for_icon {
                    ArtworkSource::Iidb
                } else {
                    ArtworkSource::Steamgriddb
                },
                kind: if for_icon {
                    ArtworkKind::Icon
                } else {
                    ArtworkKind::Cover
                },
                _typing: cx.subscribe_in(
                    &title,
                    window,
                    |this: &mut Self, _, event, window, cx| {
                        if matches!(event, InputEvent::PressEnter { .. }) {
                            this.search(window, cx);
                        }
                    },
                ),
                title,
                searched: false,
                games: None,
                selected: None,
                images: None,
                request: None,
            };
            picker.find_game(window, cx);
            picker
        });
        crate::widgets::open_dialog(window, cx, move |dialog, _, _| {
            dialog
                .title(if for_icon {
                    "Escolher ícone"
                } else {
                    "Trocar imagens"
                })
                .w(theme::DIALOG_LG)
                .centered()
                // Enter searches, so it must not close the dialog as it does by default.
                .on_ok(|_, _, _| false)
                .child(picker.clone())
        });
    }

    fn search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.title.read(cx).value().trim().is_empty() {
            return;
        }
        self.searched = true;
        self.find_game(window, cx);
    }

    /// Finds the game at the source, then its images.
    fn find_game(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.games = None;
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
        self.request = Some(cx.spawn_in(window, async move |this, cx| {
            let found = flatten(request.await);
            this.update_in(cx, |this, window, cx| match found {
                Ok(games) if games.is_empty() => this.show(Ok(vec![]), cx),
                Ok(games) => this.offer(games, window, cx),
                Err(error) => this.show(Err(error), cx),
            })
            .ok();
        }));
        cx.notify();
    }

    /// Shows the images of the first game and lets the user choose another.
    fn offer(&mut self, games: Vec<ArtworkGame>, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = games.first().map(|game| game.id);
        let options: Vec<GameOption> = games.into_iter().map(GameOption::from).collect();
        let select = cx.new(|cx| {
            let first = Some(IndexPath::default());
            SelectState::new(SearchableVec::new(options), first, window, cx)
        });
        cx.subscribe(&select, |this, _, event, cx| {
            let SelectEvent::Confirm(id) = event;
            if this.selected != *id {
                this.selected = *id;
                this.fetch_images(cx);
            }
        })
        .detach();
        self.games = Some(select);
        self.fetch_images(cx);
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

    fn set_source(&mut self, source: ArtworkSource, window: &mut Window, cx: &mut Context<Self>) {
        if self.source != source {
            self.source = source;
            self.find_game(window, cx);
        }
    }

    fn set_kind(&mut self, kind: ArtworkKind, window: &mut Window, cx: &mut Context<Self>) {
        if self.kind == kind {
            return;
        }
        self.kind = kind;
        // The game may still be on its way, or may not have been found.
        if self.selected.is_some() {
            self.fetch_images(cx);
        } else {
            self.find_game(window, cx);
        }
    }

    fn choose(&self, artwork: &Artwork, window: &mut Window, cx: &mut App) {
        let url = artwork.url.clone();
        window.close_dialog(cx);
        match &self.target {
            // Kept on this computer with the shortcut, not with the game.
            Target::Icon(on_icon) => on_icon.clone()(url, window, cx),
            Target::Game(id) => {
                let (id, mut game) = (*id, self.game.clone());
                if self.kind == ArtworkKind::Hero {
                    game.hero_url = Some(url);
                } else {
                    game.cover_url = Some(url);
                    game.cover_explicit = artwork.explicit;
                }
                change(window, cx, CHANGED, move |api| async move {
                    api.update_game(id, game).await
                });
            }
            Target::Account(account) => {
                let mut chosen = account.artwork.clone();
                if self.kind == ArtworkKind::Hero {
                    chosen.hero_url = Some(url);
                } else {
                    chosen.cover_url = Some(url);
                    chosen.cover_explicit = artwork.explicit;
                }
                give(account, chosen, window, cx);
            }
        }
    }

    /// Back to the image of the store, where the user chose another.
    fn reset(&self) -> Option<Button> {
        let Target::Account(account) = &self.target else {
            return None;
        };
        let mut left = account.artwork.clone();
        if self.kind == ArtworkKind::Hero {
            left.hero_url.take()?;
        } else {
            left.cover_url.take()?;
            left.cover_explicit = false;
        }
        let account = account.clone();
        Some(
            Button::new("reset")
                .icon(IconName::Undo2)
                .label("Usar a da loja")
                .on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    give(&account, left.clone(), window, cx);
                }),
        )
    }

    fn options(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let kinds = [
            (ArtworkKind::Cover, "cover", "Capas"),
            (ArtworkKind::Hero, "hero", "Banners"),
        ];
        let sources = [ArtworkSource::Steamgriddb, ArtworkSource::Iidb];
        h_flex()
            .flex_none()
            .gap_3()
            .child(choices(kinds.into_iter().map(|(kind, id, label)| {
                choice(id, label, self.kind == kind).on_click(
                    cx.listener(move |this, _, window, cx| this.set_kind(kind, window, cx)),
                )
            })))
            .children(self.reset())
            .child(div().flex_1())
            .child(choices(sources.into_iter().map(|source| {
                choice(
                    source_name(source),
                    source_name(source),
                    self.source == source,
                )
                .on_click(
                    cx.listener(move |this, _, window, cx| this.set_source(source, window, cx)),
                )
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
                    .on_click(cx.listener(|this, _, window, cx| this.search(window, cx))),
            )
    }

    fn game_field(&self) -> Option<impl IntoElement + use<>> {
        let games = self.games.as_ref()?;
        // The select fills the height it is given, which here would be that of the gallery.
        Some(
            div()
                .flex_none()
                .child(Select::new(games).title_prefix("Imagens de ")),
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
                return empty_state(
                    IconName::KeyRound,
                    format!("Falta a chave do {source}"),
                    format!(
                        "Coloque a chave do {source} em Configurações > Integrações, onde está o \
                         passo a passo."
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
        // Columns and proportions of each kind; the width follows from the dialog, so a row fills it.
        let (columns, ratio) = match self.kind {
            ArtworkKind::Cover => (5., 1.5),
            ArtworkKind::Hero => (2., 120. / 370.),
            ArtworkKind::Icon => (8., 1.),
        };
        let room = theme::DIALOG_LG - theme::DIALOG_FRAME - SCROLLBAR_ROOM;
        let width = ((room - GAP * (columns - 1.)) / columns).floor();
        let height = (width * ratio).floor();
        let tiles: Vec<_> = images
            .into_iter()
            .enumerate()
            .map(|(index, artwork)| {
                let image = images::load(&artwork.thumb_url, ImageSize::Cover, cx);
                div()
                    .id(("artwork", index))
                    .w(width)
                    .h(height)
                    .rounded(theme::RADIUS)
                    .overflow_hidden()
                    .bg(color(theme::RAISED))
                    .cursor_pointer()
                    .hover(|this| this.opacity(0.8))
                    .children(image.map(|image| {
                        img(image)
                            .size_full()
                            .rounded(theme::RADIUS)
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
            .child(h_flex().flex_none().flex_wrap().gap(GAP).children(tiles))
            .into_any_element()
    }
}

impl Render for ArtworkPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Icons come from one source, and are of one kind.
        let options = (!matches!(self.target, Target::Icon(_))).then(|| self.options(cx));
        v_flex()
            .h(dialog_body_height(px(580.), false, window))
            .pt_2()
            .gap_4()
            .children(options)
            .child(self.search_field(cx))
            .children(self.game_field())
            .child(self.gallery(cx))
    }
}

const GAP: Pixels = px(12.);
/// Kept free on the right, where the scrollbar of the gallery shows.
const SCROLLBAR_ROOM: Pixels = px(8.);

fn source_name(source: ArtworkSource) -> &'static str {
    match source {
        ArtworkSource::Steamgriddb => "SteamGridDB",
        ArtworkSource::Iidb => "iiDB",
    }
}
