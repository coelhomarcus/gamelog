//! What the developer of a Steam game announced, the latest first. A fix is one line; what came with
//! a picture has room for it and for how it begins.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, button::Button, h_flex, v_flex};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{NewsItem, NewsKind};

use crate::{
    format,
    images::{self, ImageSize, Picture},
    state::{AppState, Loaded},
    theme::{self, TypeScale as _, color},
    widgets::{Soft as _, placeholder, section_title},
};

/// Shown before "Ver mais".
const SHOWN: usize = 4;
const PICTURE: Pixels = px(208.);
/// Narrower, the text beside the picture would be a few words wide.
const ROOMY: Pixels = px(520.);

/// Nothing for a game that announced nothing, or whose news could not be read: there is nothing the
/// user could do about it here.
pub(super) fn news(
    steam_app: Option<i64>,
    width: Pixels,
    window: &mut Window,
    cx: &mut App,
) -> Option<impl IntoElement + use<>> {
    let app_id = steam_app?;
    let Some((_, Loaded::Ready(news))) = AppState::get(cx).news.get(&app_id) else {
        return None;
    };
    if news.is_empty() {
        return None;
    }
    let news = news.clone();
    let open = window.use_keyed_state(("news", app_id as u64), cx, |_, _| false);
    let is_open = *open.read(cx);
    let has_more = news.len() > SHOWN;
    let shown = if is_open { news.len() } else { SHOWN };
    let items: Vec<_> = (news.into_iter().take(shown).enumerate())
        .map(|(index, news)| item(index, news, width, cx))
        .collect();
    Some(
        v_flex()
            .gap_3()
            .child(section_title("Novidades"))
            .child(v_flex().gap_2().children(items))
            .when(has_more, |this| {
                this.child(
                    h_flex().child(
                        Button::new("more-news")
                            .soft()
                            .label(if is_open { "Ver menos" } else { "Ver mais" })
                            .on_click(move |_, _, cx| {
                                open.update(cx, |open, cx| {
                                    *open = !*open;
                                    cx.notify();
                                });
                            }),
                    ),
                )
            }),
    )
}

fn item(index: usize, news: NewsItem, width: Pixels, cx: &mut App) -> impl IntoElement + use<> {
    let kind = match news.kind {
        NewsKind::SmallUpdate => "Pequena atualização",
        NewsKind::Update => "Atualização",
        NewsKind::MajorUpdate => "Grande atualização",
        NewsKind::Event => "Evento",
        NewsKind::News => "Notícia",
    };
    let is_small = news.kind == NewsKind::SmallUpdate;
    let picture = (news.image_url)
        .filter(|_| !is_small && width >= ROOMY)
        .map(|url| images::picture(&url, ImageSize::Cover, cx))
        .filter(|picture| !matches!(picture, Picture::Missing));
    let has_picture = picture.is_some();
    let picture = picture.map(|picture| {
        div()
            .flex_none()
            .w(PICTURE)
            .h((PICTURE * 9. / 16.).round())
            .map(|this| match picture {
                // GPUI clips to a rectangle, so the image keeps the corners itself.
                Picture::Ready(image) => this.child(
                    img(image)
                        .size_full()
                        .rounded(theme::RADIUS_SM)
                        .object_fit(ObjectFit::Cover),
                ),
                _ => this.child(placeholder().size_full()),
            })
    });
    let date = format::date(news.published_at.date_naive());
    let url = news.url;
    h_flex()
        .id(("news", index))
        .gap_4()
        .p_3()
        .when(has_picture, |this| this.items_start())
        .rounded(theme::RADIUS)
        .border_1()
        .border_color(color(theme::BORDER))
        .bg(color(theme::SURFACE))
        .cursor_pointer()
        .hover(|this| this.bg(color(theme::RAISED)))
        .on_click(move |_, _, cx| cx.open_url(&url))
        .children(picture)
        .when(!has_picture, |this| {
            this.child(
                Icon::new(match is_small {
                    true => IconName::Wrench,
                    false => IconName::Newspaper,
                })
                .size_5()
                .flex_none()
                .text_color(color(theme::MUTED)),
            )
        })
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(
                    div()
                        .text_step(theme::LABEL)
                        .text_color(color(theme::MUTED))
                        .child(format!("{kind} · {date}")),
                )
                .child(
                    div()
                        .text_step(theme::LEAD)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(theme::STRONG))
                        .line_clamp(2)
                        .text_ellipsis()
                        .child(news.title),
                )
                .children(news.summary.filter(|_| has_picture).map(|summary| {
                    div()
                        .pt_1()
                        .text_step(theme::CAPTION)
                        .line_clamp(3)
                        .text_ellipsis()
                        .child(summary)
                })),
        )
}
