//! The field to choose the system a game is played on.

use gpui_kit::component::{
    Icon, IndexPath, h_flex,
    searchable_list::{SearchableListItem, SearchableVec},
    select::{Select, SelectState},
};
use gpui_kit::{prelude::*, *};

use crate::{
    format,
    state::AppState,
    systems::{self, SYSTEMS},
    theme::{self, TypeScale as _, color},
    widgets::field,
};

pub type SystemSelect = SelectState<SearchableVec<Choice>>;

/// Shown by its full name and stored by its short code, which badges show.
#[derive(Clone)]
pub struct Choice {
    code: SharedString,
    name: SharedString,
}

impl Choice {
    fn label(&self) -> Div {
        let icon = systems::find(&self.code).map(|system| system.icon());
        h_flex()
            .gap_2()
            .children(icon.map(Icon::size_4))
            .child(self.name.clone())
    }
}

impl SearchableListItem for Choice {
    type Value = SharedString;

    fn title(&self) -> SharedString {
        self.name.clone()
    }

    fn display_title(&self) -> Option<AnyElement> {
        Some(self.label().into_any_element())
    }

    fn render(&self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.label()
    }

    fn value(&self) -> &SharedString {
        &self.code
    }

    /// "ps2" finds PlayStation 2 as much as "playstation" does.
    fn matches(&self, query: &str) -> bool {
        format::matches(&self.name, query) || format::matches(&self.code, query)
    }
}

/// Offers every system we know. One typed in older versions and not on the list is kept.
pub fn system_select(
    current: Option<&str>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<SystemSelect> {
    let mut choices: Vec<Choice> = SYSTEMS
        .iter()
        .map(|system| Choice {
            code: system.code.into(),
            name: system.name.into(),
        })
        .collect();
    let known = AppState::get(cx).known_systems();
    for code in known
        .into_iter()
        .chain(current.map(|code| code.to_owned().into()))
    {
        let is_offered = |choice: &Choice| choice.code.eq_ignore_ascii_case(&code);
        if systems::find(&code).is_none() && !choices.iter().any(is_offered) {
            choices.push(Choice {
                name: code.clone(),
                code,
            });
        }
    }
    let selected = current.and_then(|current| {
        choices
            .iter()
            .position(|choice| choice.code.eq_ignore_ascii_case(current.trim()))
    });
    cx.new(|cx| {
        let selected = selected.map(|row| IndexPath::default().row(row));
        SelectState::new(SearchableVec::new(choices), selected, window, cx).searchable(true)
    })
}

pub fn chosen_system(select: &Entity<SystemSelect>, cx: &App) -> Option<String> {
    let code = select.read(cx).selected_value()?;
    Some(code.to_string())
}

pub fn system_field(select: &Entity<SystemSelect>) -> Div {
    field(
        "Plataforma",
        Select::new(select)
            .placeholder("Escolha a plataforma")
            .search_placeholder("Buscar plataforma")
            .cleanable(true)
            .empty(|_, _| {
                div()
                    .p_3()
                    .text_step(theme::CAPTION)
                    .text_color(color(theme::MUTED))
                    .child("Nenhuma plataforma com esse nome.")
            }),
    )
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::searchable_list::SearchableListItem as _;

    use super::Choice;

    #[test]
    fn finds_a_system_by_name_or_code() {
        let choice = Choice {
            code: "PS2".into(),
            name: "PlayStation 2".into(),
        };
        assert!(choice.matches("ps2"));
        assert!(choice.matches("playst"));
        assert!(!choice.matches("wii"));
    }
}
