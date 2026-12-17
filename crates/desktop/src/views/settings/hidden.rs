//! The tab of the games hidden from their accounts.

use crate::widgets::Button;
use gpui_kit::assets::IconName;
use gpui_kit::component::{Disableable as _, Icon, h_flex, input::Input};
use gpui_kit::{prelude::*, *};
use uroboros_shared::PlatformGame;

use super::SettingsView;
use crate::{
    format,
    state::{AppState, set_hidden, show_all_hidden},
    theme::{self, TypeScale as _, color},
    widgets::{Glassy as _, panel, platform_logo, section_title},
};

impl SettingsView {
    /// Account games kept out of the account pages, and a search to hide more.
    pub(super) fn hidden_games(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        const MAX_MATCHES: usize = 6;
        let state = AppState::get(cx);
        let query = self.hide_search.read(cx).value();
        let mut hidden: Vec<PlatformGame> = state
            .library
            .platform_games
            .iter()
            .filter(|game| game.hidden)
            .cloned()
            .collect();
        hidden.sort_by_key(|game| format::fold(&game.name));
        let matches: Vec<PlatformGame> = if query.trim().is_empty() {
            vec![]
        } else {
            state
                .library
                .platform_games
                .iter()
                .filter(|game| !game.hidden && format::matches(&game.name, &query))
                .take(MAX_MATCHES)
                .cloned()
                .collect()
        };
        let row = |id: (&'static str, usize), game: PlatformGame, hide: bool| {
            let label = if hide { "Ocultar" } else { "Mostrar" };
            h_flex()
                .id(id)
                .gap_3()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(crate::widgets::highlight(
                            game.name.clone(),
                            if hide { &query } else { "" },
                        )),
                )
                .child(platform_logo((id.0, id.1 + 50_000), game.platform, px(16.)))
                .child(
                    Button::new(id)
                        .glassy()
                        .icon(if hide {
                            IconName::EyeOff
                        } else {
                            IconName::Eye
                        })
                        .label(label)
                        .on_click(move |_, window, cx| set_hidden(&game, hide, window, cx)),
                )
        };
        let has_matches = !matches.is_empty();
        let searching = !query.trim().is_empty();
        let all = hidden.clone();
        let show_all = Button::new("show-all-hidden")
            .glassy()
            .icon(IconName::Eye)
            .label("Mostrar todos")
            .disabled(hidden.is_empty())
            .on_click(move |_, window, cx| show_all_hidden(all.clone(), window, cx));
        hidden_section(
            "Ocultos das contas",
            "Para jogos que você não quer ver de jeito nenhum, como demos, ferramentas e jogos de \
             graça que nunca vai jogar. Um jogo oculto da conta some da página da conta e das \
             contagens, como se você não o tivesse. Ele continua sincronizado e vinculado ao \
             Backlog.",
            show_all,
        )
        .child(
            div()
                .text_step(theme::BODY)
                .text_color(color(theme::MUTED))
                .child("Busque um jogo das contas para ocultar:"),
        )
        .child(
            Input::new(&self.hide_search)
                .prefix(Icon::new(IconName::Search).size_4())
                .cleanable(true),
        )
        .children(
            matches
                .into_iter()
                .enumerate()
                .map(|(index, game)| row(("hide-match", index), game, true)),
        )
        .when(searching && !has_matches, |this| {
            this.child(
                div()
                    .text_step(theme::BODY)
                    .text_color(color(theme::MUTED))
                    .child("Nenhum jogo visível das contas tem esse nome."),
            )
        })
        .when(has_matches || searching, |this| {
            this.child(div().h(theme::HAIRLINE).bg(color(theme::BORDER)))
        })
        .when(hidden.is_empty(), |this| {
            this.child(
                div()
                    .text_color(color(theme::MUTED))
                    .child("Nenhum jogo oculto."),
            )
        })
        .children(
            hidden
                .into_iter()
                .enumerate()
                .map(|(index, game)| row(("show-hidden", index), game, false)),
        )
    }
}

/// A page of hidden games: what hiding there does, and a button to bring them all back.
fn hidden_section(title: &'static str, explanation: &'static str, show_all: Button) -> Div {
    panel()
        .flex_none()
        .child(
            h_flex()
                .justify_between()
                .gap_4()
                .child(section_title(title))
                .child(show_all),
        )
        .child(
            div()
                .text_step(theme::BODY)
                .text_color(color(theme::MUTED))
                .child(explanation),
        )
}
