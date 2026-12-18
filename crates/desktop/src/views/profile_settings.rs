//! The tab of the profile in the settings: its name, its picture and the accounts it gathers.

use crate::widgets::Button;
use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Disableable as _, h_flex,
    input::{Input, InputEvent, InputState},
    v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::Platform;

use crate::{
    api::runtime,
    format,
    profile::{self, Picture},
    state::{AppState, SettingsTab, notify_error},
    theme::{self, TypeScale as _, color},
    views::game_form::text_input,
    widgets::{Glassy as _, account_logo, panel, platform_icon, profile_picture, section_title},
};

const PICTURE: Pixels = px(96.);

pub struct ProfileSettings {
    name: Entity<InputState>,
    bio: Entity<InputState>,
    /// What the field shows while empty, so it is only set again when the accounts change it.
    placeholder: SharedString,
    _name_changed: Subscription,
    _bio_changed: Subscription,
}

impl ProfileSettings {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let current = profile::current(&AppState::get(cx).config);
        let name = text_input(&current.name, "", window, cx);
        let bio = text_input(
            &current.bio,
            "Escreva um pouco sobre você ou seus jogos favoritos",
            window,
            cx,
        );
        Self {
            _bio_changed: cx.subscribe_in(&bio, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    let value = this.bio.read(cx).value().trim().to_owned();
                    if profile::current(&AppState::get(cx).config).bio != value {
                        change(window, cx, |p| p.bio = value);
                    }
                }
            }),
            bio,
            _name_changed: cx.subscribe_in(&name, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    this.save_name(window, cx);
                }
            }),
            name,
            placeholder: SharedString::default(),
        }
    }

    fn save_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().trim().to_owned();
        if profile::current(&AppState::get(cx).config).name == name {
            return;
        }
        change(window, cx, move |profile| profile.name = name);
    }

    fn choose_picture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Escolher".into()),
        });
        let previous = match profile::current(&AppState::get(cx).config).picture {
            Picture::File(path) => Some(path),
            Picture::Automatic | Picture::Account(_) => None,
        };
        cx.spawn_in(window, async move |_, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(source) = paths.into_iter().next() else {
                return;
            };
            let kept = runtime()
                .spawn_blocking(move || profile::keep_picture(&source, previous.as_deref()))
                .await;
            cx.update(|window, cx| match kept {
                Ok(Ok(path)) => change(window, cx, |profile| profile.picture = Picture::File(path)),
                Ok(Err(error)) => {
                    notify_error(
                        format!("Não foi possível usar a imagem: {error}"),
                        window,
                        cx,
                    );
                }
                Err(error) => notify_error(error.to_string(), window, cx),
            })
            .ok();
        })
        .detach();
    }
}

/// Changes the profile and saves the config.
pub(super) fn change(window: &mut Window, cx: &mut App, edit: impl FnOnce(&mut profile::Profile)) {
    let saved = AppState::global(cx).update(cx, |state, cx| {
        let mut next = state.config.clone();
        profile::update(&mut next, edit);
        next.save().map(|()| {
            state.config = next;
            cx.notify();
        })
    });
    if let Err(error) = saved {
        notify_error(format!("Não foi possível salvar: {error}"), window, cx);
    }
}

/// A picture the user chose stays on this computer, so picking another leaves it behind.
fn forget_file(picture: &Picture) -> Option<PathBuf> {
    match picture {
        Picture::File(path) => Some(path.clone()),
        Picture::Automatic | Picture::Account(_) => None,
    }
}

