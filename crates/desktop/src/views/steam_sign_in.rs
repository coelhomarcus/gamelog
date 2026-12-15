//! Connecting the Steam account by a QR code that the phone app reads, as Steam's own apps sign in:
//! no key to create and no SteamID to look up. The dialog shows the code, asks Steam now and then
//! whether the user approved, and hands the session over to the settings, which keep it.

use std::{rc::Rc, time::Duration};

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, WindowExt as _, button::Button, h_flex, v_flex};
use gpui_kit::{prelude::*, *};
use qrcode::{Color, QrCode};
use uroboros_shared::SteamSession;

use crate::{
    api::Api,
    state::{AppState, flatten},
    theme::{self, TypeScale as _, color},
    widgets::{Soft as _, dialog_title, open_dialog, placeholder},
};

/// The white square the code is drawn on, the same while it waits, so that nothing moves.
const FRAME: Pixels = px(232.);
/// White modules around the code, which scanners need to find it.
const QUIET_ZONE: usize = 3;

type OnSession = Rc<dyn Fn(SteamSession, &mut Window, &mut App)>;

pub struct SteamSignInView {
    stage: Stage,
    on_session: OnSession,
    /// Asks Steam until the user approves. Dropped with the dialog, which stops it.
    polling: Option<Task<()>>,
}

enum Stage {
    Starting,
    Waiting { code: Code, scanned: bool },
    Failed(SharedString),
}

/// The modules of a QR code, dark or not, row after row.
struct Code {
    width: usize,
    dark: Vec<bool>,
}

impl Code {
    fn of(url: &str) -> Option<Self> {
        let code = QrCode::new(url.as_bytes()).ok()?;
        let dark = code
            .to_colors()
            .into_iter()
            .map(|c| c == Color::Dark)
            .collect();
        Some(Self {
            width: code.width(),
            dark,
        })
    }
}

impl SteamSignInView {
    /// Opens the dialog and starts the sign-in. `on_session` is called once the user approves.
    pub fn open(
        window: &mut Window,
        cx: &mut App,
        on_session: impl Fn(SteamSession, &mut Window, &mut App) + 'static,
    ) {
        let view = cx.new(|_| Self {
            stage: Stage::Starting,
            on_session: Rc::new(on_session),
            polling: None,
        });
        view.update(cx, |this, cx| this.start(window, cx));
        open_dialog(window, cx, move |dialog, _, _| {
            dialog
                .title(dialog_title("Conectar a Steam", None))
                .w(theme::DIALOG_SM)
                .centered()
                .child(view.clone())
        });
    }

    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(api) = AppState::get(cx).api() else {
            self.stage = Stage::Failed("O catálogo ainda não abriu.".into());
            return;
        };
        self.stage = Stage::Starting;
        cx.notify();
        self.polling = Some(cx.spawn_in(window, async move |this, cx| {
            let begun = flatten(api.spawn(Api::begin_steam_sign_in).await);
            let sign_in = match begun {
                Ok(sign_in) => sign_in,
                Err(error) => {
                    let message = format!("A Steam não começou a conexão: {error}");
                    this.update(cx, |this, cx| this.fail(message, cx)).ok();
                    return;
                }
            };
            this.update(cx, |this, cx| this.show(&sign_in.challenge_url, false, cx))
                .ok();
            let interval = Duration::from_secs_f32(sign_in.interval_secs);
            let mut client_id = sign_in.client_id;
            loop {
                cx.background_executor().timer(interval).await;
                let (asked, request_id) = (client_id.clone(), sign_in.request_id.clone());
                let polled = api
                    .spawn(move |api| api.poll_steam_sign_in(asked, request_id))
                    .await;
                let status = match flatten(polled) {
                    Ok(status) => status,
                    Err(error) => {
                        let message = format!("O QR não vale mais: {error}");
                        this.update(cx, |this, cx| this.fail(message, cx)).ok();
                        return;
                    }
                };
                client_id = status.client_id;
                let Some(session) = status.session else {
                    let shown = this.update(cx, |this, cx| {
                        let url = status.challenge_url.as_deref();
                        this.refresh(url, status.scanned, cx);
                    });
                    // Gone with its dialog: no one waits for the answer any more.
                    if shown.is_err() {
                        return;
                    }
                    continue;
                };
                this.update_in(cx, |this, window, cx| {
                    window.close_dialog(cx);
                    (this.on_session)(session, window, cx);
                })
                .ok();
                return;
            }
        }));
    }

    fn show(&mut self, url: &str, scanned: bool, cx: &mut Context<Self>) {
        match Code::of(url) {
            Some(code) => self.stage = Stage::Waiting { code, scanned },
            None => self.stage = Stage::Failed("O QR da Steam não pôde ser desenhado.".into()),
        }
        cx.notify();
    }

    /// Steam replaces the code now and then, and says when the phone read it.
    fn refresh(&mut self, url: Option<&str>, scanned: bool, cx: &mut Context<Self>) {
        if let Some(url) = url {
            return self.show(url, scanned, cx);
        }
        if let Stage::Waiting { scanned: shown, .. } = &mut self.stage
            && *shown != scanned
        {
            *shown = scanned;
            cx.notify();
        }
    }

    fn fail(&mut self, message: String, cx: &mut Context<Self>) {
        self.stage = Stage::Failed(message.into());
        self.polling = None;
        cx.notify();
    }
}

