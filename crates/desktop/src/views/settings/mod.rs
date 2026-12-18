//! Preferences, integrations, hidden games and backups, one tab each.
use appearance::ThemeSelect;
use appearance::appearance;
use appearance::theme_select;
use backups::{automatic_backups, written};
use general::updates;
use integrations::Group;
use integrations::INTEGRATIONS;

mod appearance;
mod backups;
mod cache;
mod general;
mod hidden;
mod integrations;

use std::path::PathBuf;

use anyhow::Result;
use gpui_kit::component::{
    h_flex,
    input::{InputEvent, InputState},
    scroll::ScrollableElement as _,
    select::SelectEvent,
    v_flex,
};
use gpui_kit::{prelude::*, *};

use crate::{
    api::runtime,
    config::{self},
    state::{AppState, SettingsTab, notify_error},
    theme::{self, TypeScale as _, color},
    views::{game_form::text_input, profile_settings::ProfileSettings, tiles::PAGE_PADDING},
    widgets::{page_header, panel, section_title},
};

pub struct SettingsView {
    /// Every field of the integrations, by the name of its variable in `.env` files.
    providers: Vec<(&'static str, Entity<InputState>)>,
    steam_country: String,
    saving_providers: bool,
    clearing_cache: Option<crate::images::Cache>,
    cache_revision: usize,
    backing_up: bool,
    restoring: bool,
    /// Finds account games to hide.
    hide_search: Entity<InputState>,
    _hide_search_changed: Subscription,
    themes: Entity<ThemeSelect>,
    _theme_chosen: Subscription,
    profile: Entity<ProfileSettings>,
}

impl SettingsView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hide_search = text_input("", "Buscar um jogo das contas para ocultar", window, cx);
        let themes = theme_select(window, cx);
        let providers = INTEGRATIONS
            .iter()
            .flat_map(|integration| integration.fields)
            .map(|field| {
                let input = cx.new(|cx| {
                    InputState::new(window, cx)
                        .masked(field.secret)
                        .placeholder(field.placeholder)
                });
                (field.name, input)
            })
            .collect();
        // Credential Manager is read off the main thread, and the fields filled when it answers.
        let stored = runtime().spawn_blocking(config::load_providers);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(mut settings) = stored.await else {
                return;
            };
            this.update_in(cx, |this, window, cx| {
                this.steam_country = std::mem::take(&mut settings.steam.country);
                cx.notify();
                for (name, value) in settings.fields_mut() {
                    this.fill(name, value, window, cx);
                }
            })
            .ok();
        })
        .detach();
        Self {
            providers,
            steam_country: String::new(),
            saving_providers: false,
            clearing_cache: None,
            cache_revision: 0,
            backing_up: false,
            restoring: false,
            _hide_search_changed: cx.subscribe(&hide_search, |_, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            hide_search,
            _theme_chosen: cx.subscribe_in(&themes, window, |_, _, event, window, cx| {
                let SelectEvent::Confirm(Some(scheme)) = event else {
                    return;
                };
                let scheme = *scheme;
                configure(window, cx, |config| config.theme = scheme);
                // The theme is chosen with a click on its line of the list, or with the keys while
                // the pointer is still near it.
                let origin = window.mouse_position();
                theme::transition(scheme, origin, window, cx);
            }),
            themes,
            profile: cx.new(|cx| ProfileSettings::new(window, cx)),
        }
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = AppState::get(cx);
        let tab = state.settings_tab;
        let (title, subtitle) = match tab {
            SettingsTab::Profile => ("Perfil", "Seu nome, sua foto e as contas conectadas"),
            SettingsTab::General => ("Geral", "Como o aplicativo se comporta"),
            SettingsTab::Appearance => ("Aparência", "As cores e o que a barra do topo mostra"),
            SettingsTab::Integrations => ("Integrações", "As chaves e contas de cada serviço"),
            SettingsTab::Hidden => (
                "Ocultos das contas",
                "Jogos que você tirou das contas, como se não os tivesse",
            ),
            SettingsTab::Backup => (
                "Backup",
                "Uma cópia de tudo, como voltar a ela, e a lista dos seus jogos",
            ),
        };
        let header = page_header(title, subtitle);
        let (_, t) = crate::motion::changed("panel", tab, crate::motion::NORMAL, window, cx);
        let parts: Vec<AnyElement> = match tab {
            SettingsTab::Profile => vec![self.profile.clone().into_any_element()],
            SettingsTab::General => vec![
                updates(cx).into_any_element(),
                self.covers(cx).into_any_element(),
                self.image_cache(window, cx).into_any_element(),
            ],
            SettingsTab::Appearance => {
                vec![appearance(&self.themes, cx).into_any_element()]
            }
            SettingsTab::Integrations => (self
                .integration_group(Group::Accounts, window, cx)
                .into_iter())
            .chain(self.integration_group(Group::Metadata, window, cx))
            .chain(self.integration_group(Group::Boxes, window, cx))
            .collect(),
            SettingsTab::Hidden => vec![self.hidden_games(cx).into_any_element()],
            SettingsTab::Backup => vec![
                self.backup(cx).into_any_element(),
                written(cx).into_any_element(),
                automatic_backups().into_any_element(),
            ],
        };
        v_flex()
            .size_full()
            .overflow_y_scrollbar()
            // Each tab starts at its top, wherever the last one was left.
            .id(("settings", tab as usize))
            .relative()
            .opacity(t)
            .top(crate::motion::distance(cx, 6.) * (1. - t))
            .child(centered(
                v_flex()
                    .pt_6()
                    .pb_8()
                    .gap_5()
                    .child(header)
                    .child(v_flex().gap_4().children(parts)),
            ))
    }
}