impl Render for ProfileSettings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = AppState::get(cx);
        let current = profile::current(&state.config);
        let accounts = profile::accounts(&current, &state.profiles).to_vec();
        let configured: Vec<Platform> = (Platform::ALL.into_iter())
            .filter(|platform| state.is_configured(*platform))
            .collect();
        let shown = profile::shown(&current, &accounts);
        // The name the profile has when the field is left empty.
        let automatic = profile::shown(
            &profile::Profile {
                name: String::new(),
                ..current.clone()
            },
            &accounts,
        )
        .name;
        if self.placeholder != automatic {
            self.placeholder = automatic.into();
            let placeholder = self.placeholder.clone();
            self.name.update(cx, |input, cx| {
                input.set_placeholder(placeholder, window, cx);
            });
        }
        let picture = div()
            .flex_none()
            .size(PICTURE)
            .child(profile_picture(&shown, cx));
        let from_accounts = accounts
            .iter()
            .filter(|account| account.avatar_url.is_some())
            .map(|account| {
                let platform = account.platform;
                let chosen = current.picture == Picture::Account(platform);
                let old = forget_file(&current.picture);
                Button::new(("use-account", platform as usize))
                    .glassy()
                    .child(platform_icon(platform).size_4())
                    .label(format!("Usar a da {}", format::platform(platform)))
                    .disabled(chosen)
                    .on_click(move |_, window, cx| {
                        if let Some(old) = old.clone() {
                            runtime().spawn_blocking(move || std::fs::remove_file(old).ok());
                        }
                        change(window, cx, |profile| {
                            profile.picture = Picture::Account(platform);
                        });
                    })
            })
            .collect::<Vec<_>>();
        let is_automatic = current.picture == Picture::Automatic;
        let old = forget_file(&current.picture);
        let identity = h_flex().items_start().gap_5().child(picture).child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_4()
                .child(
                    v_flex()
                        .gap_1p5()
                        .child(div().text_step(theme::CAPTION).child("Nome"))
                        .child(Input::new(&self.name))
                        .child(
                            div()
                                .text_step(theme::LABEL)
                                .text_color(color(theme::MUTED))
                                .child("Vazio, fica o nome da primeira conta conectada."),
                        ),
                )
                .child(
                    v_flex()
                        .gap_1p5()
                        .child(div().text_step(theme::CAPTION).child("Bio"))
                        .child(Input::new(&self.bio)),
                )
                .child(
                    v_flex()
                        .gap_1p5()
                        .child(div().text_step(theme::CAPTION).child("Foto"))
                        .child(
                            h_flex()
                                .flex_wrap()
                                .gap_2()
                                .child(
                                    Button::new("choose-picture")
                                        .glassy()
                                        .icon(IconName::Image)
                                        .label("Escolher imagem…")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.choose_picture(window, cx);
                                        })),
                                )
                                .children(from_accounts)
                                .child(
                                    Button::new("automatic-picture")
                                        .glassy()
                                        .label("Automática")
                                        .disabled(is_automatic)
                                        .on_click(move |_, window, cx| {
                                            if let Some(old) = old.clone() {
                                                runtime().spawn_blocking(move || {
                                                    std::fs::remove_file(old).ok()
                                                });
                                            }
                                            change(window, cx, |profile| {
                                                profile.picture = Picture::Automatic;
                                            });
                                        }),
                                ),
                        ),
                ),
        );
        let rows: Vec<AnyElement> = Platform::ALL
            .into_iter()
            .filter(|platform| configured.contains(platform))
            .map(|platform| {
                let account = accounts.iter().find(|account| account.platform == platform);
                let face = account_logo(platform);
                h_flex()
                    .gap_3()
                    .py_1()
                    .child(div().flex_none().size(px(32.)).child(face))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div().truncate().child(
                                    account
                                        .map_or("Conectada", |account| &account.name)
                                        .to_owned(),
                                ),
                            )
                            .child(
                                div()
                                    .text_step(theme::LABEL)
                                    .text_color(color(theme::MUTED))
                                    .child(format::platform(platform)),
                            ),
                    )
                    .child(
                        platform_icon(platform)
                            .size_4()
                            .text_color(color(theme::MUTED)),
                    )
                    .into_any_element()
            })
            .collect();
        let has_accounts = !rows.is_empty();
        v_flex()
            .gap_4()
            .child(
                panel()
                    .flex_none()
                    .child(section_title("Perfil"))
                    .child(div().text_step(theme::CAPTION).text_color(color(theme::MUTED)).child(
                        "Como você aparece no Uroboros, como na janela dos amigos, no lugar \
                                 do nome de cada loja.",
                    ))
                    .child(identity),
            )
            .child(
                panel()
                    .flex_none()
                    .child(
                        h_flex()
                            .justify_between()
                            .child(section_title("Contas do perfil"))
                            .child(
                                Button::new("manage-accounts")
                                    .glassy()
                                    .icon(IconName::Plug)
                                    .label("Gerenciar")
                                    .on_click(|_, _, cx| {
                                        AppState::open_settings(SettingsTab::Integrations, cx);
                                    }),
                            ),
                    )
                    .when(!has_accounts, |this| {
                        this.child(
                            div()
                                .text_step(theme::CAPTION)
                                .text_color(color(theme::MUTED))
                                .child("Nenhuma conta conectada. Conecte em Integrações."),
                        )
                    })
                    .children(rows),
            )
    }
}
