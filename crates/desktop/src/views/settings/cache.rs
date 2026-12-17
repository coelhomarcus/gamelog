//! Disk usage and cleanup, both overall and by the purpose of the image.
use crate::widgets::Button;
use gpui_kit::component::{Disableable as _, h_flex, v_flex};
use gpui_kit::{prelude::*, *};

use super::SettingsView;
use crate::{
    api::runtime,
    format,
    images::{self, Cache, CacheSizes},
    state::{AppState, notify_error},
    theme::{self, TypeScale as _, color},
    toast,
    widgets::{Glassy as _, panel, placeholder, section_row, section_title},
};

fn name(cache: Cache) -> &'static str {
    match cache {
        Cache::Covers => "Capas",
        Cache::Boxes => "Caixas, discos e cartuchos 3D",
        Cache::Banners => "Banners",
        Cache::Logos => "Logotipos",
        Cache::Screenshots => "Capturas de tela",
        Cache::Other => "Outras imagens",
        Cache::All => "Cache de imagens",
    }
}

impl SettingsView {
    pub(super) fn image_cache(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let sizes = window.use_keyed_state(("cache-size", self.cache_revision), cx, |_, cx| {
            let request = runtime().spawn(images::cache_sizes(AppState::get(cx).api()));
            cx.spawn(async move |this, cx| {
                let result = request.await.ok().and_then(Result::ok);
                this.update(cx, |sizes, cx| {
                    *sizes = Some(result);
                    cx.notify();
                })
                .ok();
            })
            .detach();
            None::<Option<CacheSizes>>
        });
        let measured = *sizes.read(cx);
        let size = |cache| match measured {
            None => placeholder()
                .w(px(68.))
                .h(theme::LABEL.line)
                .into_any_element(),
            Some(result) => div()
                .flex_none()
                .text_step(theme::BODY)
                .text_color(color(theme::MUTED))
                .child(result.map_or_else(
                    || "Indisponível".to_owned(),
                    |sizes| format::bytes(sizes.bytes(cache)),
                ))
                .into_any_element(),
        };
        let clear =
            |cache| {
                let empty = measured
                    .flatten()
                    .is_some_and(|sizes| sizes.bytes(cache) == 0);
                Button::new(("clear-image-cache", cache as usize))
                    .glassy()
                    .label(if cache == Cache::All {
                        "Limpar tudo"
                    } else {
                        "Limpar"
                    })
                    .disabled(self.clearing_cache.is_some() || measured.is_none() || empty)
                    .loading(self.clearing_cache == Some(cache))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.clear_image_cache(cache, window, cx)
                    }))
            };
        let heading = h_flex()
            .gap_3()
            .child(section_title(name(Cache::All)))
            .child(size(Cache::All));
        let rows = Cache::GROUPS.into_iter().map(|cache| {
            h_flex()
                .gap_4()
                .child(
                    div()
                        .flex_1()
                        .text_step(theme::BODY)
                        .text_color(color(theme::TEXT))
                        .child(name(cache)),
                )
                .child(size(cache))
                .child(clear(cache))
        });
        panel().flex_none()
            .child(section_row(heading, Some(clear(Cache::All).into_any_element())))
            .child(div().text_step(theme::BODY).text_color(color(theme::MUTED))
                .child("As imagens serão baixadas novamente conforme o uso. Seus jogos, personalizações e o índice 3D serão mantidos."))
            .child(div().h(theme::HAIRLINE).bg(color(theme::BORDER)))
            .child(v_flex().gap_2().children(rows))
    }

    fn clear_image_cache(&mut self, cache: Cache, window: &mut Window, cx: &mut Context<Self>) {
        if self.clearing_cache.is_some() {
            return;
        }
        self.clearing_cache = Some(cache);
        cx.notify();
        let request = runtime().spawn_blocking(move || images::clear_cache(cache));
        cx.spawn_in(window, async move |this, cx| {
            let result = request
                .await
                .map_err(anyhow::Error::from)
                .and_then(|result| result);
            cx.update(|_, cx| images::release_cache(cache, cx)).ok();
            this.update_in(cx, |this, window, cx| {
                this.clearing_cache = None;
                this.cache_revision += 1;
                cx.notify();
                match result {
                    Ok(()) => toast::success(
                        if cache == Cache::All {
                            "Todo o cache de imagens foi limpo".to_owned()
                        } else {
                            format!("Cache de {} limpo", name(cache).to_lowercase())
                        },
                        window,
                        cx,
                    ),
                    Err(error) => notify_error(
                        format!("Não foi possível limpar todas as imagens selecionadas: {error:#}"),
                        window,
                        cx,
                    ),
                }
            })
            .ok();
        })
        .detach();
    }
}
