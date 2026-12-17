//! The languages a game speaks, and how much of it in each, as the Steam store lists them.

use crate::widgets::Button;
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{Language, Platform, Showcase};

use crate::{
    format,
    theme::{self, TypeScale as _, color},
    widgets::{Glassy as _, fact_card},
};

/// Languages shown before "Ver todos".
const SHOWN: usize = 6;
/// Of each of the columns of what is in the language.
const COLUMN: Pixels = px(60.);
const BRAZIL: &str = "pt-BR";
const PORTUGAL: &str = "pt-PT";

/// Every language of the game, Portuguese first, and whether its interface, subtitles and audio
/// are in each. Nothing for a game the Steam store does not know: the other stores do not say.
pub(super) fn languages(
    key: String,
    showcase: &Showcase,
    window: &mut Window,
    cx: &mut App,
) -> Option<impl IntoElement + use<>> {
    if showcase.languages.is_empty() {
        return None;
    }
    let languages = in_order(&showcase.languages);
    let open = window.use_keyed_state(
        SharedString::from(format!("languages-{key}")),
        cx,
        |_, _| false,
    );
    let is_open = *open.read(cx);
    let count = languages.len();
    let shown = if is_open { count } else { SHOWN };
    let has_brazil = languages.iter().any(|language| language.tag == BRAZIL);
    let total = div()
        .text_step(theme::LABEL)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color(theme::STRONG))
        .child(count.to_string())
        .into_any_element();
    Some(
        fact_card("Idiomas", Some(Platform::Steam), Some(total))
            .gap_2()
            .when(!has_brazil, |this| {
                this.child(
                    div()
                        .text_step(theme::CAPTION)
                        .text_color(color(theme::MUTED))
                        .child("Não tem português do Brasil"),
                )
            })
            .child(
                h_flex()
                    .text_step(theme::LABEL)
                    .text_color(color(theme::MUTED))
                    .child(div().flex_1())
                    .children(
                        ["Interface", "Legendas", "Áudio"].map(|label| {
                            h_flex().flex_none().w(COLUMN).justify_center().child(label)
                        }),
                    ),
            )
            .child(
                v_flex()
                    .gap_1p5()
                    .children(languages.into_iter().take(shown).map(line)),
            )
            .when(count > SHOWN, |this| {
                this.child(
                    Button::new("all-languages")
                        .glassy()
                        .w_full()
                        .label(if is_open {
                            "Ver menos".to_owned()
                        } else {
                            format!("Ver todos ({count})")
                        })
                        .on_click(move |_, _, cx| {
                            open.update(cx, |open, cx| {
                                *open = !*open;
                                cx.notify();
                            });
                        }),
                )
            }),
    )
}

/// Portuguese first, from Brazil and then from Portugal, and the rest by name.
fn in_order(languages: &[Language]) -> Vec<&Language> {
    let mut languages: Vec<&Language> = languages.iter().collect();
    languages.sort_by_cached_key(|language| {
        let first = [BRAZIL, PORTUGAL]
            .iter()
            .position(|tag| *tag == language.tag);
        (
            first.unwrap_or(usize::MAX),
            format::fold(name(&language.tag)),
        )
    });
    languages
}

fn line(language: &Language) -> Div {
    let is_brazil = language.tag == BRAZIL;
    h_flex()
        .text_step(theme::CAPTION)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_color(color(if is_brazil {
                    theme::STRONG
                } else {
                    theme::TEXT
                }))
                .when(is_brazil, |this| this.font_weight(FontWeight::SEMIBOLD))
                .child(name(&language.tag).to_owned()),
        )
        .children(
            [language.interface, language.subtitles, language.audio].map(|has| {
                let mark = if has {
                    Icon::new(IconName::Check)
                        .size_4()
                        .text_color(color(theme::SUCCESS))
                        .into_any_element()
                } else {
                    div()
                        .text_color(color(theme::MUTED))
                        .opacity(0.5)
                        .child("–")
                        .into_any_element()
                };
                h_flex().flex_none().w(COLUMN).justify_center().child(mark)
            }),
        )
}

/// The name of a language in Portuguese. One the app does not know keeps its tag.
fn name(tag: &str) -> &str {
    match tag {
        "en" => "Inglês",
        "de" => "Alemão",
        "fr" => "Francês",
        "it" => "Italiano",
        "ko" => "Coreano",
        "es-ES" => "Espanhol (Espanha)",
        "zh-Hans" => "Chinês simplificado",
        "zh-Hant" => "Chinês tradicional",
        "ru" => "Russo",
        "th" => "Tailandês",
        "ja" => "Japonês",
        PORTUGAL => "Português (Portugal)",
        "pl" => "Polonês",
        "da" => "Dinamarquês",
        "nl" => "Holandês",
        "fi" => "Finlandês",
        "no" => "Norueguês",
        "sv" => "Sueco",
        "hu" => "Húngaro",
        "cs" => "Tcheco",
        "ro" => "Romeno",
        "tr" => "Turco",
        BRAZIL => "Português (Brasil)",
        "bg" => "Búlgaro",
        "el" => "Grego",
        "ar" => "Árabe",
        "uk" => "Ucraniano",
        "es-419" => "Espanhol (América Latina)",
        "vi" => "Vietnamita",
        "id" => "Indonésio",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use uroboros_shared::Language;

    use super::{in_order, name};

    #[test]
    fn puts_portuguese_first_and_the_rest_by_name() {
        let languages = ["en", "ar", "pt-PT", "de", "pt-BR"].map(|tag| Language {
            tag: tag.to_owned(),
            ..Language::default()
        });
        let names: Vec<&str> = in_order(&languages)
            .iter()
            .map(|language| name(&language.tag))
            .collect();
        assert_eq!(
            names,
            [
                "Português (Brasil)",
                "Português (Portugal)",
                "Alemão",
                "Árabe",
                "Inglês"
            ]
        );
    }
}
