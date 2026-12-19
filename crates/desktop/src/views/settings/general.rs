//! The general tab: updates, covers and the cache of images.

use crate::widgets::Button;
use gpui_kit::component::{Disableable as _, link::Link, switch::Switch};
use gpui_kit::{prelude::*, *};
use uroboros_backend::sync::BoxPhase;

use super::{SettingsView, section, setting_row};
use crate::{
    format,
    state::{AppState, Phase, notify_error},
    update,
    widgets::Glassy as _,
};

impl SettingsView {
    pub(super) fn covers(&self, cx: &App) -> impl IntoElement + use<> {
        let state = AppState::get(cx);
        let ready = state.phase == Phase::Ready;
        let matching = state.matching;
        let without_cover = state
            .library
            .games
            .iter()
            .filter(|game| game.data.cover_url.is_none())
            .count();
        let covers = match matching {
            Some(progress) => setting_row(
                "Buscando capas",
                format!(
                    "{} de {} verificados, {} encontradas",
                    progress.done, progress.total, progress.matched
                ),
                Button::new("stop-matching")
                    .glassy()
                    .label("Parar")
                    .on_click(|_, _, cx| {
                        AppState::global(cx).update(cx, |state, cx| state.stop_matching(cx));
                    }),
            ),
            None => setting_row(
                "Buscar capas que faltam",
                format!(
                    "{} sem capa. Só preenche quando o título bate sem dúvida.",
                    format::count(without_cover, "jogo", "jogos")
                ),
                Button::new("match-covers")
                    .glassy()
                    .label("Buscar capas")
                    .disabled(!ready || without_cover == 0)
                    .on_click(|_, _, cx| {
                        AppState::global(cx).update(cx, |state, cx| state.match_missing_covers(cx));
                    }),
            ),
        };
        let about = match &state.box_index.phase {
            BoxPhase::Downloading { received, total } => match total {
                Some(total) => format!("Baixando índice do LaunchBox · {} de {}", format::bytes(*received), format::bytes(*total)),
                None => format!("Baixando índice do LaunchBox · {} recebidos", format::bytes(*received)),
            },
            BoxPhase::Reading => "Lendo o arquivo do LaunchBox…".into(),
            BoxPhase::Writing => "Salvando o índice do LaunchBox…".into(),
            BoxPhase::Failed { .. } => "Falha ao atualizar o índice. Veja os detalhes em Integrações.".into(),
            _ if state.config.show_3d_boxes => "Veja caixas, discos e cartuchos na página do jogo. As imagens são baixadas conforme o uso.".into(),
            _ => "O primeiro download do índice do LaunchBox passa de 100 MB. As imagens são baixadas conforme o uso.".into(),
        };
        section("Capas").child(covers).child(setting_row(
            "Visualização 3D",
            about,
            boxes_switch(cx),
        )).child(setting_row(
            "Mostrar capas explícitas",
            "Quando desligado, capas marcadas como sexuais ou violentas pela fonte aparecem borradas, e as imagens da loja assim ficam de fora.",
            Switch::new("explicit")
                .checked(state.config.show_explicit_covers)
                .on_click(|checked, window, cx| {
                    let checked = *checked;
                    let saved = AppState::global(cx).update(cx, |state, cx| {
                        state.config.show_explicit_covers = checked;
                        cx.notify();
                        state.config.save()
                    });
                    if let Err(error) = saved {
                        notify_error(format!("Não foi possível salvar: {error}"), window, cx);
                    }
                }),
        ))
    }
}

pub(super) fn boxes_switch(cx: &App) -> Switch {
    Switch::new("show-3d-boxes")
        .checked(AppState::get(cx).config.show_3d_boxes)
        .on_click(|checked, window, cx| {
            let saved =
                AppState::global(cx).update(cx, |state, cx| state.set_boxes_enabled(*checked, cx));
            if let Err(error) = saved {
                notify_error(format!("Não foi possível salvar: {error}"), window, cx);
            }
        })
}

pub(super) fn updates(cx: &App) -> Div {
    let phase = update::phase(cx);
    let version = format!("Versão {}.", update::VERSION);
    if phase == update::Phase::NotInstalled {
        let description = format!(
            "{version} Esta cópia não foi instalada, então não se atualiza sozinha. O instalador está nas versões publicadas."
        );
        return section("Atualizações").child(setting_row(
            "Uroboros",
            description,
            Link::new("releases")
                .href(update::RELEASES)
                .child("Ver versões"),
        ));
    }
    let status = match &phase {
        update::Phase::NotInstalled | update::Phase::Idle => version,
        update::Phase::Checking => format!("{version} Procurando uma mais nova…"),
        update::Phase::Downloading(percent) => {
            format!("{version} Baixando a mais nova: {percent}%.")
        }
        update::Phase::UpToDate => format!("{version} É a mais nova."),
        update::Phase::Ready(new) => {
            format!("{version} A {new} já foi baixada e entra quando o Uroboros fechar.")
        }
        update::Phase::Failed(error) => format!("{version} Não deu para atualizar: {error}"),
    };
    let is_busy = matches!(
        phase,
        update::Phase::Checking | update::Phase::Downloading(_)
    );
    let action = if matches!(phase, update::Phase::Ready(_)) {
        Button::new("restart-updated")
            .accented()
            .label("Reiniciar agora")
            .on_click(|_, _, cx| update::restart(cx))
    } else {
        Button::new("check-updates")
            .glassy()
            .label("Procurar agora")
            .loading(is_busy)
            .on_click(|_, _, cx| update::check_now(cx))
    };
    section("Atualizações")
        .child(setting_row("Uroboros", status, action))
        .child(setting_row(
            "Atualizar sozinho",
            "Baixa a versão nova enquanto o Uroboros está aberto e instala quando ele fecha.",
            Switch::new("automatic-updates")
                .checked(!AppState::get(cx).config.manual_updates)
                .on_click(|checked, window, cx| {
                    let manual_updates = !*checked;
                    let saved = AppState::global(cx).update(cx, |state, cx| {
                        state.config.manual_updates = manual_updates;
                        cx.notify();
                        state.config.save()
                    });
                    if let Err(error) = saved {
                        notify_error(format!("Não foi possível salvar: {error}"), window, cx);
                    }
                }),
        ))
}
