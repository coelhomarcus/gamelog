//! Preferences, integrations, hidden games and backups, one tab each.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context as _, Result, bail};
use chrono::Local;
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Disableable as _, Icon, IndexPath, WindowExt as _,
    button::{Button, ButtonVariant, ButtonVariants as _},
    dialog::DialogButtonProps,
    h_flex,
    input::{Input, InputEvent, InputState},
    link::Link,
    scroll::ScrollableElement as _,
    searchable_list::{SearchableListItem, SearchableVec},
    select::{Select, SelectEvent, SelectState},
    switch::Switch,
    v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_backend::config::ProviderSettings;
use uroboros_shared::{BACKUP_VERSION, Backup, IntegrationStatus, PlatformGame};

use crate::{
    api::{Api, ApiError, runtime},
    autostart, backup,
    config::{self, Scheme},
    downloads, export, format, images,
    logos::Logo,
    nav::{Owned, Tab},
    owned,
    state::{
        AppState, Phase, SettingsTab, hide_from_library, notify_error, set_hidden, show_all_hidden,
        submit,
    },
    theme::{self, TypeScale as _, color},
    toast, update,
    views::{
        emulators::Emulators,
        game_form::text_input,
        path_field::{self, PathField},
        platforms::NPSSO_PAGE,
        profile_settings::ProfileSettings,
        tiles::PAGE_PADDING,
    },
    widgets::{
        Soft as _, block_title, dialog_title, page_header, panel, placeholder, platform_logo,
        section_title, tag,
    },
};

pub struct SettingsView {
    /// Every field of the integrations, by the name of its variable in `.env` files.
    providers: Vec<(&'static str, Entity<InputState>)>,
    steam_country: String,
    saving_providers: bool,
    clearing_cache: bool,
    cache_revision: usize,
    backing_up: bool,
    restoring: bool,
    /// Read from the registry when the screen is built, since Windows settings can change it too.
    autostart: bool,
    /// Finds account games to hide.
    hide_search: Entity<InputState>,
    _hide_search_changed: Subscription,
    themes: Entity<ThemeSelect>,
    _theme_chosen: Subscription,
    emulators: Entity<Emulators>,
    profile: Entity<ProfileSettings>,
}

/// What a service brings, which groups them on the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Group {
    /// The games the user has, in a store or a list.
    Accounts,
    /// Covers, banners, descriptions and times of the catalogue.
    Metadata,
}

/// A provider and what it needs, one card of the integrations. Every one is optional: the app works
/// without any, and each adds what it says.
struct Integration {
    name: &'static str,
    logo: Logo,
    group: Group,
    /// Most of the catalogue leans on it, so it is the one to set up first.
    is_recommended: bool,
    purpose: &'static str,
    setup: &'static str,
    link: Option<(&'static str, &'static str)>,
    fields: &'static [ProviderField],
}

struct ProviderField {
    /// As in `ProviderSettings::fields_mut`.
    name: &'static str,
    label: &'static str,
    placeholder: &'static str,
    /// Under the field, when there is something to know of it.
    hint: &'static str,
    secret: bool,
    /// The integration works without it.
    optional: bool,
}

impl ProviderField {
    const fn text(name: &'static str, label: &'static str, placeholder: &'static str) -> Self {
        Self {
            name,
            label,
            placeholder,
            hint: "",
            secret: false,
            optional: false,
        }
    }

    const fn secret(name: &'static str, label: &'static str) -> Self {
        Self {
            secret: true,
            ..Self::text(name, label, "")
        }
    }

    const fn optional(self, hint: &'static str) -> Self {
        Self {
            optional: true,
            hint,
            ..self
        }
    }

    const fn hint(self, hint: &'static str) -> Self {
        Self { hint, ..self }
    }
}

