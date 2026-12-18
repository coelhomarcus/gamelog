//! The collections the user makes, such as "Soulslike" or "Jogos de infância": naming them, putting
//! games in and out of them from the menu of a game, and taking them away. The diary shows the games
//! of one as a wall of covers.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{WindowExt as _, input::Input, v_flex};
use gpui_kit::{prelude::*, *};
use uroboros_shared::Collection;

use crate::{
    edit::Edit,
    menu::{Menu, MenuItem},
    state::{AppState, change},
    theme,
    views::game_form::text_input,
    widgets::{confirm_removal, dialog_title, field, form_footer, open_form_dialog},
};

/// Asks for the name of a new collection, or another for `renamed`. A new one made from the menu of
/// a game gets that game, `with`, at once.
pub fn name_dialog(
    renamed: Option<&Collection>,
    with: Option<i64>,
    window: &mut Window,
    cx: &mut App,
) {
    let before = renamed.map(|collection| collection.name.clone());
    let id = renamed.map(|collection| collection.id);
    let input = text_input(
        before.as_deref().unwrap_or_default(),
        "Soulslike, Jogos de infância, Exclusivos…",
        window,
        cx,
    );
    let save = Rc::new({
        let input = input.clone();
        move |window: &mut Window, cx: &mut App| {
            let name = input.read(cx).value().trim().to_owned();
            if name.is_empty() {
                return;
            }
            window.close_dialog(cx);
            match id {
                Some(id) => change(window, cx, "Coleção renomeada", move |api| async move {
                    api.rename_collection(id, name).await
                }),
                None => change(window, cx, "Coleção criada", move |api| async move {
                    let made = api.create_collection(name).await?;
                    let made = match with {
                        Some(game) => api.add_to_collection(made.id, game).await?,
                        None => made,
                    };
                    Ok(Edit::from(made))
                }),
            }
        }
    });
    let typed = input.clone();
    let is_dirty = move |cx: &App| {
        let value = typed.read(cx).value();
        value.trim() != before.as_deref().unwrap_or_default()
    };
    let focus = input.clone();
    open_form_dialog(window, cx, is_dirty, move |dialog, _, _| {
        let (on_ok, on_save) = (save.clone(), save.clone());
        let title = match id {
            Some(_) => "Renomear coleção",
            None => "Nova coleção",
        };
        dialog
            .title(dialog_title(title, None))
            .w(theme::DIALOG_SM)
            .centered()
            .on_ok(move |_, window, cx| {
                on_ok(window, cx);
                false
            })
            .footer(form_footer(None, "Salvar", false, move |window, cx| {
                on_save(window, cx)
            }))
            .child(v_flex().child(field("Nome", Input::new(&input))))
    });
    window.defer(cx, move |window, cx| {
        focus.update(cx, |input, cx| input.focus(window, cx));
    });
}

/// The collections, each checked when `game` is in it, and the way to make another with it.
pub fn game_menu(game: i64, cx: &App) -> Menu {
    let collections = &AppState::get(cx).library.collections;
    let menu = collections
        .iter()
        .fold(Menu::new().min_w(px(220.)), |menu, collection| {
            let (id, is_in) = (collection.id, collection.game_ids.contains(&game));
            menu.item(
                MenuItem::new(collection.name.clone(), IconName::Folder)
                    .checked(is_in)
                    .on_click(move |window, cx| toggle(id, game, !is_in, window, cx)),
            )
        });
    menu.when(!collections.is_empty(), Menu::separator).item(
        MenuItem::new("Nova coleção…", IconName::Plus)
            .on_click(move |window, cx| name_dialog(None, Some(game), window, cx)),
    )
}

fn toggle(collection: i64, game: i64, put_in: bool, window: &mut Window, cx: &mut App) {
    if put_in {
        change(window, cx, "Adicionado à coleção", move |api| async move {
            api.add_to_collection(collection, game).await
        });
    } else {
        change(window, cx, "Tirado da coleção", move |api| async move {
            api.remove_from_collection(collection, game).await
        });
    }
}

/// Asks first: the collection goes, and its games stay in the catalogue.
pub fn remove(collection: &Collection, window: &mut Window, cx: &mut App) {
    let id = collection.id;
    confirm_removal(
        format!("Remover a coleção {}?", collection.name),
        "Os jogos dela continuam no catálogo.",
        window,
        cx,
        move |window, cx| {
            change(window, cx, "Coleção removida", move |api| async move {
                api.delete_collection(id)
                    .await
                    .map(|()| Edit::CollectionRemoved(id))
            });
        },
    );
}
