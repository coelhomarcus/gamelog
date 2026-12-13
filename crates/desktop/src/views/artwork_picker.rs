//! Dialog to choose a cover or a banner from SteamGridDB.

use gamelog_shared::{Artwork, ArtworkKind, GameInput};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    WindowExt as _, h_flex, scroll::ScrollableElement as _, spinner::Spinner, v_flex,
};
use gpui_kit::{prelude::*, *};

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
    kind: ArtworkKind,
    /// `None` while loading.
    images: Option<ApiResult<Vec<Artwork>>>,
    request: Option<Task<()>>,
}

impl ArtworkPicker {
    pub fn open(game_id: i64, game: GameInput, window: &mut Window, cx: &mut App) {
        let picker = cx.new(|cx| {
            let mut picker = Self {
                game_id,
                game,
                kind: ArtworkKind::Cover,
                images: None,
                request: None,
            };
            picker.fetch(cx);
            picker
        });
        window.open_dialog(cx, move |dialog, _, _| {
            dialog
                .title("Imagens do SteamGridDB")
                .w(px(820.))
                .centered()
                .child(picker.clone())
        });
    }

    fn fetch(&mut self, cx: &mut Context<Self>) {
        let Some(api) = AppState::get(cx).api() else {
            return;
        };
        let (kind, title, app_id) = (self.kind, self.game.title.clone(), self.game.steam_app_id);
        let request = api.spawn(move |api| api.artwork(kind, title, app_id));
        self.images = None;
        self.request = Some(cx.spawn(async move |this, cx| {
            let images = flatten(request.await);
            this.update(cx, |this, cx| {
                this.images = Some(images);
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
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

    fn gallery(&self, cx: &mut Context<Self>) -> AnyElement {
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
                    "Falta a chave do SteamGridDB",
                    "Adicione STEAMGRIDDB_API_KEY no servidor. O passo a passo está em Configurações.",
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
                "O SteamGridDB não tem imagens para esse título.",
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
        let kinds = [
            (ArtworkKind::Cover, "cover", "Capas"),
            (ArtworkKind::Hero, "hero", "Banners"),
        ];
        v_flex()
            .h(px(520.))
            .pt_2()
            .gap_4()
            .child(h_flex().flex_none().gap_2().children(kinds.into_iter().map(
                |(kind, id, label)| {
                    chip(id, label, self.kind == kind).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.kind = kind;
                            this.fetch(cx);
                        },
                    ))
                },
            )))
            .child(self.gallery(cx))
    }
}
