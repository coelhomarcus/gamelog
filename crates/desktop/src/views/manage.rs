//! What can be done to a game now and then, gathered in one menu so that its page stays about the
//! game: a gear beside the title opens it, and a right click on the game elsewhere has it too.

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Selectable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{Game, LogoPlace, Platform, PlatformGame};

use crate::{
    api::Subject,
    edit::Edit,
    format,
    menu::{Dropdown, Menu, MenuItem},
    nav::Owned,
    owned,
    state::{AppState, change, put_on_desktop, set_hidden, show_in_folder, uninstall_from_steam},
    theme,
    views::{
        game_form::GameForm, game_form::text_input, launch_dialog::LaunchDialog, link::LinkDialog,
        personalize::Personalize, search_panel::SearchPanel,
    },
    widgets::{confirm_removal, dialog_body_height, dialog_title, icon_only},
};

/// Side of the gear, that of every control.
const GEAR: f32 = 28.;

/// The gear of a page. `items` are read when the menu opens.
pub fn gear(items: impl Fn(Menu, &App) -> Menu + 'static) -> impl IntoElement {
    Dropdown::new(
        "manage",
        |is_open| {
            square(Button::new("manage"), IconName::Settings)
                .tooltip("Gerenciar")
                .selected(is_open)
        },
        move |_, cx| items(Menu::new().min_w(px(240.)), cx),
    )
    .anchor(Anchor::TopRight)
}

/// A button of the line of a page, as large as its gear.
pub fn square(button: Button, icon: IconName) -> Button {
    icon_only(button.secondary(), icon, GEAR)
}

/// For the game whose page is open, when it shows a logo that can be placed.
fn logo_item(subject: Subject, place: Option<LogoPlace>, cx: &App) -> Option<MenuItem> {
    let state = AppState::get(cx);
    (state.page_subject() == Some(subject) && state.page_logo().is_some()).then(|| {
        item("Ajustar logotipo", IconName::Move)
            .on_click(move |_, cx| AppState::place_logo(place.unwrap_or_default(), cx))
    })
}

/// For a game of the catalogue.
pub fn game_items(menu: Menu, game: &Game, cx: &App) -> Menu {
    let id = game.id;
    let data = &game.data;
    let (edit, metadata) = (data.clone(), game.clone());
    let title = data.title.clone();
    // Also when only the linked account knows it.
    let steam = AppState::get(cx).steam_app_of(id).map(|id| id.to_string());
    let pages = [
        steam.and_then(|id| store_page(Platform::Steam, &id)),
        (data.vndb_id.as_ref()).and_then(|id| store_page(Platform::Vndb, id)),
    ];
    let has_pages = pages.iter().any(Option::is_some);
    let menu = menu
        .item(
            item("Editar", IconName::Pencil)
                .on_click(move |window, cx| GameForm::open_edit(id, edit.clone(), window, cx)),
        )
        .item(
            item("Personalizar", IconName::Image)
                .on_click(move |window, cx| Personalize::open_game(id, window, cx)),
        )
        .when_some(
            logo_item(Subject::Game(id), data.logo_place, cx),
            Menu::item,
        )
        .item(
            item("Buscar informações", IconName::Database)
                .on_click(move |window, cx| open_metadata_search(metadata.clone(), window, cx)),
        )
        .item(
            item("Inicialização", IconName::Play)
                .on_click(move |window, cx| LaunchDialog::open(id, window, cx)),
        )
        .separator();
    let state = AppState::get(cx);
    let menu = menu
        .when_some(state.place_of(id), |menu, path| {
            menu.item(folder_item(path))
        })
        .when(state.can_play(id), |menu| {
            menu.item(
                item("Criar atalho na área de trabalho", IconName::MonitorDown)
                    .on_click(move |window, cx| put_on_desktop(id, window, cx)),
            )
        })
        .when(has_pages, Menu::separator);
    let uninstall =
        (state.installed_of(id)).map(|installed| uninstall_item(installed.app_id, &title));
    (pages.into_iter().flatten())
        .fold(menu, Menu::item)
        .separator()
        .when_some(uninstall, Menu::item)
        .item(
            item("Remover do catálogo", IconName::Trash)
                .on_click(move |window, cx| remove(id, &title, window, cx)),
        )
}