/// The code in black on white whatever the theme, which is what scanners read.
fn code_frame(code: Option<&Code>) -> AnyElement {
    let Some(code) = code else {
        return placeholder().size(FRAME).flex_none().into_any_element();
    };
    let modules = code.width + 2 * QUIET_ZONE;
    // Whole pixels, or the seams between modules show.
    let module = (f32::from(FRAME) / modules as f32).floor().max(2.);
    let rows = (0..code.width).map(|y| {
        h_flex().children((0..code.width).map(move |x| {
            let tone = if code.dark[y * code.width + x] {
                theme::QR_DARK
            } else {
                theme::QR_LIGHT
            };
            div().size(px(module)).flex_none().bg(color(tone))
        }))
    });
    div()
        .size(FRAME)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(theme::RADIUS)
        .bg(color(theme::QR_LIGHT))
        .child(v_flex().children(rows))
        .into_any_element()
}

fn step(number: &'static str, text: &'static str) -> impl IntoElement {
    h_flex()
        .gap_2()
        .items_start()
        .child(
            div()
                .flex_none()
                .w(px(18.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(theme::ACCENT))
                .child(number),
        )
        .child(div().flex_1().child(text))
}

impl Render for SteamSignInView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (code, status): (Option<&Code>, AnyElement) = match &self.stage {
            Stage::Starting => (None, waiting_line("Pedindo um QR à Steam…")),
            Stage::Waiting {
                code,
                scanned: false,
            } => (Some(code), waiting_line("Esperando você ler o QR…")),
            Stage::Waiting {
                code,
                scanned: true,
            } => (
                Some(code),
                waiting_line("QR lido. Aprove o acesso no celular."),
            ),
            Stage::Failed(message) => (
                None,
                v_flex()
                    .gap_2()
                    .items_start()
                    .child(
                        h_flex()
                            .gap_1p5()
                            .text_color(color(theme::DANGER))
                            .child(Icon::new(IconName::TriangleAlert).size_4())
                            .child(message.clone()),
                    )
                    .child(
                        Button::new("steam-sign-in-again")
                            .soft()
                            .label("Gerar outro QR")
                            .on_click(cx.listener(|this, _, window, cx| this.start(window, cx))),
                    )
                    .into_any_element(),
            ),
        };
        h_flex()
            .gap_6()
            .items_start()
            .child(code_frame(code))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_3()
                    .child(step("1", "Abra o app da Steam no celular."))
                    .child(step("2", "Toque em Steam Guard e no ícone de QR."))
                    .child(step("3", "Aponte para o código e aprove o acesso."))
                    .child(status)
                    .child(
                        div()
                            .text_step(theme::CAPTION)
                            .text_color(color(theme::MUTED))
                            .child(
                                "O Uroboros recebe um acesso que dura uns sete meses e nunca vê a \
                                 sua senha. Ele fica no Gerenciador de Credenciais do Windows, como \
                                 as chaves.",
                            ),
                    ),
            )
    }
}

/// One line, of a fixed height, so that the next one replacing it moves nothing.
fn waiting_line(text: &'static str) -> AnyElement {
    div()
        .h(px(26.))
        .flex()
        .items_center()
        .text_color(color(theme::MUTED))
        .child(text)
        .into_any_element()
}