const INTEGRATIONS: [Integration; 9] = [
    Integration {
        name: "Steam",
        logo: Logo::Steam,
        group: Group::Accounts,
        is_recommended: false,
        purpose: "Sincronize seus jogos, sua lista de desejos e as conquistas que você desbloqueou.",
        setup: "Preencha a chave da API e o SteamID64. Deixe o perfil e os detalhes dos jogos \
                públicos para sincronizar os dados da conta, incluindo horas jogadas e jogos da \
                Família Steam. Para ver amigos, deixe também a lista de amigos pública.",
        link: Some((
            "Criar uma chave da Steam",
            "https://steamcommunity.com/dev/apikey",
        )),
        fields: &[
            ProviderField::secret("STEAM_API_KEY", "Chave da API"),
            ProviderField::text("STEAM_ID", "SteamID64", "17 dígitos"),
        ],
    },
    Integration {
        name: "PlayStation",
        logo: Logo::Playstation,
        group: Group::Accounts,
        is_recommended: false,
        purpose: "Seus jogos, horas, troféus, wishlist e amigos.",
        setup: "Entre em playstation.com, abra a página do npsso e copie o valor dele.",
        link: Some(("Página do npsso", NPSSO_PAGE)),
        fields: &[
            ProviderField::secret("PSN_NPSSO", "NPSSO")
                .hint("Vale como uma senha e vence depois de uns dois meses."),
            ProviderField::text("PSN_LOCALE", "Região da loja", "pt-BR")
                .optional("Só se a sua loja não for a do Brasil, como en-US."),
        ],
    },
    Integration {
        name: "JAST Store",
        logo: Logo::Jast,
        group: Group::Accounts,
        is_recommended: false,
        purpose: "Os jogos que você comprou, para baixar e jogar por aqui. A loja funciona sem entrar.",
        setup: "O e-mail e a senha com que você entra na loja: ela não oferece outra forma de acesso.",
        link: Some(("Abrir a JAST Store", "https://jaststore.com")),
        fields: &[
            ProviderField::text("JAST_EMAIL", "E-mail", "voce@exemplo.com"),
            ProviderField::secret("JAST_PASSWORD", "Senha"),
        ],
    },
    Integration {
        name: "VNDB",
        logo: Logo::Vndb,
        group: Group::Accounts,
        is_recommended: false,
        purpose: "Sua lista de visual novels, progresso e wishlist. A busca funciona sem configurar.",
        setup: "Seu nome de usuário ou id. Uma lista privada pede também um token, criado no seu \
                perfil, em Applications.",
        link: Some(("Abrir o VNDB", "https://vndb.org")),
        fields: &[
            ProviderField::text("VNDB_USER", "Usuário", "Nome ou id, como u123"),
            ProviderField::secret("VNDB_TOKEN", "Token").optional("Só se a sua lista for privada."),
        ],
    },
    Integration {
        name: "IGDB",
        logo: Logo::Igdb,
        group: Group::Metadata,
        is_recommended: true,
        purpose: "Capas, informações e tempo para zerar de quase todos os jogos do catálogo.",
        setup: "Crie um aplicativo no console da Twitch e copie o Client ID e um Client secret dele. \
                É gratuito.",
        link: Some(("Console da Twitch", "https://dev.twitch.tv/console/apps")),
        fields: &[
            ProviderField::text("IGDB_CLIENT_ID", "Client ID", ""),
            ProviderField::secret("IGDB_CLIENT_SECRET", "Client secret"),
        ],
    },
    Integration {
        name: "SteamGridDB",
        logo: Logo::SteamGridDb,
        group: Group::Metadata,
        is_recommended: false,
        purpose: "Capas, banners e ícones alternativos, e os ícones da Biblioteca.",
        setup: "Crie a chave nas preferências do seu perfil. É gratuita.",
        link: Some((
            "Chave do SteamGridDB",
            "https://www.steamgriddb.com/profile/preferences/api",
        )),
        fields: &[ProviderField::secret("STEAMGRIDDB_API_KEY", "Chave da API")],
    },
    Integration {
        name: "RAWG",
        logo: Logo::Rawg,
        group: Group::Metadata,
        is_recommended: false,
        purpose: "Mais banners: a arte da página de cada jogo e as capturas de tela.",
        setup: "Crie uma conta no RAWG e copie a chave na página da API. É gratuita.",
        link: Some(("Chave do RAWG", "https://rawg.io/apidocs")),
        fields: &[ProviderField::secret("RAWG_API_KEY", "Chave da API")],
    },
    Integration {
        name: "DeepL",
        logo: Logo::DeepL,
        group: Group::Metadata,
        is_recommended: false,
        purpose: "Descrições em português, só quando você pede.",
        setup: "Crie a chave na sua conta. O plano gratuito basta.",
        link: Some(("Chaves do DeepL", "https://www.deepl.com/your-account/keys")),
        fields: &[ProviderField::secret("DEEPL_API_KEY", "Chave da API")
            .hint("As do plano gratuito terminam em :fx.")],
    },
    Integration {
        name: "HowLongToBeat",
        logo: Logo::HowLongToBeat,
        group: Group::Metadata,
        is_recommended: false,
        purpose: "Tempo para zerar quando o IGDB não tem. Não usa chave, mas depende do site, que \
                  muda sem aviso.",
        setup: "",
        link: None,
        fields: &[],
    },
];

/// Whether a provider works, in a word and a colour.
fn status_pill(active: bool, expired: bool) -> Div {
    let (icon, tint, label) = if active {
        (IconName::CircleCheck, theme::SUCCESS, "Ativa")
    } else if expired {
        (IconName::TriangleAlert, theme::DANGER, "Acesso vencido")
    } else {
        (IconName::CircleDashed, theme::MUTED, "Não configurada")
    };
    h_flex()
        .flex_none()
        .gap_1p5()
        .px_2()
        .py_1()
        .rounded_full()
        .bg(color(tint).opacity(0.12))
        .text_step(theme::LABEL)
        .text_color(color(tint))
        .child(Icon::new(icon).size_3p5())
        .child(label)
}