/// Changes the settings kept on this computer and saves them.
fn configure(window: &mut Window, cx: &mut App, change: impl FnOnce(&mut config::Config)) {
    let saved = AppState::global(cx).update(cx, |state, cx| {
        change(&mut state.config);
        cx.notify();
        state.config.save()
    });
    if let Err(error) = saved {
        notify_error(format!("Não foi possível salvar: {error}"), window, cx);
    }
}

/// Opens a folder of the app in the Explorer, creating it when it does not exist yet.
fn open_folder(dir: fn() -> Result<PathBuf>, window: &mut Window, cx: &mut App) {
    let created = cx.background_executor().spawn(async move {
        let dir = dir()?;
        std::fs::create_dir_all(&dir)?;
        anyhow::Ok(dir)
    });
    window
        .spawn(cx, async move |cx| {
            let created = created.await;
            cx.update(|window, cx| match created {
                Ok(dir) => cx.open_with_system(&dir),
                Err(error) => {
                    notify_error(
                        format!("Não foi possível abrir a pasta: {error:#}"),
                        window,
                        cx,
                    );
                }
            })
            .ok();
        })
        .detach();
}

/// A column in the middle of the page, which would be too wide for lines of text.
fn centered(content: Div) -> Div {
    h_flex()
        .flex_none()
        .w_full()
        .justify_center()
        .px(PAGE_PADDING)
        .child(content.flex_1().min_w_0().max_w(px(820.)))
}

fn section(title: &'static str) -> Div {
    panel().flex_none().child(section_title(title))
}

fn setting_row(
    title: impl IntoElement,
    description: impl Into<SharedString>,
    control: impl IntoElement,
) -> Div {
    h_flex()
        .justify_between()
        .gap_6()
        .child(setting_text(title, description).flex_1().min_w_0())
        .child(div().flex_none().child(control))
}

/// What a setting is, and what it does, a step above the lists of the other pages: here it is all
/// there is to read.
fn setting_text(title: impl IntoElement, description: impl Into<SharedString>) -> Div {
    v_flex()
        .gap_0p5()
        .child(
            div()
                .text_step(theme::LEAD)
                .font_weight(FontWeight::MEDIUM)
                .text_color(color(theme::STRONG))
                .child(title),
        )
        .child(
            div()
                .text_step(theme::BODY)
                .text_color(color(theme::MUTED))
                .child(description.into()),
        )
}
