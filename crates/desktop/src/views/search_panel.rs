//! Search in the metadata providers. Used to add games and to fix the metadata of one.

use std::{rc::Rc, time::Duration};

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon, WindowExt as _,
    button::Button,
    h_flex,
    input::{Input, InputEvent, InputState},
    scroll::ScrollableElement as _,
    spinner::Spinner,
    v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{Provider, SearchResult};

use crate::{
    api::ApiError,
    format,
    nav::Route,
    state::{AppState, flatten},
    theme::{self, TypeScale as _, color},
    widgets::{Soft as _, choice, choices, cover_image, empty_state, tag},
};

/// Pause in the typing that starts a search.
const TYPING_PAUSE: Duration = Duration::from_millis(450);

type OnPick = Rc<dyn Fn(&SearchResult, &mut Window, &mut App)>;
type OnKnown = Rc<dyn Fn(i64, &mut Window, &mut App)>;

/// A button beside each result.
struct Pick {
    label: &'static str,
    icon: Option<IconName>,
    run: OnPick,
}

pub struct SearchPanel {
    input: Entity<InputState>,
    /// Draw the input here. The search screen draws it in the title bar instead.
    show_input: bool,
    /// `None` until the user picks one; see [`Self::provider`].
    provider: Option<Provider>,
    results: Results,
    picks: Vec<Pick>,
    /// Takes the place of the picks in a result that is already in the catalogue.
    known: Option<(&'static str, OnKnown)>,
    /// Asked while nothing is typed.
    question: &'static str,
    /// Replacing the task cancels the previous search.
    search: Option<Task<()>>,
    _input_changed: Subscription,
}

enum Results {
    Idle,
    Loading,
    Ready(Vec<SearchResult>),
    Failed(ApiError),
}

impl SearchPanel {
    pub fn new(
        input: Entity<InputState>,
        pick_label: &'static str,
        on_pick: impl Fn(&SearchResult, &mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut panel = Self {
            _input_changed: cx.subscribe(&input, |this, _, event, cx| match event {
                InputEvent::PressEnter { .. } => this.run(cx),
                InputEvent::Change => this.run_after_pause(cx),
                _ => {}
            }),
            input,
            show_input: false,
            provider: None,
            results: Results::Idle,
            picks: vec![Pick {
                label: pick_label,
                icon: None,
                run: Rc::new(on_pick),
            }],
            known: None,
            question: "Procure um jogo",
            search: None,
        };
        panel.run(cx);
        panel
    }

    pub fn with_input(mut self) -> Self {
        self.show_input = true;
        self
    }

    pub fn asking(mut self, question: &'static str) -> Self {
        self.question = question;
        self
    }

    /// Something else to do with a result, less likely than what the panel is for.
    pub fn or(
        mut self,
        label: &'static str,
        icon: IconName,
        on_pick: impl Fn(&SearchResult, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.picks.push(Pick {
            label,
            icon: Some(icon),
            run: Rc::new(on_pick),
        });
        self
    }

    /// What to do with a result the catalogue already has, instead of offering it as new.
    pub fn when_known(
        mut self,
        label: &'static str,
        on_known: impl Fn(i64, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.known = Some((label, Rc::new(on_known)));
        self
    }

    /// The integrations are only known after the first load, so the default is not stored.
    fn provider(&self, cx: &App) -> Provider {
        self.provider
            .unwrap_or(if AppState::get(cx).integrations.igdb {
                Provider::Igdb
            } else {
                Provider::Steam
            })
    }

    fn run_after_pause(&mut self, cx: &mut Context<Self>) {
        if self.input.read(cx).value().trim().is_empty() {
            return self.run(cx);
        }
        self.results = Results::Loading;
        cx.notify();
        self.search = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TYPING_PAUSE).await;
            this.update(cx, Self::run).ok();
        }));
    }

