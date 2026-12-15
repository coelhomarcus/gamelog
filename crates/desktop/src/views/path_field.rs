//! The field of a file or a folder: typed, pasted or chosen in the window of Windows. Every path the
//! app asks for goes through it, so that they all look and work the same.

use std::{path::PathBuf, rc::Rc};

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon,
    button::Button,
    h_flex,
    input::{self, Input, InputEvent, InputState},
};
use gpui_kit::{prelude::*, *};

use crate::{
    state::notify_error,
    theme::{self, color},
    widgets::Soft as _,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    File,
    Folder,
}

type Choose = Rc<dyn Fn(PathBuf, &mut Window, &mut App)>;
type Clear = Rc<dyn Fn(&mut Window, &mut App)>;

/// Shows the path that is set and hands over another one that exists, whichever way it came. What
/// is refused leaves the field as it was.
#[derive(IntoElement)]
pub struct PathField {
    id: SharedString,
    kind: Kind,
    path: Option<PathBuf>,
    /// The text of a form, which reads it when it saves, in place of one this field keeps.
    input: Option<Entity<InputState>>,
    placeholder: SharedString,
    prompt: SharedString,
    actions: Vec<AnyElement>,
    on_choose: Choose,
    on_clear: Option<Clear>,
}

impl PathField {
    pub fn new(
        id: impl Into<SharedString>,
        kind: Kind,
        on_choose: impl Fn(PathBuf, &mut Window, &mut App) + 'static,
    ) -> Self {
        let (placeholder, prompt) = match kind {
            Kind::File => ("Nenhum arquivo escolhido", "Escolher arquivo"),
            Kind::Folder => ("Nenhuma pasta escolhida", "Escolher pasta"),
        };
        Self {
            id: id.into(),
            kind,
            path: None,
            input: None,
            placeholder: placeholder.into(),
            prompt: prompt.into(),
            actions: Vec::new(),
            on_choose: Rc::new(on_choose),
            on_clear: None,
        }
    }

    pub fn path(mut self, path: Option<PathBuf>) -> Self {
        self.path = path;
        self
    }

    pub fn input(mut self, input: &Entity<InputState>) -> Self {
        self.input = Some(input.clone());
        self
    }

    /// Of the button of the window that chooses.
    pub fn prompt(mut self, prompt: impl Into<SharedString>) -> Self {
        self.prompt = prompt.into();
        self
    }

    /// Another way to set the path, before the button that looks for it.
    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.actions.push(action.into_any_element());
        self
    }

    /// What an emptied field means. Without it, the path comes back.
    pub fn on_clear(mut self, on_clear: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_clear = Some(Rc::new(on_clear));
        self
    }
}

impl RenderOnce for PathField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            id,
            kind,
            path,
            input,
            placeholder,
            prompt,
            actions,
            on_choose,
            on_clear,
        } = self;
        let is_form = input.is_some();
        let input = input.unwrap_or_else(|| {
            let typed = window.use_keyed_state(id.clone(), cx, |window, cx| {
                Typed::new(kind, on_choose.clone(), window, cx)
            });
            typed.update(cx, |typed, cx| {
                typed.on_choose = on_choose.clone();
                typed.on_clear = on_clear;
                typed.show(path, placeholder, window, cx);
                typed.input.clone()
            })
        });
        let icon = match kind {
            Kind::File => IconName::FileText,
            Kind::Folder => IconName::Folder,
        };
        h_flex()
            .w_full()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    // Enter settles the path. Let through, it would also confirm the dialog around
                    // it, which does not have the path yet. A form reads it by itself.
                    .when(!is_form, |this| this.on_action(|_: &input::Enter, _, _| {}))
                    .child(
                        Input::new(&input).cleanable(is_form).prefix(
                            Icon::new(icon)
                                .size_4()
                                .flex_none()
                                .text_color(color(theme::MUTED)),
                        ),
                    ),
            )
            .children(actions)
            .child(
                Button::new(SharedString::from(format!("{id}-browse")))
                    .soft()
                    .label("Procurar…")
                    .on_click(move |_, window, cx| {
                        let on_choose = on_choose.clone();
                        pick(kind, prompt.clone(), window, cx, move |path, window, cx| {
                            on_choose(path, window, cx)
                        });
                    }),
            )
    }
}

