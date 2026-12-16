//! What the user changes in the catalogue and the accounts, with its toasts.

use gpui_kit::{App, SharedString, Window};
use uroboros_shared::{AddPlatformGame, HidePlatformGame, LogoPlace, Platform, PlatformGame};

use super::{AppState, flatten, notify_error};
use crate::{
    api::{Api, ApiError, ApiResult, Subject},
    edit::{Edit, IntoEdits},
    format, toast,
};

/// Sends a request, then runs `done` in the window. Failures become a notification.
pub fn submit<T, F>(
    window: &mut Window,
    cx: &mut App,
    request: impl FnOnce(Api) -> F,
    done: impl FnOnce(ApiResult<T>, &mut Window, &mut App) + 'static,
) where
    T: Send + 'static,
    F: Future<Output = ApiResult<T>> + Send + 'static,
{
    let Some(api) = AppState::get(cx).api() else {
        notify_error("O catálogo ainda não abriu.", window, cx);
        return;
    };
    let request = api.spawn(request);
    window
        .spawn(cx, async move |cx| {
            let result = flatten(request.await);
            cx.update(|window, cx| {
                if let Err(error) = &result {
                    notify_error(error.to_string(), window, cx);
                }
                done(result, window, cx);
            })
            .ok();
        })
        .detach();
}

/// [`submit`] for changes to the library: applies what the server answered to the copy in memory
/// and shows `message` on success.
pub fn change<T, F>(
    window: &mut Window,
    cx: &mut App,
    message: impl Into<SharedString>,
    request: impl FnOnce(Api) -> F,
) where
    T: IntoEdits + Send + 'static,
    F: Future<Output = ApiResult<T>> + Send + 'static,
{
    let message = message.into();
    submit(window, cx, request, move |result, window, cx| {
        if let Ok(changed) = result {
            toast::success(message, window, cx);
            AppState::global(cx).update(cx, |state, cx| state.apply(changed.into_edits(), cx));
        }
    });
}

/// Keeps where the user put the logo of a game. The page shows it as it was being placed until it
/// is saved, so that it does not jump back for a moment.
pub fn save_logo_place(subject: Subject, place: LogoPlace, window: &mut Window, cx: &mut App) {
    // The usual place is no choice.
    let place = (place != LogoPlace::default()).then_some(place);
    let state = AppState::get(cx);
    let finish = |result: ApiResult<Edit>, window: &mut Window, cx: &mut App| {
        if let Ok(edit) = result {
            toast::success("Logotipo ajustado", window, cx);
            AppState::global(cx).update(cx, |state, cx| {
                state.placing_logo = None;
                state.apply(vec![edit], cx);
            });
        }
    };
    match subject {
        Subject::Game(id) => {
            let Some(mut input) = state.game(id).map(|game| game.data.clone()) else {
                return;
            };
            input.logo_place = place;
            submit(
                window,
                cx,
                move |api| async move { api.update_game(id, input).await.map(Edit::Game) },
                finish,
            );
        }
        // Only a game of the catalogue has a page, and a logo to place.
        Subject::Account(..) => {}
    }
}

/// Adds an account game to the catalogue, as a new game linked to it.
pub fn add_to_catalogue(request: AddPlatformGame, window: &mut Window, cx: &mut App) {
    change(window, cx, "Catálogo atualizado", move |api| async move {
        let platform = request.platform;
        let external_id = request.external_id.clone();
        let game = api.add_platform_game(request).await?;
        let linked = Edit::Linked {
            platform,
            external_id,
            game_id: game.id,
        };
        Ok(vec![Edit::Game(game), linked])
    });
}

