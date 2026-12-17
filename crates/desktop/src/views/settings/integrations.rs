//! The integrations tab: the keys and accounts of each service, one card each.

use crate::widgets::Button;
use gpui_kit::assets::IconName;
use gpui_kit::component::{Disableable as _, Icon, h_flex, input::Input, link::Link, v_flex};
use gpui_kit::{prelude::*, *};
use uroboros_backend::config::ProviderSettings;
use uroboros_shared::IntegrationStatus;

use super::SettingsView;
use crate::{
    api::runtime,
    config::{self},
    format::bytes,
    grow::grow,
    logos::Logo,
    state::{AppState, notify_error},
    theme::{self, TypeScale as _, color},
    toast,
    views::platforms::NPSSO_PAGE,
    widgets::{
        Glassy as _, accent_edge, accent_sheen, block_title, meter, panel, section_title, tag,
    },
};

impl SettingsView {
    pub(super) fn fill(&self, name: &str, value: &str, window: &mut Window, cx: &mut App) {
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

    /// Where the keys are kept, and that none of them is needed.
    /// The integrations of `group`, under a title that says what they bring.
    pub(super) fn integration_group(
        &self,
        group: Group,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let (title, about) = match group {
            Group::Accounts => ("Contas", "Os jogos que você tem em cada loja e serviço."),
            Group::Boxes => (
                "Visualização 3D",
                "Ao ativar o 3D, você baixa o índice do LaunchBox. As outras fontes são consultadas ao abrir a página de um jogo.",
            ),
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
            .chain((group == Group::Boxes).then(|| launchbox(window, cx).into_any_element()))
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
                .border_1()
                .border_color(accent_edge())
                .bg(accent_sheen())
                .text_step(theme::LABEL)
                .text_color(color(theme::STRONG))
                .child("Recomendada")
        });
        let header = h_flex()
            .gap_3()
            .child(match item.logo {
                Some(logo) => logo.tile(px(40.)).into_any_element(),
                None => h_flex()
                    .justify_center()
                    .flex_none()
                    .size(px(40.))
                    .rounded(theme::RADIUS_SM)
                    .bg(accent_sheen())
                    .text_color(color(theme::STRONG))
                    .child(Icon::new(IconName::Box).size_6())
                    .into_any_element(),
            })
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
            .child(status_pill(
                active,
                expired,
                item.group == Group::Boxes && !AppState::get(cx).config.show_3d_boxes,
            ));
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
                                    .accented()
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
}

/// What a service brings, which groups them on the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Group {
    /// The games the user has, in a store or a list.
    Accounts,
    /// Covers, banners, descriptions and times of the catalogue.
    Metadata,
    Boxes,
}

/// A provider and what it needs, one card of the integrations. Every one is optional: the app works
/// without any, and each adds what it says.
pub(super) struct Integration {
    name: &'static str,
    logo: Option<Logo>,
    group: Group,
    /// Most of the catalogue leans on it, so it is the one to set up first.
    is_recommended: bool,
    purpose: &'static str,
    setup: &'static str,
    link: Option<(&'static str, &'static str)>,
    pub(super) fields: &'static [ProviderField],
}