    /// Searches for what the input holds now.
    pub fn run(&mut self, cx: &mut Context<Self>) {
        let query = self.input.read(cx).value().trim().to_owned();
        if query.is_empty() {
            self.results = Results::Idle;
            self.search = None;
            return cx.notify();
        }
        let Some(api) = AppState::get(cx).api() else {
            return;
        };
        let provider = self.provider(cx);
        let request = api.spawn(move |api| api.search(provider, query));
        self.results = Results::Loading;
        self.search = Some(cx.spawn(async move |this, cx| {
            let result = flatten(request.await);
            this.update(cx, |this, cx| {
                this.results = match result {
                    Ok(results) => Results::Ready(results),
                    Err(error) => Results::Failed(error),
                };
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn results(&self, cx: &mut Context<Self>) -> AnyElement {
        match &self.results {
            Results::Idle => empty_state(
                IconName::Search,
                self.question,
                "IGDB cobre quase tudo, VNDB é melhor para visual novels e Steam para PC.",
            )
            .into_any_element(),
            Results::Loading => h_flex()
                .flex_1()
                .justify_center()
                .py_16()
                .child(Spinner::new())
                .into_any_element(),
            Results::Failed(error) => {
                let text = match error {
                    ApiError::NotConfigured(_) => format!(
                        "Falta a chave da {} em Configurações > Integrações, onde está como obter.",
                        format::provider(self.provider(cx))
                    ),
                    other => other.to_string(),
                };
                empty_state(IconName::TriangleAlert, "A busca não funcionou", text)
                    .into_any_element()
            }
            Results::Ready(results) if results.is_empty() => empty_state(
                IconName::SearchX,
                "Nenhum resultado",
                "Tente o título original ou outro provedor.",
            )
            .into_any_element(),
            Results::Ready(results) => {
                let rows: Vec<AnyElement> = results
                    .clone()
                    .into_iter()
                    .enumerate()
                    .map(|(index, result)| self.row(index, result, cx))
                    .collect();
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .pr(theme::SCROLL_GUTTER)
                    .children(rows)
                    .into_any_element()
            }
        }
    }

    /// The buttons of a result: what to do with it or, when the catalogue has it, with that game.
    fn actions(&self, index: usize, result: &SearchResult, cx: &App) -> Vec<Button> {
        let known = self
            .known
            .as_ref()
            .and_then(|(label, run)| Some((*label, run.clone(), known_game(result, cx)?)));
        if let Some((label, run, id)) = known {
            return vec![
                Button::new(("known", index))
                    .label(label)
                    .on_click(move |_, window, cx| run(id, window, cx)),
            ];
        }
        (self.picks.iter().enumerate().rev())
            .map(|(which, pick)| {
                let run = pick.run.clone();
                let result = result.clone();
                let id = ElementId::NamedInteger(pick.label.into(), index as u64);
                Button::new(id)
                    .label(pick.label)
                    .when(which > 0, |this| this.soft())
                    .when_some(pick.icon, |this, icon| this.icon(icon))
                    .on_click(move |_, window, cx| run(&result, window, cx))
            })
            .collect()
    }

    fn row(&self, index: usize, result: SearchResult, cx: &mut App) -> AnyElement {
        let details: Vec<String> = result
            .release_date
            .map(format::date)
            .into_iter()
            .chain(result.developer.clone())
            .collect();
        let actions = self.actions(index, &result, cx);
        h_flex()
            .flex_none()
            .items_start()
            .gap_4()
            .py_4()
            .pr_3()
            .border_b_1()
            .border_color(color(theme::BORDER))
            .child(cover_image(
                &result.title,
                result.cover_url.as_deref(),
                result.cover_explicit,
                px(76.),
                cx,
            ))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        div()
                            .text_step(theme::BODY)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color(theme::STRONG))
                            .child(result.title),
                    )
                    .child(
                        div()
                            .text_step(theme::CAPTION)
                            .text_color(color(theme::MUTED))
                            .child(details.join(", ")),
                    )
                    .children(result.summary.map(|summary| {
                        div()
                            .text_step(theme::CAPTION)
                            .text_color(color(theme::MUTED))
                            .line_clamp(2)
                            .text_ellipsis()
                            .child(summary.replace(['\r', '\n'], " "))
                    }))
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_1()
                            .children(result.platforms.into_iter().take(8).map(tag)),
                    ),
            )
            .child(h_flex().flex_none().gap_2().children(actions))
            .into_any_element()
    }
}

impl Render for SearchPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let providers = [Provider::Igdb, Provider::Vndb, Provider::Steam];
        let current = self.provider(cx);
        v_flex()
            .size_full()
            .min_h_0()
            .when(self.show_input, |this| this.pt_2())
            .gap_3()
            .child(
                h_flex()
                    .flex_none()
                    .gap_2()
                    .when(self.show_input, |this| {
                        this.child(div().flex_1().min_w_0().child(
                            Input::new(&self.input).prefix(Icon::new(IconName::Search).size_4()),
                        ))
                    })
                    .child(choices(providers.into_iter().map(|provider| {
                        choice(
                            provider.as_str(),
                            format::provider(provider),
                            current == provider,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.provider = Some(provider);
                            this.run(cx);
                        }))
                    }))),
            )
            .child(self.results(cx))
    }
}

/// Goes to the page of a game the search found in the catalogue.
pub fn open_known(id: i64, window: &mut Window, cx: &mut App) {
    // The search may be in a dialog, which would stay over the page.
    if window.has_active_dialog(cx) {
        window.close_dialog(cx);
    }
    AppState::navigate(Route::Game(id), cx);
}

fn known_game(result: &SearchResult, cx: &App) -> Option<i64> {
    AppState::get(cx)
        .library
        .games
        .iter()
        .find(|game| match result.provider {
            Provider::Igdb => {
                game.data.igdb_id.map(|id| id.to_string()).as_ref() == Some(&result.external_id)
            }
            Provider::Vndb => game.data.vndb_id.as_ref() == Some(&result.external_id),
            Provider::Steam => {
                game.data.steam_app_id.map(|id| id.to_string()).as_ref()
                    == Some(&result.external_id)
            }
        })
        .map(|game| game.id)
}
