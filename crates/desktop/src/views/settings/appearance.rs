//! The appearance tab: the theme and what the title bar shows.

use gpui_kit::component::{
    IndexPath, h_flex,
    searchable_list::{SearchableListItem, SearchableVec},
    select::{Select, SelectState},
    switch::Switch,
};
use gpui_kit::{prelude::*, *};

use super::{configure, setting_row};
use crate::{
    config::Scheme,
    format,
    state::AppState,
    theme::{self},
    widgets::panel,
};

/// A theme as the list of them shows it: its colours beside its name.
#[derive(Clone)]
pub(super) struct ThemeChoice(Scheme);

impl ThemeChoice {
    fn label(&self) -> Div {
        let [page, panel, accent] = theme::swatch(self.0);
        h_flex()
            .gap_2p5()
            .child(
                h_flex()
                    .flex_none()
                    .size(px(18.))
                    .justify_center()
                    .rounded(theme::RADIUS_XS)
                    .border_1()
                    .border_color(panel)
                    .bg(page)
                    .child(div().size(px(8.)).rounded_full().bg(accent)),
            )
            .child(format::scheme(self.0))
    }
}

impl SearchableListItem for ThemeChoice {
    type Value = Scheme;

    fn title(&self) -> SharedString {
        format::scheme(self.0).into()
    }

    fn display_title(&self) -> Option<AnyElement> {
        Some(self.label().into_any_element())
    }

    fn render(&self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.label()
    }

    fn value(&self) -> &Scheme {
        &self.0
    }
}

pub(super) type ThemeSelect = SelectState<SearchableVec<ThemeChoice>>;

pub(super) fn theme_select(window: &mut Window, cx: &mut App) -> Entity<ThemeSelect> {
    let current = AppState::get(cx).config.theme;
    let row = Scheme::ALL.iter().position(|scheme| *scheme == current);
    let choices: Vec<_> = Scheme::ALL.into_iter().map(ThemeChoice).collect();
    cx.new(|cx| {
        let selected = row.map(|row| IndexPath::default().row(row));
        SelectState::new(SearchableVec::new(choices), selected, window, cx)
    })
}

pub(super) fn appearance(themes: &Entity<ThemeSelect>, cx: &App) -> Div {
    let hide_app_name = AppState::get(cx).config.hide_app_name;
    let plain_game_pages = AppState::get(cx).config.plain_game_pages;
    let mode = AppState::get(cx).config.motion;
    panel()
        .child(setting_row(
            "Animações da interface",
            "O modo automático segue o sistema. O modo reduzido usa transições curtas, sem deslocamento.",
            crate::menu::Dropdown::new(
                "motion-mode",
                move |open| {
                    use crate::widgets::Glassy as _;
                    crate::widgets::Button::new("motion-choice")
                        .glassy_open(open)
                        .label(mode.label())
                        .dropdown_caret(true)
                },
                move |_, _| {
                    use crate::menu::{Menu, MenuItem};
                    use crate::motion::Mode;
                    use gpui_kit::assets::IconName;
                    Mode::ALL.into_iter().fold(Menu::new(), |menu, option| {
                        let icon = match option {
                            Mode::Auto => IconName::Settings,
                            Mode::Full => IconName::Play,
                            Mode::Reduced => IconName::Pause,
                            Mode::Off => IconName::X,
                        };
                        menu.item(
                            MenuItem::new(option.label(), icon)
                                .checked(mode == option)
                                .on_click(move |window, cx| {
                                    configure(window, cx, |config| config.motion = option);
                                    option.apply(cx);
                                }),
                        )
                    })
                },
            )
            .anchor(Anchor::TopRight),
        ))
        .flex_none()
        .child(setting_row(
            "Tema",
            "As cores do aplicativo.",
            Select::new(themes)
                .menu_max_h(theme::SELECT_LIST_HEIGHT)
                .accessibility_label("Tema")
                .w(px(240.)),
        ))
        .child(setting_row(
            "Cores dinâmicas",
            "A página de um jogo pega um pouco das cores da capa.",
            Switch::new("art-tint")
                .checked(!plain_game_pages)
                .on_click(|checked, window, cx| {
                    let plain = !*checked;
                    configure(window, cx, |config| config.plain_game_pages = plain);
                }),
        ))
        .child(setting_row(
            "Nome na barra do topo",
            "Desligado, fica só o logo.",
            Switch::new("app-name")
                .checked(!hide_app_name)
                .on_click(|checked, window, cx| {
                    let hide = !*checked;
                    configure(window, cx, |config| config.hide_app_name = hide);
                }),
        ))
}