pub(super) struct ProviderField {
    /// As in `ProviderSettings::fields_mut`.
    pub(super) name: &'static str,
    label: &'static str,
    pub(super) placeholder: &'static str,
    /// Under the field, when there is something to know of it.
    hint: &'static str,
    pub(super) secret: bool,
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

pub(super) const INTEGRATIONS: [Integration; 9] = [
    Integration {
        name: "Steam",
        logo: Some(Logo::Steam),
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
        logo: Some(Logo::Playstation),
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
        name: "VNDB",
        logo: Some(Logo::Vndb),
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
        logo: Some(Logo::Igdb),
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
        logo: Some(Logo::SteamGridDb),
        group: Group::Metadata,
        is_recommended: false,
        purpose: "Capas, banners e logotipos alternativos.",
        setup: "Crie a chave nas preferências do seu perfil. É gratuita.",
        link: Some((
            "Chave do SteamGridDB",
            "https://www.steamgriddb.com/profile/preferences/api",
        )),
        fields: &[ProviderField::secret("STEAMGRIDDB_API_KEY", "Chave da API")],
    },
    Integration {
        name: "RAWG",
        logo: Some(Logo::Rawg),
        group: Group::Metadata,
        is_recommended: false,
        purpose: "Mais banners: a arte da página de cada jogo e as capturas de tela.",
        setup: "Crie uma conta no RAWG e copie a chave na página da API. É gratuita.",
        link: Some(("Chave do RAWG", "https://rawg.io/apidocs")),
        fields: &[ProviderField::secret("RAWG_API_KEY", "Chave da API")],
    },
    Integration {
        name: "DeepL",
        logo: Some(Logo::DeepL),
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
        logo: Some(Logo::HowLongToBeat),
        group: Group::Metadata,
        is_recommended: false,
        purpose: "Tempo para zerar quando o IGDB não tem. Não usa chave, mas depende do site, que \
                  muda sem aviso.",
        setup: "",
        link: None,
        fields: &[],
    },
    Integration {
        name: "GameTDB",
        logo: None,
        group: Group::Boxes,
        is_recommended: false,
        purpose: "Capas e discos originais de jogos de GameCube e Wii.",
        setup: "Imagens fornecidas pelo GameTDB. O acesso é gratuito e dispensa cadastro.",
        link: Some(("Visitar o GameTDB", "https://www.gametdb.com/")),
        fields: &[],
    },
];

/// Whether a provider works, in a word and a colour.
fn status_pill(active: bool, expired: bool, disabled: bool) -> Div {
    let (icon, tint, label) = if disabled {
        (IconName::CircleDashed, theme::MUTED, "3D desativado")
    } else if active {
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
        "SteamGridDB" => (status.steamgriddb, false),
        "RAWG" => (status.rawg, false),
        "DeepL" => (status.deepl, false),
        _ => (true, false),
    }
}

/// This provider needs no credentials. Its index can take several minutes to arrive.
fn launchbox(window: &mut Window, cx: &mut App) -> Div {
    use uroboros_backend::sync::BoxPhase;
    let state = AppState::get(cx);
    let enabled = state.config.show_3d_boxes;
    let index = &state.box_index;
    let last = index.last_read.map_or_else(
        || "Ainda não houve uma leitura completa".to_string(),
        |date| {
            format!(
                "Última leitura em {}",
                date.with_timezone(&chrono::Local)
                    .format("%d/%m/%Y às %H:%M")
            )
        },
    );
    let mut details = v_flex().gap_2().text_step(theme::BODY);
    let (status, tint) = match &index.phase {
        BoxPhase::Idle if !enabled => ("Desativado", theme::MUTED),
        BoxPhase::Idle => ("Aguardando", theme::MUTED),
        BoxPhase::Downloading { received, total } => {
            let amount = bytes(*received);
            let label = match total {
                Some(total) => format!("{amount} de {}", bytes(*total)),
                None => format!("{amount} recebidos · tamanho total desconhecido"),
            };
            details = details.child(
                h_flex()
                    .gap_3()
                    .child(
                        div().flex_1().child(match total {
                            Some(size) => {
                                meter(*received as f32 / *size as f32, color(theme::ACCENT))
                                    .into_any_element()
                            }
                            None => crate::widgets::placeholder()
                                .w_full()
                                .h(px(4.))
                                .into_any_element(),
                        }),
                    )
                    .child(
                        div()
                            .text_step(theme::LABEL)
                            .text_color(color(theme::TEXT))
                            .child(label),
                    ),
            );
            ("Baixando índice", theme::ACCENT)
        }
        BoxPhase::Reading => ("Lendo arquivo", theme::ACCENT),
        BoxPhase::Writing => ("Salvando índice", theme::ACCENT),
        BoxPhase::Ready => ("Índice pronto", theme::SUCCESS),
        BoxPhase::Failed { during, error } => {
            use crate::hint::Hint as _;
            use uroboros_backend::sync::BoxStep;
            let reason = match during {
                BoxStep::Checking => "Não foi possível consultar a última leitura no catálogo.",
                BoxStep::Downloading => "Não foi possível baixar o índice do LaunchBox.",
                BoxStep::Reading => "Não foi possível ler o arquivo baixado do LaunchBox.",
                BoxStep::Writing => "Não foi possível salvar o novo índice no catálogo.",
            };
            details = details.child(
                div()
                    .id("launchbox-error")
                    .text_color(color(theme::DANGER))
                    .child(reason)
                    .hint(error.clone()),
            );
            ("Falha na atualização", theme::DANGER)
        }
    };
    let header = h_flex().gap_3()
        .child(h_flex().justify_center().flex_none().size(px(40.)).rounded(theme::RADIUS_SM)
            .bg(accent_sheen()).text_color(color(theme::STRONG)).child(Icon::new(IconName::Box).size_6()))
        .child(v_flex().flex_1().min_w_0().gap_0p5().child(block_title("LaunchBox"))
            .child(div().text_step(theme::BODY).text_color(color(theme::MUTED))
                .child(if enabled {
                    "Caixas, discos e cartuchos em 3D. O índice é atualizado a cada 30 dias."
                } else {
                    "Visualização 3D de caixas, discos e cartuchos. O primeiro download passa de 100 MB."
                })))
        .child(div().flex_none().px_2().py_1().rounded_full().bg(color(tint).opacity(0.12))
            .text_step(theme::LABEL).text_color(color(tint)).child(status))
        .child(super::general::boxes_switch(cx));
    details = details.child(
        div()
            .text_step(theme::LABEL)
            .text_color(color(theme::MUTED))
            .child(last),
    );
    panel().child(header).when(enabled, |panel| {
        panel.child(grow("launchbox-index", details, window, cx))
    })
}