/// Whether a provider works, and whether its credentials stopped working.
fn status_of(name: &str, status: &IntegrationStatus) -> (bool, bool) {
    match name {
        "IGDB" => (status.igdb, false),
        "VNDB" => (status.vndb, false),
        "Steam" => (status.steam, false),
        "PlayStation" => (
            status.playstation && !status.playstation_expired,
            status.playstation_expired,
        ),
        "JAST Store" => (status.jast, false),
        "SteamGridDB" => (status.steamgriddb, false),
        "RAWG" => (status.rawg, false),
        "DeepL" => (status.deepl, false),
        _ => (true, false),
    }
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
            clearing_cache: false,
            cache_revision: 0,
            backing_up: false,
            restoring: false,
            autostart: autostart::is_enabled(),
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
                theme::apply(scheme, cx);
            }),
            themes,
            emulators: cx.new(|cx| Emulators::new(window, cx)),
            profile: cx.new(|cx| ProfileSettings::new(window, cx)),
        }
    }

    fn fill(&self, name: &str, value: &str, window: &mut Window, cx: &mut App) {
        if let Some((_, input)) = self.providers.iter().find(|(field, _)| *field == name) {
            let value = value.to_owned();
            input.update(cx, |input, cx| input.set_value(value, window, cx));
        }
    }

    /// Keeps every field of the integrations, and has the backend use them from now on.
    fn save_providers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving_providers {
            return;
        }
        let mut settings = ProviderSettings::default();
        for (name, input) in &self.providers {
            if let Some(field) = settings.field_mut(name) {
                *field = input.read(cx).value().trim().to_owned();
            }
        }
        settings.steam.country = self.steam_country.clone();
        self.saving_providers = true;
        cx.notify();
        let saving = runtime().spawn_blocking({
            let settings = settings.clone();
            move || config::save_providers(&settings)
        });
        cx.spawn_in(window, async move |this, cx| {
            let saved = saving
                .await
                .map_err(anyhow::Error::from)
                .and_then(|saved| saved);
            this.update_in(cx, |this, window, cx| {
                this.saving_providers = false;
                cx.notify();
                let applied = saved.and_then(|()| {
                    AppState::global(cx).update(cx, |state, cx| state.reconfigure(&settings, cx))
                });
                match applied {
                    Ok(()) => toast::success("Integrações salvas", window, cx),
                    Err(error) => {
                        notify_error(format!("Não foi possível salvar: {error:#}"), window, cx);
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    /// Asks where to save, then writes there the whole backup, or the simple list of `kind`.
    fn save_backup(
        &mut self,
        kind: Option<export::Kind>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(api) = AppState::get(cx).api() else {
            return notify_error("O catálogo ainda não abriu.", window, cx);
        };
        let today = Local::now().format("%Y-%m-%d");
        let name = match kind {
            Some(kind) => format!("uroboros-jogos-{today}.{}", kind.extension()),
            None => format!("uroboros-backup-{today}.json"),
        };
        let path = cx.prompt_for_new_path(&documents(), Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = path.await else {
                return;
            };
            this.update(cx, |this, cx| {
                this.backing_up = true;
                cx.notify();
            })
            .ok();
            let saved = match crate::state::flatten(api.spawn(Api::backup).await) {
                Ok(content) => {
                    let target = path.clone();
                    cx.background_executor()
                        .spawn(async move { write_backup(&target, content, kind) })
                        .await
                }
                Err(error) => Err(error.to_string()),
            };
            this.update_in(cx, |this, window, cx| {
                this.backing_up = false;
                cx.notify();
                match saved {
                    Ok(()) => {
                        let what = if kind.is_some() { "Lista" } else { "Backup" };
                        toast::success(format!("{what} salvo em {}", path.display()), window, cx)
                    }
                    Err(message) => notify_error(message, window, cx),
                }
            })
            .ok();
        })
        .detach();
    }

    /// Reads a backup file and shows what it holds before anything is replaced.
    fn choose_backup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Restaurar".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let read = cx
                .background_executor()
                .spawn(async move { read_backup(&path) })
                .await;
            this.update_in(cx, |this, window, cx| match read {
                Ok((content, backup)) => this.confirm_restore(content, &backup, window, cx),
                Err(error) => notify_error(error.to_string(), window, cx),
            })
            .ok();
        })
        .detach();
    }

    fn confirm_restore(
        &self,
        content: String,
        backup: &Backup,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let created = backup.created_at.with_timezone(&Local);
        let description: SharedString = format!(
            "O catálogo será apagado e trocado pelo backup de {} às {}: {}, {} e {}. \
             Antes, o Uroboros guarda uma cópia do catálogo de agora entre as cópias automáticas, \
             para você poder voltar atrás.",
            created.format("%d/%m/%Y"),
            created.format("%H:%M"),
            format::count(backup.games.len(), "jogo", "jogos"),
            format::count(backup.finished.len(), "zerado", "zerados"),
            format::count(
                backup.platform_games.len(),
                "jogo das contas",
                "jogos das contas"
            ),
        )
        .into();
        // Shared, not copied, because the dialog is built again on every frame.
        let content: Arc<str> = content.into();
        let view = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (content, view) = (content.clone(), view.clone());
            alert
                .centered()
                .title(dialog_title("Restaurar o backup?", None))
                .description(description.clone())
                .button_props(
                    DialogButtonProps::default()
                        .ok_text("Restaurar")
                        .ok_variant(ButtonVariant::Danger)
                        .cancel_text("Cancelar")
                        .show_cancel(true),
                )
                .on_ok(move |_, window, cx| {
                    restore(view.clone(), content.to_string(), window, cx);
                    true
                })
        });
    }

    /// Where the keys are kept, and that none of them is needed.
    /// The integrations of `group`, under a title that says what they bring.
    fn integration_group(&self, group: Group, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (title, about) = match group {
            Group::Accounts => ("Contas", "Os jogos que você tem em cada loja e serviço."),
            Group::Metadata => (
                "Informações e imagens",
                "De onde vêm as capas, os banners, as descrições e os tempos do catálogo.",
            ),
        };
        let header = v_flex()
            .pt_2()
            .gap_0p5()
            .child(section_title(title))
            .child(
                div()
                    .text_step(theme::BODY)
                    .text_color(color(theme::MUTED))
                    .child(about),
            )
            .into_any_element();
        std::iter::once(header)
            .chain(
                (INTEGRATIONS.iter().enumerate())
                    .filter(|(_, integration)| integration.group == group)
                    .map(|(index, _)| self.integration(index, cx)),
            )
            .collect()
    }

    /// One card per provider: what it is for, whether it works, how to get its keys and the fields.
    fn integration(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let item = &INTEGRATIONS[index];
        let (active, expired) = status_of(item.name, &AppState::get(cx).integrations);
        // All are optional, so only the one to start with is marked.
        let badge = item.is_recommended.then(|| {
            div()
                .flex_none()
                .px_1p5()
                .py_0p5()
                .rounded(theme::RADIUS_XS)
                .bg(color(theme::PRIMARY).opacity(0.15))
                .text_step(theme::LABEL)
                .text_color(color(theme::PRIMARY))
                .child("Recomendada")
        });
        let header = h_flex()
            .gap_3()
            .child(item.logo.tile(px(40.)))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(block_title(item.name))
                            .children(badge),
                    )
                    .child(
                        div()
                            .text_step(theme::BODY)
                            .text_color(color(theme::MUTED))
                            .child(item.purpose),
                    ),
            )
            .child(status_pill(active, expired));
        let setup = (!item.setup.is_empty()).then(|| {
            h_flex()
                .gap_2()
                .items_start()
                .text_step(theme::BODY)
                .child(
                    Icon::new(IconName::Info)
                        .size_4()
                        .flex_none()
                        .mt_0p5()
                        .text_color(color(theme::MUTED)),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(item.setup)
                        .children(item.link.map(|(label, url)| {
                            div().child(Link::new(item.name).href(url).child(label))
                        })),
                )
        });
        let inputs = item.fields.iter().filter_map(|provider_field| {
            let (_, input) =
                (self.providers.iter()).find(|(name, _)| *name == provider_field.name)?;
            let input = Input::new(input);
            let input = match provider_field.secret {
                true => input.mask_toggle(),
                false => input,
            };
            Some(
                v_flex()
                    .flex_1()
                    .min_w(px(260.))
                    .gap_1p5()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                div()
                                    .text_step(theme::BODY)
                                    .text_color(color(theme::TEXT))
                                    .child(provider_field.label),
                            )
                            .when(provider_field.optional, |this| this.child(tag("Opcional"))),
                    )
                    .child(input)
                    .when(!provider_field.hint.is_empty(), |this| {
                        this.child(
                            div()
                                .text_step(theme::LABEL)
                                .text_color(color(theme::MUTED))
                                .child(provider_field.hint),
                        )
                    }),
            )
        });
        panel()
            .flex_none()
            .gap_4()
            .child(header)
            .children(setup)
            .when(!item.fields.is_empty(), |this| {
                this.child(h_flex().flex_wrap().items_start().gap_4().children(inputs))
                    .child(
                        h_flex()
                            .justify_end()
                            .pt_3()
                            .border_t_1()
                            .border_color(color(theme::BORDER))
                            .child(
                                Button::new(("save-integration", index))
                                    .primary()
                                    .label("Salvar")
                                    .loading(self.saving_providers)
                                    .disabled(self.saving_providers)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.save_providers(window, cx)
                                    })),
                            ),
                    )
            })
            .into_any_element()
    }

    fn covers(&self, cx: &App) -> impl IntoElement + use<> {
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

    fn image_cache(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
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

    fn backup(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let state = AppState::get(cx);
        let matching = state.matching;
        let connected = state.api().is_some();
        section("Backup")
            .child(setting_row(
                "Salvar uma cópia",
                "Copia para um arquivo tudo o que o catálogo guarda: jogos, zerados, jogos das contas, vínculos, ocultos e sessões. As chaves das integrações ficam de fora.",
                Button::new("backup").soft()
                    .icon(IconName::ArrowDown)
                    .label("Salvar backup")
                    .loading(self.backing_up)
                    .disabled(self.backing_up || !connected)
                    .on_click(cx.listener(|this, _, window, cx| this.save_backup(None, window, cx))),
            ))
            .child(setting_row(
                "Exportar a lista de jogos",
                "Só o que importa, para guardar ou abrir numa planilha: o nome, a estante, a plataforma, quando começou e terminou, a nota, as horas jogadas e as anotações. Uma linha por vez que zerou. Não serve para restaurar.",
                h_flex().gap_2().children([export::Kind::Csv, export::Kind::Json].map(|kind| {
                    let (id, label) = match kind {
                        export::Kind::Csv => ("export-csv", "CSV"),
                        export::Kind::Json => ("export-json", "JSON"),
                    };
                    Button::new(id)
                        .soft()
                        .icon(IconName::ArrowDown)
                        .label(label)
                        .disabled(self.backing_up || !connected)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.save_backup(Some(kind), window, cx)
                        }))
                })),
            ))
            .child(setting_row(
                "Restaurar uma cópia",
                "Troca todo o catálogo pelo de um arquivo de backup, inclusive um salvo do servidor antigo. Pede confirmação antes.",
                Button::new("restore").soft()
                    .label("Escolher arquivo")
                    .loading(self.restoring)
                    // A cover search would keep writing to games the restore replaced.
                    .disabled(self.restoring || !connected || matching.is_some())
                    .on_click(cx.listener(|this, _, window, cx| this.choose_backup(window, cx))),
            ))
    }

    fn set_autostart(&mut self, enabled: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(error) = autostart::set_enabled(enabled) {
            notify_error(format!("Não foi possível salvar: {error}"), window, cx);
        }
        self.autostart = autostart::is_enabled();
        cx.notify();
    }

    /// Account games kept out of the account pages, and a search to hide more.
    fn hidden_games(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        const MAX_MATCHES: usize = 6;
        let state = AppState::get(cx);
        let query = self.hide_search.read(cx).value();
        let mut hidden: Vec<PlatformGame> = state
            .library
            .platform_games
            .iter()
            .filter(|game| game.hidden)
            .cloned()
            .collect();
        hidden.sort_by_key(|game| format::fold(&game.name));
        let matches: Vec<PlatformGame> = if query.trim().is_empty() {
            vec![]
        } else {
            state
                .library
                .platform_games
                .iter()
                .filter(|game| !game.hidden && format::matches(&game.name, &query))
                .take(MAX_MATCHES)
                .cloned()
                .collect()
        };
        let row = |id: (&'static str, usize), game: PlatformGame, hide: bool| {
            let label = if hide { "Ocultar" } else { "Mostrar" };
            h_flex()
                .gap_3()
                .child(div().flex_1().min_w_0().truncate().child(game.name.clone()))
                .child(platform_logo((id.0, id.1 + 50_000), game.platform, px(16.)))
                .child(
                    Button::new(id)
                        .soft()
                        .icon(if hide {
                            IconName::EyeOff
                        } else {
                            IconName::Eye
                        })
                        .label(label)
                        .on_click(move |_, window, cx| set_hidden(&game, hide, window, cx)),
                )
        };
        let has_matches = !matches.is_empty();
        let searching = !query.trim().is_empty();
        let all = hidden.clone();
        let show_all = Button::new("show-all-hidden")
            .soft()
            .icon(IconName::Eye)
            .label("Mostrar todos")
            .disabled(hidden.is_empty())
            .on_click(move |_, window, cx| show_all_hidden(all.clone(), window, cx));
        hidden_section(
            "Ocultos das contas",
            "Para jogos que você não quer ver de jeito nenhum, como demos, ferramentas e jogos de \
             graça que nunca vai jogar. Um jogo oculto da conta some da página da conta, das \
             contagens e da Biblioteca, como se você não o tivesse. Ele continua sincronizado e \
             vinculado ao Diário. Para só tirar um jogo da lista da Biblioteca, use Ocultar da \
             biblioteca.",
            show_all,
        )
        .child(
            div()
                .text_step(theme::BODY)
                .text_color(color(theme::MUTED))
                .child("Busque um jogo das contas para ocultar:"),
        )
        .child(
            Input::new(&self.hide_search)
                .prefix(Icon::new(IconName::Search).size_4())
                .cleanable(true),
        )
        .children(
            matches
                .into_iter()
                .enumerate()
                .map(|(index, game)| row(("hide-match", index), game, true)),
        )
        .when(searching && !has_matches, |this| {
            this.child(
                div()
                    .text_step(theme::BODY)
                    .text_color(color(theme::MUTED))
                    .child("Nenhum jogo visível das contas tem esse nome."),
            )
        })
        .when(has_matches || searching, |this| {
            this.child(div().h(theme::HAIRLINE).bg(color(theme::BORDER)))
        })
        .when(hidden.is_empty(), |this| {
            this.child(
                div()
                    .text_color(color(theme::MUTED))
                    .child("Nenhum jogo oculto."),
            )
        })
        .children(
            hidden
                .into_iter()
                .enumerate()
                .map(|(index, game)| row(("show-hidden", index), game, false)),
        )
    }

    /// The games taken out of the library list, each to put back, or all of them.
    fn hidden_from_library(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let state = AppState::get(cx);
        let mut hidden: Vec<_> = (owned::entries(state).into_iter())
            .filter(|entry| entry.is_hidden)
            .collect();
        hidden.sort_by_key(|entry| format::fold(&entry.title));
        let show_all = Button::new("show-all-in-library")
            .soft()
            .icon(IconName::Eye)
            .label("Mostrar todos")
            .disabled(hidden.is_empty())
            .on_click(|_, window, cx| {
                let saved =
                    AppState::global(cx).update(cx, |state, cx| state.show_all_in_library(cx));
                match saved {
                    Ok(()) => toast::success("Todos voltaram para a biblioteca.", window, cx),
                    Err(error) => {
                        notify_error(format!("Não foi possível salvar: {error}"), window, cx)
                    }
                }
            });
        hidden_section(
            "Ocultos da biblioteca",
            "Só saem da lista da Biblioteca, para ela mostrar o que você joga. Nada mais muda: eles \
             continuam abrindo, as sessões continuam sendo medidas, e as contas e o Diário ficam \
             como estão. Na Biblioteca, também aparecem em Filtros > Mostrar ocultos.",
            show_all,
        )
        .when(hidden.is_empty(), |this| {
            this.child(
                div()
                    .text_color(color(theme::MUTED))
                    .child("Nenhum jogo oculto da biblioteca. Para ocultar um, clique nele com o botão direito na Biblioteca."),
            )
        })
        .children(hidden.into_iter().enumerate().map(|(index, entry)| {
            let (owned, name) = (entry.owned, entry.title.clone());
            let platform = match owned {
                Owned::Steam(_) => Some(uroboros_shared::Platform::Steam),
                Owned::Jast(_) => Some(uroboros_shared::Platform::Jast),
                Owned::Game(_) => None,
            };
            h_flex()
                .gap_3()
                .child(div().flex_1().min_w_0().truncate().child(entry.title))
                .children(platform.map(|platform| {
                    platform_logo(("library-hidden-logo", index), platform, px(16.))
                }))
                .child(
                    Button::new(("library-hidden", index))
                        .soft()
                        .icon(IconName::Eye)
                        .label("Mostrar")
                        .on_click(move |_, window, cx| {
                            hide_from_library(owned, name.clone(), false, window, cx);
                        }),
                )
        }))
    }

    fn application(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let quit_on_close = AppState::get(cx).config.quit_on_close;
        section("Aplicativo")
            .child(setting_row(
                "Iniciar com o Windows",
                "Abre o Uroboros quando você entra no Windows.",
                Switch::new("autostart")
                    .checked(self.autostart)
                    .on_click(cx.listener(|this, checked: &bool, window, cx| {
                        this.set_autostart(*checked, window, cx);
                    })),
            ))
            .child(setting_row(
                "Fechar para a bandeja",
                "Fechar a janela deixa o Uroboros na área de notificação. Para sair, use Sair no menu do ícone.",
                Switch::new("close-to-tray")
                    .checked(!quit_on_close)
                    .on_click(|checked, window, cx| {
                        let quit_on_close = !*checked;
                        let saved = AppState::global(cx).update(cx, |state, cx| {
                            state.config.quit_on_close = quit_on_close;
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

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = AppState::get(cx);
        let tab = state.settings_tab;
        let (title, subtitle) = match tab {
            SettingsTab::Profile => ("Perfil", "Seu nome, sua foto e as contas conectadas"),
            SettingsTab::General => ("Geral", "Como o aplicativo se comporta"),
            SettingsTab::Appearance => ("Aparência", "As cores, e as abas que a janela mostra"),
            SettingsTab::Downloads => {
                ("Downloads", "Para onde vão os jogos baixados da JAST Store")
            }
            SettingsTab::Emulators => ("Emuladores", "Os emuladores que o Uroboros sabe abrir"),
            SettingsTab::Integrations => ("Integrações", "As chaves e contas de cada serviço"),
            SettingsTab::Hidden => (
                "Ocultos das contas",
                "Jogos que você tirou das contas, como se não os tivesse",
            ),
            SettingsTab::HiddenFromLibrary => (
                "Ocultos da biblioteca",
                "Jogos que você só tirou da lista da Biblioteca",
            ),
            SettingsTab::Backup => (
                "Backup",
                "Uma cópia de tudo, como voltar a ela, e a lista dos seus jogos",
            ),
        };
        // The page of an emulator has a header of its own, in the same place.
        let header = (tab == SettingsTab::Emulators)
            .then(|| self.emulators.update(cx, |page, cx| page.header(cx)))
            .flatten()
            .unwrap_or_else(|| page_header(title, subtitle));
        let parts: Vec<AnyElement> = match tab {
            SettingsTab::Profile => vec![self.profile.clone().into_any_element()],
            SettingsTab::General => vec![
                self.application(cx).into_any_element(),
                updates(cx).into_any_element(),
                self.covers(cx).into_any_element(),
                self.image_cache(window, cx).into_any_element(),
            ],
            SettingsTab::Appearance => {
                vec![appearance(&self.themes, cx).into_any_element()]
            }
            SettingsTab::Downloads => vec![download_settings(cx).into_any_element()],
            SettingsTab::Emulators => vec![self.emulators.clone().into_any_element()],
            SettingsTab::Integrations => (self.integration_group(Group::Accounts, cx).into_iter())
                .chain(self.integration_group(Group::Metadata, cx))
                .collect(),
            SettingsTab::Hidden => vec![self.hidden_games(cx).into_any_element()],
            SettingsTab::HiddenFromLibrary => vec![self.hidden_from_library(cx).into_any_element()],
            SettingsTab::Backup => vec![
                self.backup(cx).into_any_element(),
                automatic_backups().into_any_element(),
            ],
        };
        v_flex()
            .size_full()
            .overflow_y_scrollbar()
            // Each tab starts at its top, wherever the last one was left.
            .id(("settings", tab as usize))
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

/// A theme as the list of them shows it: its colours beside its name.
#[derive(Clone)]
struct ThemeChoice(Scheme);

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

type ThemeSelect = SelectState<SearchableVec<ThemeChoice>>;

fn theme_select(window: &mut Window, cx: &mut App) -> Entity<ThemeSelect> {
    let current = AppState::get(cx).config.theme;
    let row = Scheme::ALL.iter().position(|scheme| *scheme == current);
    let choices: Vec<_> = Scheme::ALL.into_iter().map(ThemeChoice).collect();
    cx.new(|cx| {
        let selected = row.map(|row| IndexPath::default().row(row));
        SelectState::new(SearchableVec::new(choices), selected, window, cx)
    })
}

fn appearance(themes: &Entity<ThemeSelect>, cx: &App) -> Div {
    let hide_app_name = AppState::get(cx).config.hide_app_name;
    panel()
        .flex_none()
        .child(setting_row(
            "Tema",
            "As cores do aplicativo.",
            Select::new(themes).w(px(240.)),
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
        .children(Tab::OPTIONAL.map(|tab| tab_switch(tab, cx)))
}

/// Turns off a tab the user has no use for: it leaves the top of the window, and the diary opens
/// in its place.
fn tab_switch(tab: Tab, cx: &App) -> Div {
    let (id, title, description) = match tab {
        Tab::Library => (
            "tab-library",
            "Biblioteca",
            "Os jogos deste computador e os downloads. Desligada, o Uroboros abre no Diário. \
             Os jogos continuam abrindo e as sessões continuam sendo medidas.",
        ),
        _ => (
            "tab-store",
            "Loja",
            "As vitrines das lojas. Desligada, a aba some do topo.",
        ),
    };
    setting_row(
        title,
        description,
        Switch::new(id)
            .checked(AppState::get(cx).is_tab_on(tab))
            .on_click(move |checked, window, cx| {
                let on = *checked;
                let saved =
                    AppState::global(cx).update(cx, |state, cx| state.set_tab_on(tab, on, cx));
                if let Err(error) = saved {
                    notify_error(format!("Não foi possível salvar: {error}"), window, cx);
                }
            }),
    )
}

fn download_settings(cx: &App) -> Div {
    let config = &AppState::get(cx).config;
    panel()
        .flex_none()
        .gap_5()
        .child(folder_setting(
            "Pasta dos jogos",
            "Cada jogo ganha uma pasta com o nome dele.",
            downloads::root(config),
            config.downloads_dir.is_some(),
            |config, folder| config.downloads_dir = folder,
        ))
        .child(folder_setting(
            "Pasta do conteúdo adicional",
            "Para as DLCs e os patches da JAST Store.",
            downloads::additions_root(config),
            config.additions_dir.is_some(),
            |config, folder| config.additions_dir = folder,
        ))
        .child(setting_row(
            "Guardar o arquivo compactado",
            "Desligado, ele é apagado depois de extrair.",
            Switch::new("keep-archives")
                .checked(config.keep_archives)
                .on_click(|checked, window, cx| {
                    let keep = *checked;
                    configure(window, cx, |config| config.keep_archives = keep);
                }),
        ))
}

/// A folder of the config, which goes back to its default when the field is emptied.
fn folder_setting(
    title: &'static str,
    description: &'static str,
    folder: PathBuf,
    is_chosen: bool,
    set: fn(&mut config::Config, Option<PathBuf>),
) -> Div {
    let reset = move |window: &mut Window, cx: &mut App| {
        configure(window, cx, |config| set(config, None));
    };
    let field = PathField::new(
        title,
        path_field::Kind::Folder,
        move |folder, window, cx| {
            configure(window, cx, |config| set(config, Some(folder)));
        },
    )
    .path(Some(folder))
    .on_clear(reset)
    .when(is_chosen, |this| {
        this.action(
            Button::new(SharedString::from(format!("{title}-reset")))
                .secondary()
                .icon(IconName::RotateCcw)
                .tooltip("Voltar para a pasta padrão")
                .on_click(move |_, window, cx| reset(window, cx)),
        )
    });
    v_flex()
        .gap_2()
        .child(setting_text(title, description))
        .child(field)
}

/// The copies the app makes by itself, and where the catalogue is.
fn automatic_backups() -> impl IntoElement {
    let folder = |id: &'static str, dir: fn() -> Result<PathBuf>| {
        Button::new(id)
            .soft()
            .icon(IconName::FolderOpen)
            .label("Abrir pasta")
            .on_click(move |_, window, cx| open_folder(dir, window, cx))
    };
    let database = config::database_path()
        .map(|path| path.display().to_string())
        .unwrap_or_default();
    section("Cópias automáticas")
        .child(setting_row(
            "Uma por dia",
            format!(
                "O Uroboros salva uma cópia do catálogo por dia, e outras antes e depois de restaurar um backup. Ficam as últimas {}. Para restaurar uma delas, use Escolher arquivo acima.",
                backup::KEPT
            ),
            folder("backups-folder", config::backup_dir),
        ))
        .child(setting_row(
            "Onde fica o catálogo",
            format!("{database}. É um banco SQLite, e só este computador o usa."),
            folder("database-folder", || {
                config::database_path()?
                    .parent()
                    .map(PathBuf::from)
                    .context("no folder")
            }),
        ))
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

fn updates(cx: &App) -> Div {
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

/// A page of hidden games: what hiding there does, and a button to bring them all back.
fn hidden_section(title: &'static str, explanation: &'static str, show_all: Button) -> Div {
    panel()
        .flex_none()
        .child(
            h_flex()
                .justify_between()
                .gap_4()
                .child(section_title(title))
                .child(show_all),
        )
        .child(
            div()
                .text_step(theme::BODY)
                .text_color(color(theme::MUTED))
                .child(explanation),
        )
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

/// Writes the backup as it came, or the simple list of `kind` made from it.
fn write_backup(path: &Path, content: String, kind: Option<export::Kind>) -> Result<(), String> {
    let content = match kind {
        None => content,
        Some(kind) => serde_json::from_str::<Backup>(&content)
            .map_err(anyhow::Error::from)
            .and_then(|backup| kind.write(&backup))
            .map_err(|error| format!("Não foi possível montar a lista: {error}"))?,
    };
    std::fs::write(path, content)
        .map_err(|error| format!("Não foi possível salvar o arquivo: {error}"))
}

/// Bigger than any catalogue, small enough to keep in memory.
const MAX_BACKUP_BYTES: u64 = 64 * 1024 * 1024;

fn restore(view: WeakEntity<SettingsView>, content: String, window: &mut Window, cx: &mut App) {
    view.update(cx, |view, cx| {
        view.restoring = true;
        cx.notify();
    })
    .ok();
    submit(
        window,
        cx,
        move |api| async move {
            // The catalogue of now, to go back to: the restore replaces all of it.
            backup::write(&api, Some("antes-de-restaurar"))
                .await
                .map_err(|error| {
                    ApiError::Other(format!(
                        "não foi possível guardar uma cópia antes: {error:#}"
                    ))
                })?;
            api.clone().restore(content).await?;
            // The copy of the day may be of what was just replaced. The restore is done: without
            // this copy there is still the file it came from.
            if let Err(error) = backup::write(&api, None).await {
                eprintln!("cannot copy the restored catalogue: {error:#}");
            }
            Ok(())
        },
        move |result, window, cx| {
            view.update(cx, |view, cx| {
                view.restoring = false;
                cx.notify();
            })
            .ok();
            if result.is_ok() {
                AppState::global(cx).update(cx, |state, cx| state.reload(cx));
                toast::success("Backup restaurado", window, cx);
            }
        },
    );
}

/// The file as it was written, to send untouched, and what it holds, to show the user.
fn read_backup(path: &Path) -> Result<(String, Backup)> {
    let size = std::fs::metadata(path)
        .context("Não foi possível abrir o arquivo.")?
        .len();
    if size > MAX_BACKUP_BYTES {
        bail!("O arquivo passa de 64 MB.");
    }
    let content = std::fs::read_to_string(path).context("Não foi possível ler o arquivo.")?;
    let backup: Backup =
        serde_json::from_str(&content).context("Esse arquivo não é um backup do Uroboros.")?;
    if backup.version > BACKUP_VERSION {
        bail!("Esse backup é de uma versão mais nova do Uroboros. Atualize o app.");
    }
    Ok((content, backup))
}

/// Where the save dialog opens. Windows falls back to its own choice when it does not exist.
fn documents() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(|home| PathBuf::from(home).join("Documents"))
        .unwrap_or_default()
}
