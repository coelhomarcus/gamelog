//! Server connection, integrations, backups and preferences, one tab each.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context as _, Result, bail};
use chrono::Local;
use gamelog_shared::{BACKUP_VERSION, Backup, PlatformGame};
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

use crate::{
    api::Api,
    autostart, config, downloads, format,
    state::{AppState, Phase, SettingsTab, notify_error, set_hidden, submit},
    theme::{self, TypeScale as _, color},
    toast, update,
    views::{
        emulators::Emulators, game_form::text_input, platforms::NPSSO_PAGE, tiles::PAGE_PADDING,
    },
    widgets::{field, page_header, panel, section_title, tag},
};

pub struct SettingsView {
    server_url: Entity<InputState>,
    token: Entity<InputState>,
    connecting: bool,
    backing_up: bool,
    restoring: bool,
    /// Read from the registry when the screen is built, since Windows settings can change it too.
    autostart: bool,
    /// Finds account games to hide.
    hide_search: Entity<InputState>,
    _hide_search_changed: Subscription,
    emulators: Entity<Emulators>,
}

struct Integration {
    name: &'static str,
    purpose: &'static str,
    setup: &'static str,
    link: Option<(&'static str, &'static str)>,
    active: bool,
    /// It has credentials that stopped working.
    expired: bool,
}