/// For a game only an account has.
pub fn account_items(menu: Menu, game: &PlatformGame, cx: &App) -> Menu {
    let (link, hide) = (game.clone(), game.clone());
    let subject = Subject::Account(game.platform, game.external_id.clone());
    let logo = logo_item(subject, game.artwork.logo_place, cx);
    let menu = menu.when_some(artwork_item(game), Menu::item);
    let menu = menu.when_some(logo, Menu::item).item(
        item("Já está no Diário…", IconName::Link)
            .on_click(move |window, cx| LinkDialog::open(link.clone(), window, cx)),
    );
    let menu = installed_items(menu, game, cx).when_some(
        store_page(game.platform, &game.external_id),
        |menu, page| menu.separator().item(page),
    );
    menu.separator().item(
        item("Ocultar da conta", IconName::EyeOff)
            .on_click(move |window, cx| set_hidden(&hide, true, window, cx)),
    )
}

/// Only for the games the library shows: elsewhere an account game keeps the art of its store.
pub fn artwork_item(game: &PlatformGame) -> Option<MenuItem> {
    owned::owned_of(game)?;
    let game = game.clone();
    Some(
        item("Personalizar", IconName::Image)
            .on_click(move |window, cx| Personalize::open_account(&game, window, cx)),
    )
}

/// For a game only an account has, when it is on this computer.
pub fn installed_items(menu: Menu, game: &PlatformGame, cx: &App) -> Menu {
    let state = AppState::get(cx);
    match owned::owned_of(game) {
        Some(Owned::Steam(app)) => menu.when_some(state.installed.get(&app), |menu, installed| {
            menu.separator()
                .item(folder_item(installed.dir.clone()))
                .item(uninstall_item(app, &game.name))
        }),
        Some(Owned::Jast(_)) => {
            let item = state.downloads.game_of(&game.external_id);
            menu.when_some(item, |menu, item| {
                menu.separator().item(folder_item(item.dir.clone()))
            })
        }
        Some(Owned::Game(_)) | None => menu,
    }
}

fn folder_item(path: PathBuf) -> MenuItem {
    item("Abrir pasta do jogo", IconName::FolderOpen)
        .on_click(move |window, cx| show_in_folder(path.clone(), window, cx))
}

fn uninstall_item(app_id: i64, name: &str) -> MenuItem {
    let name = name.to_owned();
    item("Desinstalar pela Steam", IconName::HardDrive)
        .on_click(move |window, cx| uninstall_from_steam(app_id, &name, window, cx))
}

fn item(label: &'static str, icon: IconName) -> MenuItem {
    MenuItem::new(label).icon(icon)
}

fn store_page(platform: Platform, id: &str) -> Option<MenuItem> {
    let (label, url) = match platform {
        Platform::Steam => (
            "Abrir na Steam",
            format!("https://store.steampowered.com/app/{id}"),
        ),
        Platform::Vndb => ("Abrir no VNDB", format!("https://vndb.org/{id}")),
        Platform::Playstation | Platform::Jast => return None,
    };
    Some(item(label, IconName::ExternalLink).on_click(move |_, cx| cx.open_url(&url)))
}

/// Replaces the metadata of `game` with a result the user picks. The title stays.
fn open_metadata_search(game: Game, window: &mut Window, cx: &mut App) {
    let query = game.data.title.clone();
    let query = text_input(&query, "Título do jogo ou da visual novel", window, cx);
    let panel = cx.new(|cx| {
        SearchPanel::new(
            query,
            "Usar este",
            move |result, window, cx| {
                let mut input = game.data.clone();
                result.apply_to(&mut input);
                let id = game.id;
                window.close_dialog(cx);
                change(
                    window,
                    cx,
                    "Informações atualizadas",
                    move |api| async move { api.update_game(id, input).await },
                );
            },
            cx,
        )
    });
    crate::widgets::open_dialog(window, cx, move |dialog, window, _| {
        let height = dialog_body_height(px(540.), false, window);
        dialog
            .title(dialog_title("Buscar informações", None))
            .w(theme::DIALOG_LG)
            .centered()
            // Enter searches, so it must not close the dialog as it does by default.
            .on_ok(|_, _, _| false)
            .child(div().h(height).child(panel.clone()))
    });
}

fn remove(id: i64, title: &str, window: &mut Window, cx: &mut App) {
    let finished = AppState::get(cx).finished_of(id).count();
    let description = if finished == 0 {
        "O jogo sai do catálogo. Não dá para desfazer.".to_owned()
    } else {
        format!(
            "O jogo sai do catálogo, junto com {}. Não dá para desfazer.",
            format::count(finished, "registro de zerado", "registros de zerado")
        )
    };
    confirm_removal(
        format!("Remover {title}?"),
        description,
        window,
        cx,
        move |window, cx| {
            AppState::leave_game(id, cx);
            change(window, cx, "Jogo removido", move |api| async move {
                api.delete_game(id).await.map(|()| Edit::GameRemoved(id))
            });
        },
    );
}