/// Syncs one account, tells how it went and reloads the library. `done` runs either way.
pub fn sync_account(
    platform: Platform,
    window: &mut Window,
    cx: &mut App,
    done: impl FnOnce(&mut App) + 'static,
) {
    submit(
        window,
        cx,
        move |api| api.sync_platform(platform),
        move |result, window, cx| {
            done(cx);
            if let Ok(report) = &result {
                let message = format!(
                    "{}: {}",
                    format::platform(platform),
                    format::count(report.total, "jogo encontrado", "jogos encontrados")
                );
                toast::success(message, window, cx);
                if let Some(error) = &report.wishlist_error {
                    let message = match platform {
                        Platform::Steam => "A lista de desejos da Steam não foi atualizada. Confira se o perfil e os detalhes dos jogos estão públicos.".into(),
                        _ => format!("A wishlist não foi atualizada. {error}"),
                    };
                    toast::warning(message, window, cx);
                }
                if let Some(error) = &report.family_error {
                    let message =
                        format!("Os jogos da Família Steam não foram atualizados. {error}");
                    toast::warning(message, window, cx);
                }
                AppState::global(cx).update(cx, |state, cx| state.reload(cx));
            } else if platform == Platform::Playstation
                && matches!(result, Err(ApiError::Upstream(_)))
            {
                // The server may have just learned that the PlayStation sign-in expired.
                AppState::global(cx).update(cx, |state, cx| state.reload(cx));
            }
        },
    );
}

/// [`sync_account`] for every account the server can sync.
pub fn sync_accounts(window: &mut Window, cx: &mut App) {
    let state = AppState::get(cx);
    let platforms: Vec<_> = Platform::ALL
        .into_iter()
        .filter(|&platform| state.is_configured(platform))
        .collect();
    if platforms.is_empty() {
        notify_error("Nenhuma conta está conectada.", window, cx);
        return;
    }
    for platform in platforms {
        sync_account(platform, window, cx, |_| {});
    }
}

/// Hides an account game from its account, or brings it back.
pub fn set_hidden(game: &PlatformGame, hidden: bool, window: &mut Window, cx: &mut App) {
    let request = HidePlatformGame {
        platform: game.platform,
        external_id: game.external_id.clone(),
        hidden,
    };
    let game = game.clone();
    let request = move |api: Api| async move { api.hide_platform_game(request).await };
    submit(window, cx, request, move |result, window, cx| {
        let Ok(changed) = result else { return };
        AppState::global(cx).update(cx, |state, cx| state.apply(changed.into_edits(), cx));
        if !hidden {
            return toast::success(format!("{} voltou a aparecer.", game.name), window, cx);
        }
        let message = format!(
            "{} foi ocultado da conta. Ele fica em Configurações > Ocultos das contas.",
            game.name
        );
        // A hidden game leaves the list, so undoing is the quick way to get it back.
        let shown = game.clone();
        let undo = move |window: &mut Window, cx: &mut App| set_hidden(&shown, false, window, cx);
        toast::success_with_undo(message, undo, window, cx);
    });
}

/// Brings back every game hidden from its account, with one message for them all. Should one fail,
/// those shown before it are still shown.
pub fn show_all_hidden(games: Vec<PlatformGame>, window: &mut Window, cx: &mut App) {
    let request = move |api: Api| async move {
        let mut shown = Vec::new();
        for game in games {
            let request = HidePlatformGame {
                platform: game.platform,
                external_id: game.external_id,
                hidden: false,
            };
            match api.hide_platform_game(request).await {
                Ok(game) => shown.push(game),
                Err(error) => return Ok((shown, Some(error.to_string()))),
            }
        }
        Ok((shown, None))
    };
    submit(window, cx, request, move |result, window, cx| {
        let Ok((shown, failed)) = result else { return };
        let count = shown.len();
        AppState::global(cx).update(cx, |state, cx| {
            for game in shown {
                state.apply(game.into_edits(), cx);
            }
        });
        match failed {
            Some(error) => notify_error(error, window, cx),
            None if count == 1 => toast::success("1 jogo voltou a aparecer.", window, cx),
            None => toast::success(format!("{count} jogos voltaram a aparecer."), window, cx),
        }
    });
}
