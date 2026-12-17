//! A description in English that the user may read in Portuguese. It is translated only when the
//! user asks, and once translated it opens in Portuguese.

use gpui_kit::assets::IconName;
use gpui_kit::{prelude::*, *};

use crate::{
    format,
    state::{AppState, Translated},
    theme::{self, TypeScale as _, color},
    widgets::{Button, Glassy as _},
};

/// A text as the user reads it now.
pub struct Readable {
    pub text: String,
    /// Goes to the other language, when the text can be translated. Small, as the text is what
    /// matters: it says what a click brings, not which of the two is on.
    pub switch: Option<AnyElement>,
    /// Says the text was translated, is being translated or could not be.
    pub note: Option<AnyElement>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Translate,
    Waiting,
    Original,
    Retry,
}

impl Action {
    fn of(choice: Option<bool>, translation: Option<&Translated>) -> Self {
        match translation {
            Some(Translated::Pending) => Self::Waiting,
            Some(Translated::Ready(_)) if choice != Some(false) => Self::Original,
            Some(Translated::Failed(_)) if choice == Some(true) => Self::Retry,
            _ => Self::Translate,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Translate => "Ler em português",
            Self::Waiting => "Traduzindo…",
            Self::Original => "Ver original",
            Self::Retry => "Tentar novamente",
        }
    }
}

/// `key` tells apart the texts on screen, so each keeps the language chosen for it.
pub fn readable(key: &str, text: &str, window: &mut Window, cx: &mut App) -> Readable {
    let original = text.trim().to_owned();
    let state = AppState::get(cx);
    if !state.integrations.deepl || original.is_empty() || !format::looks_english(&original) {
        return Readable {
            text: original,
            switch: None,
            note: None,
        };
    }
    let translated = state.translations.get(&original).cloned();
    if translated.is_none() {
        // A translation made before is free to look up. Deferred, as the state cannot change while
        // the screen is being drawn.
        let text = original.clone();
        cx.defer(move |cx| {
            AppState::global(cx).update(cx, |state, cx| state.look_up_translation(&text, cx));
        });
    }
    // Lives while the text is shown. Without a choice, a text translated before is in Portuguese.
    let chosen =
        window.use_keyed_state(SharedString::from(format!("language-{key}")), cx, |_, _| {
            None::<bool>
        });
    let action = Action::of(*chosen.read(cx), translated.as_ref());
    let waiting = action == Action::Waiting;
    let to_portuguese = action != Action::Original;
    let switch = {
        let original = original.clone();
        let id = SharedString::from(format!("translate-{key}"));
        Button::new(id)
            .glassy()
            .flex_none()
            .icon(if action == Action::Retry {
                IconName::RefreshCw
            } else {
                IconName::Languages
            })
            .label(action.label())
            .loading(waiting)
            .on_click(move |_, _, cx| {
                chosen.update(cx, |chosen, cx| {
                    *chosen = Some(to_portuguese);
                    cx.notify();
                });
                if to_portuguese {
                    AppState::global(cx).update(cx, |state, cx| state.translate(&original, cx));
                }
            })
    };
    let note = |text: SharedString| {
        div()
            .text_step(theme::LABEL)
            .text_color(color(theme::MUTED))
            .child(text)
            .into_any_element()
    };
    let (text, note) = match (action, translated) {
        (Action::Original, Some(Translated::Ready(text))) => {
            (text, Some(note("Traduzido pelo DeepL".into())))
        }
        (Action::Retry, Some(Translated::Failed(error))) => (
            original,
            Some(note(format!("Não foi possível traduzir: {error}").into())),
        ),
        _ => (original, None),
    };
    Readable {
        text,
        switch: Some(switch.into_any_element()),
        note,
    }
}

#[cfg(test)]
mod tests {
    use super::{Action, Translated};

    #[test]
    fn original_is_only_offered_while_showing_the_translation() {
        assert_eq!(
            Action::of(None, Some(&Translated::Checking)),
            Action::Translate
        );
        assert_eq!(
            Action::of(Some(true), Some(&Translated::Pending)),
            Action::Waiting
        );
        assert_eq!(
            Action::of(Some(true), Some(&Translated::Failed("timeout".into()))),
            Action::Retry
        );
        let translated = Translated::Ready("translation".into());
        assert_eq!(Action::of(None, Some(&translated)), Action::Original);
        assert_eq!(Action::of(Some(true), Some(&translated)), Action::Original);
        assert_eq!(
            Action::of(Some(false), Some(&translated)),
            Action::Translate
        );
    }
}