impl SettingsView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let url = AppState::get(cx).config.server_url.clone();
        let has_token = AppState::get(cx).api().is_some();
        let hide_search = text_input("", "Buscar um jogo das contas para ocultar", window, cx);
        Self {
            server_url: text_input(&url, "https://gamelog.seudominio.com", window, cx),
            token: cx.new(|cx| {
                InputState::new(window, cx)
                    .masked(true)
                    .placeholder(if has_token {
                        "Salvo. Digite para trocar"
                    } else {
                        "O mesmo API_TOKEN do servidor"
                    })
            }),
            connecting: false,
            backing_up: false,
            restoring: false,
            autostart: autostart::is_enabled(),
            _hide_search_changed: cx.subscribe(&hide_search, |_, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            hide_search,
            emulators: cx.new(|cx| Emulators::new(window, cx)),
        }
    }

    /// Checks the address and token before saving them.
    fn connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let url = self.server_url.read(cx).value().trim().to_owned();
        let typed = self.token.read(cx).value().trim().to_owned();
        let Some(token) = (!typed.is_empty())
            .then_some(typed)
            .or_else(config::load_token)
        else {
            return notify_error("Informe o token.", window, cx);
        };
        let api = match Api::new(&url, &token) {
            Ok(api) => api,
            Err(error) => return notify_error(error.to_string(), window, cx),
        };
        self.connecting = true;
        cx.notify();
        let request = api.spawn(Api::integrations);
        cx.spawn_in(window, async move |this, cx| {
            let result = crate::state::flatten(request.await);
            this.update_in(cx, |this, window, cx| {
                this.connecting = false;
                cx.notify();
                if let Err(error) = result {
                    return notify_error(error.to_string(), window, cx);
                }
                let state = AppState::global(cx);
                let saved = state.update(cx, |state, _| {
                    state.config.server_url = url;
                    state.config.save()
                });
                if let Err(error) = saved.and_then(|()| config::save_token(&token)) {
                    notify_error(format!("Não foi possível salvar: {error}"), window, cx);
                }
                this.token
                    .update(cx, |input, cx| input.set_value("", window, cx));
                state.update(cx, |state, cx| state.connect(api, cx));
                toast::success("Conectado ao servidor", window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Asks where to save, then downloads the backup and writes it there.
    fn save_backup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(api) = AppState::get(cx).api() else {
            return notify_error("Configure o servidor primeiro.", window, cx);
        };
        let name = format!("gamelog-backup-{}.json", Local::now().format("%Y-%m-%d"));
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
            "O catálogo do servidor será apagado e trocado pelo backup de {} às {}: {}, {} e {}. \
             Não dá para desfazer. Se quiser guardar o que está no servidor agora, salve um backup antes.",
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
                .title("Restaurar o backup?")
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

    fn connection(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (icon, tint, text): (IconName, u32, SharedString) = match &AppState::get(cx).phase {
            Phase::Setup => (
                IconName::CircleDashed,
                theme::MUTED,
                "Ainda não conectado".into(),
            ),
            Phase::Loading => (IconName::CircleDashed, theme::MUTED, "Conectando...".into()),
            Phase::Ready => (IconName::CircleCheck, theme::SUCCESS, "Conectado".into()),
            Phase::Failed(message) => (IconName::CircleX, theme::DANGER, message.clone()),
        };
        section("Servidor")
            .child(field("Endereço", Input::new(&self.server_url)))
            .child(field("Token", Input::new(&self.token).mask_toggle()))
            .child(
                h_flex()
                    .gap_4()
                    .child(
                        Button::new("connect")
                            .primary()
                            .label("Salvar e conectar")
                            .loading(self.connecting)
                            .disabled(self.connecting)
                            .on_click(cx.listener(|this, _, window, cx| this.connect(window, cx))),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .min_w_0()
                            .child(Icon::new(icon).size_4().text_color(color(tint)))
                            .child(text),
                    ),
            )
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
                "Copia para um arquivo tudo o que o servidor guarda: jogos, zerados, jogos das contas, vínculos e ocultos.",
                Button::new("backup")
                    .icon(IconName::ArrowDown)
                    .label("Salvar backup")
                    .loading(self.backing_up)
                    .disabled(self.backing_up || !connected)
                    .on_click(cx.listener(|this, _, window, cx| this.save_backup(window, cx))),
            ))
            .child(setting_row(
                "Restaurar uma cópia",
                "Troca todo o catálogo do servidor pelo de um arquivo de backup. Pede confirmação antes.",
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
                .child(tag(format::platform(game.platform)))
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
                        .text_sm()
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
                "Abre o GameLog quando você entra no Windows.",
                Switch::new("autostart")
                    .checked(self.autostart)
                    .on_click(cx.listener(|this, checked: &bool, window, cx| {
                        this.set_autostart(*checked, window, cx);
                    })),
            ))
            .child(setting_row(
                "Fechar para a bandeja",
                "Fechar a janela deixa o GameLog na área de notificação. Para sair, use Sair no menu do ícone.",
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
            SettingsTab::General => ("Geral", "Como o aplicativo se comporta"),
            SettingsTab::Games => ("Jogos", "Para onde vão os downloads e o que abre cada jogo"),
            SettingsTab::Server => ("Servidor", "Onde fica o seu catálogo"),
            SettingsTab::Integrations => ("Integrações", "O que o servidor consegue consultar"),
            SettingsTab::Hidden => ("Jogos ocultos", "O que você não quer ver nas contas"),
            SettingsTab::Backup => ("Backup", "Uma cópia de tudo, e como voltar a ela"),
        };
        let parts: Vec<AnyElement> = match tab {
            SettingsTab::General => vec![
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
            SettingsTab::Server => vec![self.connection(cx).into_any_element()],
            SettingsTab::Integrations => vec![integrations(cx).into_any_element()],
            SettingsTab::Hidden => vec![self.hidden_games(cx).into_any_element()],
            SettingsTab::Backup => vec![self.backup(cx).into_any_element()],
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
                    this.child(Button::new("default-folder").ghost().label("Usar a padrão").on_click(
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

fn integrations(cx: &App) -> impl IntoElement + use<> {
    let status = AppState::get(cx).integrations;
    let items = [
        Integration {
            name: "IGDB",
            purpose: "Capas e informações de quase todos os jogos",
            setup: "Crie um aplicativo na Twitch e defina IGDB_CLIENT_ID e IGDB_CLIENT_SECRET.",
            link: Some(("Console da Twitch", "https://dev.twitch.tv/console/apps")),
            active: status.igdb,
            expired: false,
        },
        Integration {
            name: "VNDB",
            purpose: "Sua lista, progresso e wishlist. A busca de visual novels funciona sem configurar",
            setup: "Defina VNDB_USER com seu nome de usuário ou id. Se a lista for privada, crie um token no seu perfil, em Applications, e defina também VNDB_TOKEN.",
            link: Some(("Abrir o VNDB", "https://vndb.org")),
            active: status.vndb,
            expired: false,
        },
        Integration {
            name: "Steam",
            purpose: "Seus jogos, os da Família Steam, horas, conquistas, wishlist e amigos. A busca na loja e os preços em reais funcionam sem chave",
            setup: "Defina STEAM_API_KEY e STEAM_ID, e deixe os detalhes de jogos públicos no perfil. A wishlist e a lista de amigos também precisam estar públicas.",
            link: Some(("Chave da Steam", "https://steamcommunity.com/dev/apikey")),
            active: status.steam,
            expired: false,
        },
        Integration {
            name: "PlayStation",
            purpose: "Seus jogos, horas, troféus, wishlist e amigos",
            setup: "Entre em playstation.com, abra o link, copie o valor npsso e defina PSN_NPSSO. Ele expira depois de uns dois meses e vale como uma senha. Se a sua loja não for a do Brasil, defina também PSN_LOCALE, como en-US.",
            link: Some(("Página do npsso", NPSSO_PAGE)),
            active: status.playstation && !status.playstation_expired,
            expired: status.playstation_expired,
        },
        Integration {
            name: "JAST Store",
            purpose: "Os jogos que você comprou, para baixar e jogar por aqui",
            setup: "Defina JAST_EMAIL e JAST_PASSWORD, os mesmos com que você entra na loja. Ela não oferece outra forma de acesso.",
            link: Some(("Abrir a JAST Store", "https://jaststore.com")),
            active: status.jast,
            expired: false,
        },
        Integration {
            name: "SteamGridDB",
            purpose: "Capas e banners alternativos",
            setup: "Defina STEAMGRIDDB_API_KEY.",
            link: Some((
                "Chave do SteamGridDB",
                "https://www.steamgriddb.com/profile/preferences/api",
            )),
            active: status.steamgriddb,
            expired: false,
        },
        Integration {
            name: "iiDB",
            purpose: "Mais capas e banners, principalmente de consoles antigos",
            setup: "Entre com sua conta iiSU no site, copie a chave de API no seu perfil e defina IIDB_API_KEY.",
            link: Some(("Abrir o iiDB", "https://iisu.network")),
            active: status.iidb,
            expired: false,
        },
        Integration {
            name: "HowLongToBeat",
            purpose: "Tempo para zerar quando o IGDB não tem. Não usa chave, mas depende do site, que muda sem aviso",
            setup: "",
            link: None,
            active: true,
            expired: false,
        },
    ];
    section("Integrações")
        .child(
            div()
                .text_color(color(theme::MUTED))
                .child("As chaves ficam só no servidor, como variáveis de ambiente no Dokploy."),
        )
        .children(items.into_iter().enumerate().map(|(index, item)| {
            h_flex()
                .items_start()
                .when(index > 0, |this| {
                    this.pt_4().border_t_1().border_color(color(theme::BORDER))
                })
                .gap_3()
                .child(
                    Icon::new(if item.active {
                        IconName::CircleCheck
                    } else {
                        IconName::CircleDashed
                    })
                    .size_4()
                    .mt_0p5()
                    .text_color(color(if item.active {
                        theme::SUCCESS
                    } else {
                        theme::MUTED
                    })),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            h_flex()
                                .gap_2()
                                .child(div().font_weight(FontWeight::MEDIUM).child(item.name))
                                .child(div().text_color(color(theme::MUTED)).child(
                                    if item.active {
                                        "Ativo"
                                    } else if item.expired {
                                        "Acesso vencido"
                                    } else {
                                        "Não configurado"
                                    },
                                )),
                        )
                        .child(div().text_color(color(theme::MUTED)).child(item.purpose))
                        .when(!item.active, |this| {
                            this.child(div().child(item.setup)).children(item.link.map(
                                |(label, url)| {
                                    div().child(Link::new(item.name).href(url).child(label))
                                },
                            ))
                        }),
                )
        }))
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
            "GameLog",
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
            format!("{version} A {new} já foi baixada e entra quando o GameLog fechar.")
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
        .child(setting_row("GameLog", status, action))
        .child(setting_row(
            "Atualizar sozinho",
            "Baixa a versão nova enquanto o GameLog está aberto e instala quando ele fecha.",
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
    panel()
        .flex_none()
        .child(section_title(title).text_step(theme::SECTION))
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
                    .text_sm()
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
        move |api| api.restore(content),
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
        serde_json::from_str(&content).context("Esse arquivo não é um backup do GameLog.")?;
    if backup.version > BACKUP_VERSION {
        bail!("Esse backup é de uma versão mais nova do GameLog. Atualize o app e o servidor.");
    }
    Ok((content, backup))
}

/// Where the save dialog opens. Windows falls back to its own choice when it does not exist.
fn documents() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(|home| PathBuf::from(home).join("Documents"))
        .unwrap_or_default()
}
