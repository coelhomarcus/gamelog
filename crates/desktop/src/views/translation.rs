//! A description in English that the user may read in Portuguese. It is translated only when the
//! user asks, and once translated it opens in Portuguese.

use gpui_kit::assets::IconName;
use gpui_kit::component::{button::Button, h_flex};
use gpui_kit::{prelude::*, *};

use crate::{
    format,
    state::{AppState, Translated},
    theme::{self, TypeScale as _, color},
    widgets::Glassy as _,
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
    let ready = match &translated {
        Some(Translated::Ready(text)) => Some(text.clone()),
        _ => None,
    };
    // Lives while the text is shown. Without a choice, a text translated before is in Portuguese.
    let chosen =
        window.use_keyed_state(SharedString::from(format!("language-{key}")), cx, |_, _| {
            None::<bool>
        });
    let portuguese = chosen.read(cx).unwrap_or(ready.is_some());
    let failed = matches!(translated, Some(Translated::Failed(_)));
    // After a failure the text is still in English, so what is left to offer is another try.
    let to_portuguese = !portuguese || failed;
    let label = match (portuguese, failed) {
        (true, true) => "Tentar traduzir de novo",
        (true, false) => "Ver original",
        (false, _) => "Ler em português",
    };
    let switch = {
        let original = original.clone();
        let id = SharedString::from(format!("translate-{key}"));
        Button::new(id)
            .glassy()
            .icon(IconName::Languages)
            .label(label)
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
    let note = match (portuguese, translated) {
        (false, _) => None,
        (true, Some(Translated::Ready(_))) => Some(note("Traduzido pelo DeepL".into())),
        (true, Some(Translated::Failed(error))) => {
            Some(note(format!("Não foi possível traduzir: {error}").into()))
        }
        (true, _) => Some(note("Traduzindo…".into())),
    };
    Readable {
        text: match (portuguese, ready) {
            (true, Some(text)) => text,
            _ => original,
        },
        // In a column it would take the whole width.
        switch: Some(h_flex().flex_none().child(switch).into_any_element()),
        note,
    }
}
