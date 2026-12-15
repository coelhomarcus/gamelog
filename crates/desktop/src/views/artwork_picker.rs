//! Dialog to choose a cover, a banner, a logo or an icon from the sources that offer them. Which is
//! decided before it opens: by the row of "Personalização", or by the shortcut it is for.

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
    theme::{self, TypeScale as _, color},
    widgets::{Soft as _, choice, choices, dialog_body_height, dialog_title, empty_state, whole},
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
    pub fn open(
        game_id: i64,
        game: GameInput,
        kind: ArtworkKind,
        window: &mut Window,
        cx: &mut App,
    ) {
        Self::open_with(Target::Game(game_id), game, kind, window, cx);
    }

    pub fn open_account(
        account: PlatformGame,
        kind: ArtworkKind,
        window: &mut Window,
        cx: &mut App,
    ) {
        let game = GameInput {
            title: account.name.clone(),
            steam_app_id: (account.platform == Platform::Steam)
                .then(|| account.external_id.parse().ok())
                .flatten(),
            ..GameInput::default()
        };
        Self::open_with(Target::Account(Box::new(account)), game, kind, window, cx);
    }

    /// The icons of SteamGridDB, for the shortcut of a game: the one chosen goes to `on_icon`.
    pub fn open_icons(
        game: GameInput,
        on_icon: impl Fn(String, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        Self::open_with(
            Target::Icon(Rc::new(on_icon)),
            game,
            ArtworkKind::Icon,
            window,
            cx,
        );
    }

    fn open_with(
        target: Target,
        game: GameInput,
        kind: ArtworkKind,
        window: &mut Window,
        cx: &mut App,
    ) {
        let title = text_input(&game.title, "Nome do jogo", window, cx);
        let status = AppState::get(cx).integrations;
        let picker = cx.new(|cx| {
            let mut picker = Self {
                target,
                game,
                // Only SteamGridDB has the others: RAWG has only wide art.
                source: if status.rawg && !status.steamgriddb && kind == ArtworkKind::Hero {
                    ArtworkSource::Rawg
                } else {
                    ArtworkSource::Steamgriddb
                },
                kind,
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
                .title(dialog_title(
                    match kind {
                        ArtworkKind::Cover => "Escolher capa",
                        ArtworkKind::Hero => "Escolher fundo",
                        ArtworkKind::Logo => "Escolher logotipo",
                        ArtworkKind::Icon => "Escolher ícone",
                    },
                    None,
                ))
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

    fn choose(&self, artwork: &Artwork, window: &mut Window, cx: &mut App) {
        let url = artwork.url.clone();
        window.close_dialog(cx);
        match &self.target {
            // Kept on this computer with the shortcut, not with the game.
            Target::Icon(on_icon) => on_icon.clone()(url, window, cx),
            Target::Game(id) => {
                let (id, mut game) = (*id, self.game.clone());
                match self.kind {
                    ArtworkKind::Hero => game.hero_url = Some(url),
                    ArtworkKind::Logo => game.logo_url = Some(url),
                    ArtworkKind::Cover | ArtworkKind::Icon => {
                        game.cover_url = Some(url);
                        game.cover_explicit = artwork.explicit;
                    }
                }
                change(window, cx, CHANGED, move |api| async move {
                    api.update_game(id, game).await
                });
            }
            Target::Account(account) => {
                let mut chosen = account.artwork.clone();
                match self.kind {
                    ArtworkKind::Hero => chosen.hero_url = Some(url),
                    ArtworkKind::Logo => chosen.logo_url = Some(url),
                    ArtworkKind::Cover | ArtworkKind::Icon => {
                        chosen.cover_url = Some(url);
                        chosen.cover_explicit = artwork.explicit;
                    }
                }
                give(account, chosen, window, cx);
            }
        }
    }

    fn options(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let sources = [ArtworkSource::Steamgriddb, ArtworkSource::Rawg];
        h_flex()
            .flex_none()
            .gap_3()
            .child(
                div()
                    .text_step(theme::CAPTION)
                    .text_color(color(theme::MUTED))
                    .child("Imagens do"),
            )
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
                    .soft()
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
            ArtworkKind::Logo => (3., 0.5),
            ArtworkKind::Icon => (8., 1.),
        };
        let room = theme::DIALOG_LG - theme::DIALOG_FRAME - theme::SCROLL_GUTTER;
        let width = ((room - GAP * (columns - 1.)) / columns).floor();
        let height = (width * ratio).floor();
        // Logos come in every shape, and most are white: whole, over the darkest of the theme.
        let is_logo = self.kind == ArtworkKind::Logo;
        let tiles: Vec<_> = images
            .into_iter()
            .enumerate()
            .map(|(index, artwork)| {
                let image = images::load(&artwork.thumb_url, ImageSize::Cover, cx);
                div()
                    .id(("artwork", index))
                    .relative()
                    .w(width)
                    .h(height)
                    .rounded(theme::RADIUS)
                    .overflow_hidden()
                    .bg(color(if is_logo {
                        theme::BACKGROUND
                    } else {
                        theme::RAISED
                    }))
                    .cursor_pointer()
                    .hover(|this| this.opacity(0.8))
                    .children(image.map(|image| {
                        match is_logo {
                            true => whole(image, px(16.)).into_any_element(),
                            false => img(image)
                                .absolute()
                                .inset_0()
                                .size_full()
                                .rounded(theme::RADIUS)
                                .object_fit(ObjectFit::Cover)
                                .into_any_element(),
                        }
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
            .pr(theme::SCROLL_GUTTER)
            .child(h_flex().flex_none().flex_wrap().gap(GAP).children(tiles))
            .into_any_element()
    }
}

impl Render for ArtworkPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Covers and icons come from one source: only banners have two.
        let options = (self.kind == ArtworkKind::Hero).then(|| self.options(cx));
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

fn source_name(source: ArtworkSource) -> &'static str {
    match source {
        ArtworkSource::Steamgriddb => "SteamGridDB",
        ArtworkSource::Rawg => "RAWG",
    }
}