/// What is in the field, which stands for a path only once the user is done with it.
struct Typed {
    input: Entity<InputState>,
    kind: Kind,
    /// The path the text was last set to. `None`: to be set again.
    shown: Option<Option<PathBuf>>,
    on_choose: Choose,
    on_clear: Option<Clear>,
    _done: Subscription,
}

impl Typed {
    fn new(kind: Kind, on_choose: Choose, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx));
        let done = cx.subscribe_in(&input, window, |this, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                this.settle(window, cx);
            }
        });
        Self {
            input,
            kind,
            shown: None,
            on_choose,
            on_clear: None,
            _done: done,
        }
    }

    /// Follows the path that is set, and leaves what is being typed alone while that is the same.
    fn show(
        &mut self,
        path: Option<PathBuf>,
        placeholder: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shown.as_ref() == Some(&path) {
            return;
        }
        let text = text_of(path.as_ref());
        self.input.update(cx, |input, cx| {
            input.set_placeholder(placeholder, window, cx);
            input.set_value(text, window, cx);
        });
        self.shown = Some(path);
    }

    /// Hands over what was typed if it is a path, and puts back the one that is set otherwise.
    fn settle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(shown) = self.shown.clone() else {
            return;
        };
        let typed = cleaned(&self.input.read(cx).value());
        if typed == text_of(shown.as_ref()) {
            return;
        }
        // Whoever is told decides: what they keep is what the next drawing shows.
        self.shown = None;
        cx.notify();
        if typed.is_empty() {
            if let Some(on_clear) = self.on_clear.clone() {
                window.defer(cx, move |window, cx| on_clear(window, cx));
            }
            return;
        }
        let (path, kind, on_choose) = (PathBuf::from(typed), self.kind, self.on_choose.clone());
        let looked_up = path.clone();
        let exists = cx.background_executor().spawn(async move {
            // One without its drive would be looked for wherever the app was started from.
            looked_up.is_absolute()
                && match kind {
                    Kind::File => looked_up.is_file(),
                    Kind::Folder => looked_up.is_dir(),
                }
        });
        window
            .spawn(cx, async move |cx| {
                let exists = exists.await;
                cx.update(|window, cx| match (exists, kind) {
                    (true, _) => on_choose(path, window, cx),
                    (false, Kind::File) => notify_error("Esse arquivo não existe.", window, cx),
                    (false, Kind::Folder) => notify_error("Essa pasta não existe.", window, cx),
                })
                .ok();
            })
            .detach();
    }
}

fn text_of(path: Option<&PathBuf>) -> String {
    path.map(|path| path.display().to_string())
        .unwrap_or_default()
}

/// "Copiar como caminho", in Windows, puts the path between quotes.
fn cleaned(text: &str) -> String {
    text.trim().trim_matches('"').trim().to_owned()
}

/// Asks for a file or a folder in the window of Windows, then does `then` with it.
pub fn pick(
    kind: Kind,
    prompt: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
    then: impl FnOnce(PathBuf, &mut Window, &mut App) + 'static,
) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: kind == Kind::File,
        directories: kind == Kind::Folder,
        multiple: false,
        prompt: Some(prompt.into()),
    });
    window
        .spawn(cx, async move |cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            cx.update(|window, cx| then(path, window, cx)).ok();
        })
        .detach();
}

#[cfg(test)]
mod tests {
    use super::cleaned;

    #[test]
    fn reads_a_path_as_windows_copies_it() {
        assert_eq!(cleaned(" \"C:\\Jogos\\Um jogo\" "), "C:\\Jogos\\Um jogo");
        assert_eq!(cleaned("C:\\Jogos"), "C:\\Jogos");
        assert_eq!(cleaned("  "), "");
    }
}
