//! Preferences, integrations, hidden games and backups, one tab each.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context as _, Result, bail};
use chrono::Local;
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Disableable as _, Icon, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariant, ButtonVariants as _},
    dialog::DialogButtonProps,
    h_flex,
    input::{Input, InputEvent, InputState},
    link::Link,
    scroll::ScrollableElement as _,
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
    downloads, format,
    state::{AppState, Phase, SettingsTab, notify_error, set_hidden, submit},
    theme::{self, TypeScale as _, color},
    toast, update,
    views::{
        emulators::Emulators, game_form::text_input, platforms::NPSSO_PAGE,
        profile_settings::ProfileSettings, tiles::PAGE_PADDING,
    },
    widgets::{Soft as _, dialog_title, field, page_header, panel, platform_logo, section_title},
};

pub struct SettingsView {
    /// Every field of the integrations, by the name of its variable in `.env` files.
    providers: Vec<(&'static str, Entity<InputState>)>,
    saving_providers: bool,
    backing_up: bool,
    restoring: bool,
    /// Read from the registry when the screen is built, since Windows settings can change it too.
    autostart: bool,
    /// Finds account games to hide.
    hide_search: Entity<InputState>,
    _hide_search_changed: Subscription,
    emulators: Entity<Emulators>,
    profile: Entity<ProfileSettings>,
}

/// A provider and what it needs, one section of the integrations.
struct Integration {
    name: &'static str,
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
    secret: bool,
}

const fn text(name: &'static str, label: &'static str, placeholder: &'static str) -> ProviderField {
    ProviderField {
        name,
        label,
        placeholder,
        secret: false,
    }
}

const fn secret(name: &'static str, label: &'static str) -> ProviderField {
    ProviderField {
        name,
        label,
        placeholder: "",
        secret: true,
    }
}

const INTEGRATIONS: [Integration; 9] = [
    Integration {
        name: "IGDB",
        purpose: "Capas e informações de quase todos os jogos.",
        setup: "Crie um aplicativo no console da Twitch e copie o Client ID e um Client secret dele.",
        link: Some(("Console da Twitch", "https://dev.twitch.tv/console/apps")),
        fields: &[
            text("IGDB_CLIENT_ID", "Client ID", ""),
            secret("IGDB_CLIENT_SECRET", "Client secret"),
        ],
    },
    Integration {
        name: "VNDB",
        purpose: "Sua lista, progresso e wishlist. A busca de visual novels funciona sem configurar.",
        setup: "Seu nome de usuário ou id. Se a lista for privada, crie um token no seu perfil, em Applications.",
        link: Some(("Abrir o VNDB", "https://vndb.org")),
        fields: &[
            text("VNDB_USER", "Usuário", "Nome ou id, como u123"),
            secret("VNDB_TOKEN", "Token (só para lista privada)"),
        ],
    },
    Integration {
        name: "Steam",
        purpose: "Seus jogos, os da Família Steam, horas, conquistas, wishlist e amigos. A busca na loja e os preços funcionam sem chave.",
        setup: "Gere a chave na página abaixo. O SteamID64 é o número de 17 dígitos do seu perfil. Deixe públicos no perfil os detalhes de jogos, a wishlist e a lista de amigos.",
        link: Some(("Chave da Steam", "https://steamcommunity.com/dev/apikey")),
        fields: &[
            secret("STEAM_API_KEY", "Chave da API"),
            text("STEAM_ID", "SteamID64", "17 dígitos"),
            text("STEAM_COUNTRY", "País da loja", "br"),
        ],
    },
    Integration {
        name: "PlayStation",
        purpose: "Seus jogos, horas, troféus, wishlist e amigos.",
        setup: "Entre em playstation.com, abra o link e copie o valor npsso. Ele vence depois de uns dois meses e vale como uma senha. A região só muda se a sua loja não for a do Brasil, como en-US.",
        link: Some(("Página do npsso", NPSSO_PAGE)),
        fields: &[
            secret("PSN_NPSSO", "NPSSO"),
            text("PSN_LOCALE", "Região da loja", "pt-BR"),
        ],
    },
    Integration {
        name: "JAST Store",
        purpose: "Os jogos que você comprou, para baixar e jogar por aqui.",
        setup: "O e-mail e a senha com que você entra na loja. Ela não oferece outra forma de acesso.",
        link: Some(("Abrir a JAST Store", "https://jaststore.com")),
        fields: &[
            text("JAST_EMAIL", "E-mail", ""),
            secret("JAST_PASSWORD", "Senha"),
        ],
    },
    Integration {
        name: "SteamGridDB",
        purpose: "Capas, banners e ícones alternativos.",
        setup: "Crie a chave nas preferências do seu perfil.",
        link: Some((
            "Chave do SteamGridDB",
            "https://www.steamgriddb.com/profile/preferences/api",
        )),
        fields: &[secret("STEAMGRIDDB_API_KEY", "Chave da API")],
    },
    Integration {
        name: "iiDB",
        purpose: "Mais capas e banners, principalmente de consoles antigos.",
        setup: "Entre com sua conta iiSU no site e copie a chave de API no seu perfil.",
        link: Some(("Abrir o iiDB", "https://iisu.network")),
        fields: &[secret("IIDB_API_KEY", "Chave da API")],
    },
    Integration {
        name: "DeepL",
        purpose: "Descrições em português, só quando você pede.",
        setup: "Crie a chave na sua conta. As do plano gratuito terminam em :fx.",
        link: Some(("Chaves do DeepL", "https://www.deepl.com/your-account/keys")),
        fields: &[secret("DEEPL_API_KEY", "Chave da API")],
    },
    Integration {
        name: "HowLongToBeat",
        purpose: "Tempo para zerar quando o IGDB não tem. Não usa chave, mas depende do site, que muda sem aviso.",
        setup: "",
        link: None,
        fields: &[],
    },
];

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
        "iiDB" => (status.iidb, false),
        "DeepL" => (status.deepl, false),
        _ => (true, false),
    }
}

