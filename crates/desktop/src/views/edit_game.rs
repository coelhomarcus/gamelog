//! "Editar jogo": what a game is, its art and the search that fills it in, as tabs of one dialog,
//! so that the menu of a game has one line for them instead of three.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, v_flex};
use gpui_kit::{prelude::*, *};
use uroboros_shared::Game;

use crate::{
    theme,
    views::{
        game_form::{GameForm, Purpose},
        manage,
        personalize::Personalize,
        search_panel::SearchPanel,
    },
    widgets::{dialog_body_height, open_form_dialog, tab, tab_bar},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    /// Its name, where it stands, its dates and the rest of the form.
    Details,
    /// Its cover, background, logo and box.
    Art,
    /// The metadata of IGDB or VNDB, to replace what it has.
    Search,
}

impl Tab {
    const ALL: [Self; 3] = [Self::Details, Self::Art, Self::Search];

    fn label(self) -> &'static str {
        match self {
            Self::Details => "Informações",
            Self::Art => "Arte",
            Self::Search => "Buscar informações",
        }
    }

    fn icon(self) -> IconName {
        match self {
            Self::Details => IconName::Pencil,
            Self::Art => IconName::Image,
            Self::Search => IconName::Database,
        }
    }
}

pub struct EditGame {
    tab: Tab,
    form: Entity<GameForm>,
    art: Entity<Personalize>,
    search: Entity<SearchPanel>,
}

impl EditGame {
    pub fn open(game: &Game, tab: Tab, window: &mut Window, cx: &mut App) {
        let id = game.id;
        let data = game.data.clone();
        let form = cx.new(|cx| GameForm::new(Purpose::Edit, Some(id), data, None, window, cx));
        let art = cx.new(|_| Personalize::new(id));
        let search = manage::metadata_search(game.clone(), window, cx);
        let view = cx.new(|_| Self {
            tab,
            form: form.clone(),
            art,
            search,
        });
        // What was typed in the form is worth a question, whichever tab is in sight.
        let edited = form.clone();
        let is_dirty = move |cx: &App| edited.read(cx).is_dirty(cx);
        open_form_dialog(window, cx, is_dirty, move |dialog, _, cx| {
            let dialog = dialog
                .title(GameForm::title(&form, cx))
                .w(theme::DIALOG_MD)
                .centered()
                .child(view.clone());
            match view.read(cx).tab {
                Tab::Details => {
                    let on_enter = form.clone();
                    dialog
                        .footer(GameForm::footer(&form, cx))
                        .on_ok(move |_, window, cx| {
                            on_enter.update(cx, |form, cx| form.save(window, cx));
                            false
                        })
                }
                Tab::Art => dialog,
                // Enter searches, so it must not close the dialog as it does by default.
                Tab::Search => dialog.on_ok(|_, _, _| false),
            }
        });
    }

    fn select(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.tab = tab;
        cx.notify();
    }
}

impl Render for EditGame {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let active = Tab::ALL.iter().position(|tab| *tab == self.tab);
        let tabs = Tab::ALL.map(|each| {
            tab(
                each.label(),
                Some(Icon::new(each.icon())),
                each.label(),
                None,
                each == self.tab,
            )
            .on_click(cx.listener(move |this, _, _, cx| this.select(each, cx)))
        });
        let body = match self.tab {
            Tab::Details => self.form.clone().into_any_element(),
            Tab::Art => self.art.clone().into_any_element(),
            Tab::Search => {
                let height = dialog_body_height(px(500.), false, window);
                div()
                    .h(height)
                    .child(self.search.clone())
                    .into_any_element()
            }
        };
        v_flex().gap_4().child(tab_bar(active, tabs)).child(body)
    }
}
