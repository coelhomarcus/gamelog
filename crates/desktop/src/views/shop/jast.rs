//! JAST Store keeps the public storefront, purchases and transfer queue one click apart.

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{Platform, ShelfKind, Store, StoreItem, StoreShelf};

use super::{
    ShopView,
    purchases::{self, Purchases},
};
use crate::{
    format,
    nav::Route,
    state::AppState,
    theme::{self, TypeScale as _, color},
    views::{
        tiles::{PAGE_PADDING, content_width},
        wish_dialog,
    },
    widgets::{
        ICON_BUTTON, Shape, Soft as _, artwork, icon_only, panel, placeholder, platform_header,
        tab, tab_bar,
    },
};

const FEATURE: &str = "jast-feature";

pub(super) struct Feature {
    item: StoreItem,
    index: usize,
    total: usize,
}

fn width(window: &Window) -> Pixels {
    (content_width(window) * 0.54).min(px(616.)).floor()
}

pub(super) fn waiting(window: &Window) -> Div {
    div().flex_none().child(
        placeholder()
            .w_full()
            .h(Shape::Capsule.height(width(window)) + px(18.))
            .rounded(theme::RADIUS_XL),
    )
}

impl ShopView {
    pub(super) fn jast_header(&self, cx: &mut Context<Self>) -> Div {
        let state = AppState::get(cx);
        let (games, extras) = purchases::counts(&state.library.platform_games);
        let connected = state.is_configured(Platform::Jast);
        let summary = if games + extras > 0 {
            format!(
                "{}  ·  {}",
                format::count(games, "jogo", "jogos"),
                format::count(extras, "adicional", "adicionais")
            )
        } else if connected {
            "Conta conectada".into()
        } else {
            "Conecte sua conta em Meus jogos".into()
        };
        let pending = state
            .downloads
            .items
            .iter()
            .filter(|file| file.is_pending())
            .count();
        let downloads = match pending {
            0 => "Downloads".to_owned(),
            n => format!("Downloads ({n})"),
        };
        let tabs = [
            ("storefront", IconName::Store, "Vitrine", false),
            ("purchases", IconName::Gamepad2, "Meus jogos", true),
        ]
        .map(|(id, icon, name, owned)| {
            tab(
                id,
                Some(Icon::new(icon).size_4()),
                name,
                None,
                self.show_purchases == owned,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                if owned && this.purchases.is_none() {
                    this.purchases = Some(cx.new(|cx| Purchases::new(window, cx)));
                }
                this.show_purchases = owned;
                cx.notify();
            }))
        });
        v_flex()
            .flex_none()
            .pt_4()
            .gap_2()
            .child(
                platform_header(Platform::Jast, summary)
                    .px(PAGE_PADDING)
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("jast-downloads")
                                    .soft()
                                    .icon(IconName::Download)
                                    .label(downloads)
                                    .on_click(|_, _, cx| AppState::navigate(Route::Downloads, cx)),
                            )
                            .child(self.site_button().soft()),
                    ),
            )
            .child(tab_bar(tabs).px(PAGE_PADDING))
    }

    /// Only the featured shelf supplies the carousel. Its absence must not consume the deals.
    pub(super) fn split_feature<'a>(
        &self,
        shelves: &'a [StoreShelf],
    ) -> (Option<Feature>, &'a [StoreShelf]) {
        let Some((first, rest)) = shelves.split_first() else {
            return (None, shelves);
        };
        if self.store != Store::Jast || first.kind != ShelfKind::Featured {
            return (None, shelves);
        }
        let total = first.items.len();
        let index = self
            .firsts
            .get(FEATURE)
            .copied()
            .unwrap_or(0)
            .min(total.saturating_sub(1));
        let feature = first.items.get(index).map(|item| Feature {
            item: item.clone(),
            index,
            total,
        });
        (feature, rest)
    }
}