impl SettingsView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hide_search = text_input("", "Buscar um jogo das contas para ocultar", window, cx);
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
                for (name, value) in settings.fields_mut() {
                    this.fill(name, value, window, cx);
                }
            })
            .ok();
        })
        .detach();
        Self {
            providers,
            saving_providers: false,
            backing_up: false,
            restoring: false,
            autostart: autostart::is_enabled(),
            _hide_search_changed: cx.subscribe(&hide_search, |_, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            hide_search,
            emulators: cx.new(|_| Emulators::default()),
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

    /// Fills the fields from the `.env` the server used to read, and saves them.
    fn import_env(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Importar".into()),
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
                .spawn(async move { std::fs::read_to_string(path) })
                .await;
            this.update_in(cx, |this, window, cx| {
                let text = match read {
                    Ok(text) => text,
                    Err(error) => {
                        let message = format!("Não foi possível ler o arquivo: {error}");
                        return notify_error(message, window, cx);
                    }
                };
                let mut found = ProviderSettings::from_env_file(&text);
                let mut filled = 0;
                // Only what the file has: a field it leaves empty keeps what was typed here.
                for (name, value) in found.fields_mut() {
                    if !value.trim().is_empty() {
                        this.fill(name, value, window, cx);
                        filled += 1;
                    }
                }
                if filled == 0 {
                    return notify_error(
                        "Esse arquivo não tem nenhuma chave das integrações.",
                        window,
                        cx,
                    );
                }
                this.save_providers(window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Asks where to save, then writes the backup there.
    fn save_backup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(api) = AppState::get(cx).api() else {
            return notify_error("O catálogo ainda não abriu.", window, cx);
        };
        let name = format!("uroboros-backup-{}.json", Local::now().format("%Y-%m-%d"));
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
                        .spawn(async move { std::fs::write(target, content) })
                        .await
                        .map_err(|error| format!("Não foi possível salvar o arquivo: {error}"))
                }
                Err(error) => Err(error.to_string()),
            };
            this.update_in(cx, |this, window, cx| {
                this.backing_up = false;
                cx.notify();
                match saved {
                    Ok(()) => {
                        toast::success(format!("Backup salvo em {}", path.display()), window, cx)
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

    /// Where the keys are kept, and a way to bring them from the `.env` of the server.
    fn integrations_intro(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        section("Onde ficam as chaves").child(setting_row(
            "Gerenciador de Credenciais do Windows",
            "As chaves e contas ficam só neste computador, fora dos backups. Quem usava o servidor pode trazer tudo do arquivo .env dele.",
            Button::new("import-env")
                .icon(IconName::KeyRound)
                .label("Importar .env")
                .disabled(self.saving_providers)
                .on_click(cx.listener(|this, _, window, cx| this.import_env(window, cx))),
        ))
    }

    /// One section per provider: what it is for, how to get its keys, and the fields.
    fn integration(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let item = &INTEGRATIONS[index];
        let (active, expired) = status_of(item.name, &AppState::get(cx).integrations);
        let (icon, tint, label) = if active {
            (IconName::CircleCheck, theme::SUCCESS, "Ativo")
        } else if expired {
            (IconName::TriangleAlert, theme::DANGER, "Acesso vencido")
        } else {
            (IconName::CircleDashed, theme::MUTED, "Não configurado")
        };
        let inputs = item.fields.iter().filter_map(|provider_field| {
            let (_, input) = self
                .providers
                .iter()
                .find(|(name, _)| *name == provider_field.name)?;
            let input = Input::new(input);
            let input = if provider_field.secret {
                input.mask_toggle()
            } else {
                input
            };
            Some(
                div()
                    .flex_1()
                    .min_w(px(240.))
                    .child(field(provider_field.label, input)),
            )
        });
        panel()
            .flex_none()
            .child(
                h_flex()
                    .justify_between()
                    .gap_4()
                    .child(section_title(item.name))
                    .child(
                        h_flex()
                            .gap_1p5()
                            .text_step(theme::CAPTION)
                            .text_color(color(tint))
                            .child(Icon::new(icon).size_4())
                            .child(label),
                    ),
            )
            .child(div().text_color(color(theme::MUTED)).child(item.purpose))
            .when(!item.setup.is_empty(), |this| {
                this.child(div().text_step(theme::CAPTION).child(item.setup).children(
                    item.link.map(|(label, url)| {
                        div().child(Link::new(item.name).href(url).child(label))
                    }),
                ))
            })
            .when(!item.fields.is_empty(), |this| {
                this.child(h_flex().flex_wrap().gap_4().children(inputs))
                    .child(
                        h_flex().justify_end().child(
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

    fn backup(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let state = AppState::get(cx);
        let matching = state.matching;
        let connected = state.api().is_some();
        section("Backup")
            .child(setting_row(
                "Salvar uma cópia",
                "Copia para um arquivo tudo o que o catálogo guarda: jogos, zerados, jogos das contas, vínculos, ocultos e sessões. As chaves das integrações ficam de fora.",
                Button::new("backup")
                    .icon(IconName::ArrowDown)
                    .label("Salvar backup")
                    .loading(self.backing_up)
                    .disabled(self.backing_up || !connected)
                    .on_click(cx.listener(|this, _, window, cx| this.save_backup(window, cx))),
            ))
            .child(setting_row(
                "Restaurar uma cópia",
                "Troca todo o catálogo pelo de um arquivo de backup, inclusive um salvo do servidor antigo. Pede confirmação antes.",
                Button::new("restore")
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
                        .small()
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
        section("Jogos ocultos")
            .child(div().text_color(color(theme::MUTED)).child(
                "Não aparecem nas páginas das contas nem nas contagens, mas continuam sincronizados e vinculados.",
            ))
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
                        .text_step(theme::CAPTION)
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
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = AppState::get(cx);
        let tab = state.settings_tab;
        let (title, subtitle) = match tab {
            SettingsTab::Profile => ("Perfil", "Seu nome, sua foto e as contas conectadas"),
            SettingsTab::General => ("Geral", "Como o aplicativo se comporta"),
            SettingsTab::Games => ("Jogos", "Para onde vão os downloads e o que abre cada jogo"),
            SettingsTab::Integrations => ("Integrações", "As chaves e contas de cada serviço"),
            SettingsTab::Hidden => ("Jogos ocultos", "O que você não quer ver nas contas"),
            SettingsTab::Backup => ("Backup", "Uma cópia de tudo, e como voltar a ela"),
        };
        let parts: Vec<AnyElement> = match tab {
            SettingsTab::Profile => vec![self.profile.clone().into_any_element()],
            SettingsTab::General => vec![
                appearance(cx).into_any_element(),
                self.application(cx).into_any_element(),
                updates(cx).into_any_element(),
                self.covers(cx).into_any_element(),
            ],
            SettingsTab::Games => vec![
                download_settings(cx).into_any_element(),
                section("Emuladores")
                    .child(self.emulators.clone())
                    .into_any_element(),
            ],
            SettingsTab::Integrations => {
                std::iter::once(self.integrations_intro(cx).into_any_element())
                    .chain((0..INTEGRATIONS.len()).map(|index| self.integration(index, cx)))
                    .collect()
            }
            SettingsTab::Hidden => vec![self.hidden_games(cx).into_any_element()],
            SettingsTab::Backup => vec![
                self.backup(cx).into_any_element(),
                automatic_backups().into_any_element(),
            ],
        };
        v_flex()
            .size_full()
            .pt_6()
            .gap_5()
            .child(centered(v_flex().child(page_header(title, subtitle))))
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    // Each tab starts at its top, wherever the last one was left.
                    .id(("settings", tab as usize))
                    .child(centered(v_flex().gap_4().pb_8().children(parts))),
            )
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

/// The theme, chosen by how it looks.
fn appearance(cx: &App) -> impl IntoElement + use<> {
    let current = AppState::get(cx).config.theme;
    let themes = Scheme::ALL.map(|scheme| {
        let selected = scheme == current;
        let [page, panel, accent] = theme::swatch(scheme);
        h_flex()
            .id(format::scheme(scheme))
            .gap_3()
            .p_2()
            .pr_4()
            .rounded(theme::RADIUS)
            .border_1()
            .border_color(color(if selected {
                theme::PRIMARY
            } else {
                theme::BORDER
            }))
            .cursor_pointer()
            .hover(|this| this.bg(color(theme::RAISED)))
            .on_click(move |_, window, cx| {
                configure(window, cx, |config| config.theme = scheme);
                theme::apply(scheme, cx);
            })
            .child(
                h_flex()
                    .size_10()
                    .justify_center()
                    .rounded(theme::RADIUS_SM)
                    .border_1()
                    .border_color(panel)
                    .bg(page)
                    .child(div().size_4().rounded_full().bg(accent)),
            )
            .child(format::scheme(scheme))
    });
    section("Aparência").child(setting_row(
        "Tema",
        "As cores do aplicativo.",
        h_flex().gap_2().children(themes),
    ))
}

fn download_settings(cx: &App) -> impl IntoElement + use<> {
    let config = &AppState::get(cx).config;
    let root = downloads::root(config).display().to_string();
    let is_chosen = config.downloads_dir.is_some();
    section("Downloads")
        .child(setting_row(
            "Pasta dos jogos",
            format!("{root}. Cada jogo fica numa pasta com o nome dele. Os que já estão aí não mudam de lugar."),
            h_flex()
                .gap_2()
                .when(is_chosen, |this| {
                    this.child(Button::new("default-folder").soft().label("Usar a padrão").on_click(
                        |_, window, cx| {
                            configure(window, cx, |config| config.downloads_dir = None);
                        },
                    ))
                })
                .child(
                    Button::new("downloads-folder")
                        .icon(IconName::Folder)
                        .label("Escolher")
                        .on_click(|_, window, cx| choose_downloads_folder(window, cx)),
                ),
        ))
        .child(setting_row(
            "Guardar o arquivo baixado",
            "Os jogos vêm compactados. Depois de extrair, o original só ocupa espaço.",
            Switch::new("keep-archives")
                .checked(config.keep_archives)
                .on_click(|checked, window, cx| {
                    let keep = *checked;
                    configure(window, cx, |config| config.keep_archives = keep);
                }),
        ))
}

fn choose_downloads_folder(window: &mut Window, cx: &mut App) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some("Escolher pasta".into()),
    });
    window
        .spawn(cx, async move |cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(folder) = paths.into_iter().next() else {
                return;
            };
            cx.update(|window, cx| {
                configure(window, cx, |config| config.downloads_dir = Some(folder));
            })
            .ok();
        })
        .detach();
}

/// The copies the app makes by itself, and where the catalogue is.
fn automatic_backups() -> impl IntoElement {
    let folder = |id: &'static str, dir: fn() -> Result<PathBuf>| {
        Button::new(id)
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

fn section(title: &'static str) -> Div {
    panel().flex_none().child(section_title(title))
}

fn setting_row(
    title: &'static str,
    description: impl Into<SharedString>,
    control: impl IntoElement,
) -> Div {
    h_flex()
        .justify_between()
        .gap_6()
        .child(
            v_flex().flex_1().min_w_0().child(title).child(
                div()
                    .text_step(theme::CAPTION)
                    .text_color(color(theme::MUTED))
                    .child(description.into()),
            ),
        )
        .child(div().flex_none().child(control))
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
