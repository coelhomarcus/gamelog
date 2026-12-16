//! The general tab: updates, covers and the cache of images.

use gpui_kit::component::{
    Disableable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    link::Link,
    switch::Switch,
};
use gpui_kit::{prelude::*, *};

use super::{SettingsView, section, setting_row};
use crate::{
    api::runtime,
    format, images,
    state::{AppState, Phase, notify_error},
    theme::{self},
    toast, update,
    widgets::{Soft as _, placeholder},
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
                    .soft()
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
                    .soft()
                    .label("Buscar capas")
                    .disabled(!ready || without_cover == 0)
                    .on_click(|_, _, cx| {
                        AppState::global(cx).update(cx, |state, cx| state.match_missing_covers(cx));
                    }),
            ),
        };
        section("Capas").child(covers).child(setting_row(
            "Mostrar capas explícitas",
            "Quando desligado, capas marcadas como sexuais ou violentas pela fonte aparecem borradas, e as screenshots assim ficam de fora.",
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

    pub(super) fn image_cache(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        // Measure on each visit and again after clearing, even when a file was in use.
        let size = window.use_keyed_state(("cache-size", self.cache_revision), cx, |_, cx| {
            let request = runtime().spawn_blocking(images::cache_size);
            cx.spawn(async move |this, cx| {
                let label = match request.await {
                    Ok(Ok(bytes)) => format!("{} em disco", format::bytes(bytes)),
                    _ => "Tamanho indisponível".into(),
                };
                this.update(cx, |size, cx| {
                    *size = Some(label);
                    cx.notify();
                })
                .ok();
            })
            .detach();
            None::<String>
        });
        let size = match size.read(cx) {
            Some(label) => div().child(label.clone()).into_any_element(),
            None => h_flex()
                .h(theme::LEAD.line)
                .child(placeholder().w(px(115.)).h(px(12.)))
                .into_any_element(),
        };
        section("Cache de imagens").child(setting_row(
            size,
            "As imagens são baixadas de novo quando aparecem na tela.",
            Button::new("clear-image-cache")
                .soft()
                .label("Limpar")
                .disabled(self.clearing_cache)
                .loading(self.clearing_cache)
                .on_click(cx.listener(|this, _, window, cx| this.clear_image_cache(window, cx))),
        ))
    }

    fn clear_image_cache(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.clearing_cache {
            return;
        }
        self.clearing_cache = true;
        cx.notify();
        let request = runtime().spawn_blocking(images::clear_cache);
        cx.spawn_in(window, async move |this, cx| {
            let result = request
                .await
                .map_err(anyhow::Error::from)
                .and_then(|result| result);
            this.update_in(cx, |this, window, cx| {
                this.clearing_cache = false;
                this.cache_revision += 1;
                images::release_all(cx);
                images::forget_failures(cx);
                cx.notify();
                match result {
                    Ok(()) => toast::success("Cache de imagens limpo", window, cx),
                    Err(error) => notify_error(
                        format!("Não foi possível limpar todo o cache de imagens: {error:#}"),
                        window,
                        cx,
                    ),
                }
            })
            .ok();
        })
        .detach();
    }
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
            .primary()
            .label("Reiniciar agora")
            .on_click(|_, _, cx| update::restart(cx))
    } else {
        Button::new("check-updates")
            .soft()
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