impl Feature {
    pub(super) fn render(self, window: &Window, cx: &mut Context<ShopView>) -> AnyElement {
        let Self { item, index, total } = self;
        let arrow = |id: &'static str, icon, label, next| {
            icon_only(Button::new(id).secondary().small(), icon, ICON_BUTTON)
                .tooltip(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.firsts.insert(FEATURE, next);
                    cx.notify();
                }))
        };
        let controls = (total > 1).then(|| {
            h_flex()
                .gap_1()
                .child(
                    div()
                        .mr_2()
                        .text_step(theme::CAPTION)
                        .text_color(color(theme::MUTED))
                        .child(format!("{} / {total}", index + 1)),
                )
                .child(arrow(
                    "previous-feature",
                    IconName::ChevronLeft,
                    "Destaque anterior",
                    (index + total - 1) % total,
                ))
                .child(arrow(
                    "next-feature",
                    IconName::ChevronRight,
                    "Próximo destaque",
                    (index + 1) % total,
                ))
        });
        let price = item.offer.clone().map(wish_dialog::price_tag);
        let release = item.upcoming.map(|release| match release.date {
            Some(_) => format::release(release),
            None => "Em breve".into(),
        });
        let cover = artwork(
            &item.name,
            item.image_url.as_deref(),
            item.image_explicit,
            Shape::Capsule,
            width(window),
            cx,
        );
        let details = {
            let item = item.clone();
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                wish_dialog::open_store(item.clone(), window, cx);
            }
        };
        let title = if content_width(window) < px(850.) {
            theme::SUBHEADING
        } else {
            theme::HEADING
        };
        let info = v_flex()
            .flex_1()
            .min_w_0()
            .px_3()
            .py_2()
            .gap_3()
            .justify_between()
            .child(
                h_flex()
                    .justify_between()
                    .child(
                        div()
                            .text_step(theme::LABEL)
                            .font_weight(FontWeight::BOLD)
                            .text_color(color(theme::ACCENT))
                            .child("EM DESTAQUE"),
                    )
                    .children(controls),
            )
            .child(
                v_flex()
                    .gap_2()
                    .child(
                        div()
                            .text_step(title)
                            .font_weight(FontWeight::BOLD)
                            .line_clamp(2)
                            .text_color(color(theme::STRONG))
                            .child(item.name.clone()),
                    )
                    .children(release.map(|date| div().text_color(color(theme::MUTED)).child(date)))
                    .children(price)
                    .when(item.is_free && item.offer.is_none(), |this| {
                        this.child("Gratuito")
                    }),
            )
            .child(
                h_flex().child(
                    Button::new("details")
                        .primary()
                        .label("Ver detalhes")
                        .on_click(details.clone()),
                ),
            );
        panel()
            .flex_row()
            .items_stretch()
            .flex_none()
            .p_2()
            .gap_2()
            .child(
                div()
                    .id("featured-art")
                    .flex_none()
                    .cursor_pointer()
                    .on_click(details)
                    .child(cover),
            )
            .child(info)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{FEATURE, ShopView};
    use uroboros_shared::{ShelfKind, Store, StoreItem, StoreShelf};

    #[test]
    fn featured_selection_survives_shorter_shelves_and_leaves_other_stores_alone() {
        let mut shop = ShopView::new(Store::Jast);
        shop.firsts.insert(FEATURE, 9);
        let mut shelves = [
            StoreShelf {
                kind: ShelfKind::Featured,
                items: vec![StoreItem {
                    store: Store::Jast,
                    id: "first".into(),
                    name: "First".into(),
                    image_url: None,
                    image_explicit: false,
                    offer: None,
                    is_free: false,
                    upcoming: None,
                    url: String::new(),
                }],
            },
            StoreShelf {
                kind: ShelfKind::Deals,
                items: vec![],
            },
        ];
        let (feature, rest) = shop.split_feature(&shelves);
        assert_eq!(feature.unwrap().index, 0);
        assert_eq!(rest, &shelves[1..]);
        assert_eq!(
            ShopView::new(Store::Steam).split_feature(&shelves).1,
            &shelves
        );
        shelves[0].items.clear();
        assert!(shop.split_feature(&shelves).0.is_none());
        assert_eq!(shop.split_feature(&shelves[1..]).1, &shelves[1..]);
    }
}
