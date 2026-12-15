//! JAST Store keeps the public storefront, purchases and transfer queue one click apart.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{Platform, ShelfKind, Store, StoreItem, StoreSearch, StoreShelf};

use super::{
    ShopView,
    purchases::{self, Purchases},
};
use crate::{
    format,
    nav::Route,
    state::{AppState, Loaded, flatten},
    theme::{self, TypeScale as _, color},
    views::{
        section::{self, Section, sections, waiting_sections},
        tiles::{Display, Tile, columns, content_width},
        wish_dialog,
    },
    widgets::{
        ICON_BUTTON, Shape, Soft as _, artwork, empty_state, icon_only, panel, placeholder, tab,
    },
};

const FEATURE: &str = "jast-feature";
const RESULTS: &str = "jast-results";
/// Pause in the typing that asks the store.
const TYPING_PAUSE: Duration = Duration::from_millis(450);

/// The search of the store, which asks the store itself rather than what its shelves listed.
#[derive(Default)]
pub(super) struct Search {
    /// Made the first time the store is drawn, when there is a window for it.
    field: Option<Entity<InputState>>,
    _changed: Option<Subscription>,
    /// What the store found for the phrase in the field, once the typing paused.
    found: Option<(String, Loaded<StoreSearch>)>,
    /// The search under way. The next one drops it, so an older answer never shows.
    asking: Option<Task<()>>,
    scroll: ScrollHandle,
}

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

/// The way to the queue of downloads. The foot of the window says how they are going, so here it is
/// only an icon until there is something in the queue to count.
pub(super) fn downloads_button(cx: &App) -> Button {
    let pending = (AppState::get(cx).downloads.items.iter())
        .filter(|file| file.is_pending())
        .count();
    let button = Button::new("jast-downloads")
        .icon(IconName::Download)
        .on_click(|_, _, cx| AppState::navigate(Route::Downloads, cx));
    match pending {
        0 => button.secondary().tooltip("Downloads"),
        count => button
            .soft()
            .label(count.to_string())
            .tooltip(format::count(
                count,
                "download na fila",
                "downloads na fila",
            )),
    }
}

impl ShopView {
    /// The storefront and what the user bought there, as tall as the bar they are on.
    pub(super) fn jast_tabs(&self, cx: &mut Context<Self>) -> Div {
        let (games, extras) = purchases::counts(&AppState::get(cx).library.platform_games);
        let owned = Some(games + extras).filter(|count| *count > 0);
        let tabs = [
            ("storefront", IconName::Store, "Vitrine", None, false),
            (
                "purchases",
                IconName::Gamepad2,
                "Meus jogos",
                owned.map(|count| count.to_string()),
                true,
            ),
        ]
        .map(|(id, icon, name, count, owned)| {
            tab(
                id,
                Some(Icon::new(icon)),
                name,
                count,
                self.show_purchases == owned,
            )
            .h_full()
            .on_click(cx.listener(move |this, _, window, cx| {
                if owned && this.purchases.is_none() {
                    this.purchases = Some(cx.new(|cx| Purchases::new(window, cx)));
                }
                this.show_purchases = owned;
                cx.notify();
            }))
        });
        h_flex().h_full().gap_1().children(tabs)
    }

    /// The field that searches the store, as tall as the buttons beside it.
    pub(super) fn search_field(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let field = match &self.search.field {
            Some(field) => field.clone(),
            None => {
                let field =
                    cx.new(|cx| InputState::new(window, cx).placeholder("Buscar na JAST Store"));
                self.search._changed = Some(cx.subscribe(&field, |this, _, event, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.search_after_pause(cx);
                    }
                }));
                self.search.field = Some(field.clone());
                field
            }
        };
        div().w(px(240.)).child(
            Input::new(&field)
                .prefix(Icon::new(IconName::Search).size_4())
                .cleanable(true),
        )
    }

    fn search_after_pause(&mut self, cx: &mut Context<Self>) {
        let phrase = (self.search.field.as_ref())
            .map(|field| field.read(cx).value().trim().to_owned())
            .unwrap_or_default();
        if (self.search.found.as_ref()).is_some_and(|(found, _)| *found == phrase) {
            return;
        }
        if phrase.is_empty() {
            self.search.found = None;
            self.search.asking = None;
            return cx.notify();
        }
        let Some(api) = AppState::get(cx).api() else {
            return;
        };
        self.search.found = Some((phrase.clone(), Loaded::Pending));
        self.search.asking = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TYPING_PAUSE).await;
            let asked = phrase.clone();
            let result = flatten(api.spawn(move |api| api.jast_search(asked)).await);
            this.update(cx, |this, cx| {
                let Some((current, found)) = &mut this.search.found else {
                    return;
                };
                if *current != phrase {
                    return;
                }
                *found = match result {
                    Ok(results) => Loaded::Ready(results),
                    Err(error) => Loaded::Failed(error.to_string().into()),
                };
                this.search.scroll = ScrollHandle::new();
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// What the store found, or `None` with nothing in the field.
    pub(super) fn results(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (phrase, found) = self.search.found.as_ref()?;
        let shape = Shape::of_store(Store::Jast);
        let found = match found {
            Loaded::Pending => {
                let waiting = section::waiting(Display::Lines(2), shape, window);
                return Some(waiting_sections([waiting]).into_any_element());
            }
            Loaded::Failed(message) => {
                let failed = empty_state(
                    IconName::ServerOff,
                    "A busca na JAST Store não funcionou",
                    message.clone(),
                );
                return Some(failed.into_any_element());
            }
            Loaded::Ready(found) if found.items.is_empty() => {
                let none = empty_state(
                    IconName::SearchX,
                    "Nenhum resultado",
                    format!("A JAST Store não vende nada com “{phrase}” no nome."),
                );
                return Some(none.into_any_element());
            }
            Loaded::Ready(found) => found,
        };
        let state = AppState::get(cx);
        let tiles: Vec<Tile> = (found.items.iter())
            .map(|item| match found.bought.get(&item.id) {
                Some(id) => {
                    let account = (state.library.platform_games.iter())
                        .find(|game| game.platform == Platform::Jast && game.external_id == *id);
                    Tile::bought(item, account, state)
                }
                None => Tile::for_sale(item, state),
            })
            .collect();
        let (count, _) = columns(shape, window);
        let lines = tiles.len().div_ceil(count);
        let results = Section::new(RESULTS, "Resultados da busca", tiles)
            .subtitle(Some("Na ordem da loja, com os jogos que você já tem"))
            .display(Display::Lines(lines));
        let page = sections(RESULTS, &self.search.scroll, None, [results], window, cx);
        Some(page.into_any_element())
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
