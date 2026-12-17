//! What the Steam store says beyond the presentation of a game: the content sold apart from it,
//! and what a computer needs to run it.

use crate::widgets::Button;
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{
    AccountList, Dlc, Platform, PlatformGame, Requirement, Requirements, Showcase,
};

use crate::{
    images::{Cache, ImageSize, Picture},
    theme::{self, TypeScale as _, color},
    widgets::{Glassy as _, block_title, glass, placeholder, section_row, section_title},
};

/// Content shown before "Ver todas".
const SHOWN_DLCS: usize = 4;
/// Of the art of one, in the shape the store sells it with.
const DLC_ART: Size<Pixels> = Size {
    width: px(120.),
    height: px(56.),
};
/// Under this, the minimum and the advised computer go one under the other.
const TWO_COLUMNS: Pixels = px(560.);

/// What the store sells apart from the game, marked when an account has it. Nothing for a game
/// without content: there is nothing to see here.
pub(super) fn dlcs(
    key: String,
    showcase: &Showcase,
    accounts: &[PlatformGame],
    window: &mut Window,
    cx: &mut App,
) -> Option<impl IntoElement + use<>> {
    if showcase.dlcs.is_empty() {
        return None;
    }
    let open = window.use_keyed_state(SharedString::from(format!("dlcs-{key}")), cx, |_, _| false);
    let is_open = *open.read(cx);
    let count = showcase.dlcs.len();
    let shown = if is_open { count } else { SHOWN_DLCS };
    let rows: Vec<_> = (showcase.dlcs.iter().take(shown).enumerate())
        .map(|(index, dlc)| dlc_row(index, dlc, is_owned(dlc, accounts), cx))
        .collect();
    Some(
        v_flex()
            .gap_3()
            .child(section_row(
                section_title("Conteúdo adicional"),
                (count > SHOWN_DLCS).then(|| {
                    Button::new("all-dlcs")
                        .glassy()
                        .label(if is_open {
                            "Ver menos".to_owned()
                        } else {
                            format!("Ver todas ({count})")
                        })
                        .on_click(move |_, _, cx| {
                            open.update(cx, |open, cx| {
                                *open = !*open;
                                cx.notify();
                            });
                        })
                        .into_any_element()
                }),
            ))
            .child(v_flex().gap_2().children(rows)),
    )
}

/// The Steam API does not say which content a library has: only what is also a game of its own,
/// such as a standalone expansion, shows in an account.
fn is_owned(dlc: &Dlc, accounts: &[PlatformGame]) -> bool {
    let id = dlc.steam_app_id.to_string();
    accounts.iter().any(|account| {
        account.platform == Platform::Steam
            && account.list != AccountList::Wishlist
            && account.external_id == id
    })
}

fn dlc_row(index: usize, dlc: &Dlc, is_owned: bool, cx: &mut App) -> impl IntoElement + use<> {
    let url = format!("https://store.steampowered.com/app/{}", dlc.steam_app_id);
    let picture =
        (dlc.image_url.as_deref()).map(|url| Cache::Covers.picture(url, ImageSize::Thumb, cx));
    let art = match picture {
        Some(Picture::Ready(image)) => img(image)
            .size_full()
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        Some(Picture::Loading) => placeholder().size_full().rounded_none().into_any_element(),
        Some(Picture::Missing) | None => h_flex()
            .size_full()
            .justify_center()
            .text_color(color(theme::MUTED))
            .child(Icon::new(IconName::Package))
            .into_any_element(),
    };
    let price = match (is_owned, dlc.price.clone()) {
        (true, _) => ("Na sua conta".to_owned(), theme::SUCCESS),
        (false, Some(price)) => (price, theme::STRONG),
        (false, None) => ("Gratuito".to_owned(), theme::MUTED),
    };
    glass(h_flex().gap_3().p_2().pr_4().rounded(theme::RADIUS))
        .id(("dlc", index))
        .cursor_pointer()
        .hover(crate::widgets::lit)
        .on_click(move |_, _, cx| cx.open_url(&url))
        .child(
            div()
                .flex_none()
                .w(DLC_ART.width)
                .h(DLC_ART.height)
                .rounded(theme::RADIUS_SM)
                .overflow_hidden()
                .child(art),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .line_clamp(2)
                .text_step(theme::BODY)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(theme::STRONG))
                .child(dlc.name.clone()),
        )
        .child(
            div()
                .flex_none()
                .text_step(theme::CAPTION)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(price.1))
                .child(price.0),
        )
}

/// The minimum and the advised computer, side by side when there is room. Nothing for a game
/// the Steam store does not list them for.
pub(super) fn requirements(showcase: &Showcase, width: Pixels) -> Option<impl IntoElement + use<>> {
    let Requirements {
        minimum,
        recommended,
    } = showcase.requirements.clone()?;
    let parts = [("Mínimos", minimum), ("Recomendados", recommended)]
        .into_iter()
        .filter(|(_, lines)| !lines.is_empty())
        .map(|(title, lines)| {
            glass(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .p_4()
                    .rounded(theme::RADIUS_LG),
            )
            .child(block_title(title))
            .children(lines.into_iter().map(requirement_line))
        });
    let is_wide = width >= TWO_COLUMNS;
    Some(
        v_flex()
            .gap_3()
            .child(section_title("Requisitos do sistema"))
            .child(
                div()
                    .flex()
                    .when(is_wide, |this| this.flex_row().items_start())
                    .when(!is_wide, |this| this.flex_col())
                    .gap_3()
                    .children(parts),
            ),
    )
}

fn requirement_line(line: Requirement) -> Div {
    v_flex()
        .text_step(theme::CAPTION)
        .children(
            line.label
                .map(|label| div().text_color(color(theme::MUTED)).child(label)),
        )
        .child(div().text_color(color(theme::TEXT)).child(line.value))
}
