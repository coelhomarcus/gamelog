//! "Minhas imagens": the user's own screenshots and images of a game, under those of the stores. They
//! come from a file picker or are dropped on the page from the file manager, and open in the same
//! viewer as the screenshots. The files are kept by [`crate::album`].

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{prelude::*, *};

use crate::{
    album,
    api::ApiError,
    edit::Edit,
    state::{AppState, submit},
    toast,
    views::gallery::{self, Source, album_shots},
    widgets::{Button, Glassy as _, confirm_removal, icon_only, section_row, section_title},
};

/// As the screenshots: three to a row.
const COLUMNS: usize = 3;
const SPACE: Pixels = px(10.);
/// Two rows on the page; the rest open in the viewer.
const SHOWN: usize = COLUMNS * 2;

/// The section, while the game has images. Without any, the page says nothing of them: they come
/// from the menu of the game or by dropping files on the page.
pub(super) fn my_images(game: i64, text_width: Pixels, cx: &mut App) -> Option<Div> {
    let shots = album_shots(game, cx);
    if shots.is_empty() {
        return None;
    }
    let ids: Vec<i64> = (AppState::get(cx).library.gallery.iter())
        .filter(|image| image.game_id == game)
        .map(|image| image.id)
        .collect();
    let width = ((text_width - SPACE * (COLUMNS - 1) as f32) / COLUMNS as f32).floor();
    let height = (width * 9. / 16.).floor();
    let count = shots.len();
    let thumbs: Vec<_> = (shots.iter().zip(&ids).take(SHOWN).enumerate())
        .map(|(index, (shot, &id))| {
            let group = SharedString::from(format!("album-{id}"));
            gallery::thumb(("album", id as u64), shot, width, height, cx)
                .w_full()
                .group(group.clone())
                .hover(|this| this.opacity(0.9))
                .on_click(move |_, window, cx| {
                    gallery::open_viewer(Source::Album(game), index, window, cx);
                })
                .child(
                    div()
                        .absolute()
                        .top_1p5()
                        .right_1p5()
                        .opacity(0.)
                        .group_hover(group, |style| style.opacity(1.))
                        .child(
                            icon_only(
                                Button::new(("remove-image", id as u64)).glassy(),
                                IconName::Trash,
                                24.,
                            )
                            .tooltip("Remover imagem")
                            .on_click(move |_, window, cx| {
                                cx.stop_propagation();
                                remove(id, window, cx);
                            }),
                        ),
                )
        })
        .collect();
    let all = (count > SHOWN).then(|| {
        Button::new("all-images")
            .glassy()
            .label(format!("Ver todas ({count})"))
            .on_click(move |_, window, cx| gallery::open_viewer(Source::Album(game), 0, window, cx))
    });
    let actions = h_flex()
        .gap_2()
        .children(all)
        .child(
            Button::new("add-images")
                .glassy()
                .icon(IconName::ImagePlus)
                .label("Adicionar")
                .on_click(move |_, window, cx| choose(game, window, cx)),
        )
        .into_any_element();
    Some(
        v_flex()
            .gap_3()
            .child(section_row(section_title("Minhas imagens"), Some(actions)))
            .child(
                div()
                    .grid()
                    .grid_cols(COLUMNS as u16)
                    .gap(SPACE)
                    .children(thumbs),
            ),
    )
}

/// Asks for images on this computer and adds them to the gallery of `game`.
pub fn choose(game: i64, window: &mut Window, cx: &mut App) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: true,
        prompt: Some("Adicionar".into()),
    });
    window
        .spawn(cx, async move |cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            cx.update(|window, cx| add(game, paths, window, cx)).ok();
        })
        .detach();
}

/// Keeps a copy of each file in the store and adds it to the gallery of `game`. What is not an image
/// the gallery takes is left out and said; the rest still goes in.
pub fn add(game: i64, paths: Vec<PathBuf>, window: &mut Window, cx: &mut App) {
    if paths.is_empty() {
        return;
    }
    submit(
        window,
        cx,
        move |api| async move {
            let mut added = Vec::new();
            let mut refused = Vec::new();
            for path in paths {
                let name = path.file_name().map_or_else(
                    || path.display().to_string(),
                    |name| name.to_string_lossy().into_owned(),
                );
                let kept = tokio::task::spawn_blocking(move || album::import(&path)).await;
                match kept {
                    Ok(Ok(input)) => added.push(api.add_gallery_image(game, input).await?),
                    Ok(Err(error)) => refused.push(format!("{name}: {error}")),
                    Err(error) => refused.push(format!("{name}: {error}")),
                }
            }
            if added.is_empty() {
                return Err(ApiError::Rejected(refused.join("; ")));
            }
            Ok((added, refused))
        },
        move |result, window, cx| {
            let Ok((added, refused)) = result else {
                return;
            };
            let message = match added.len() {
                1 => "Imagem adicionada".to_owned(),
                count => format!("{count} imagens adicionadas"),
            };
            toast::success(message, window, cx);
            if !refused.is_empty() {
                crate::state::notify_error(
                    format!("Ficaram de fora: {}", refused.join("; ")),
                    window,
                    cx,
                );
            }
            let edits = added.into_iter().map(Edit::from).collect();
            AppState::global(cx).update(cx, |state, cx| state.apply(edits, cx));
        },
    );
}

/// Asks first. The file stays on disk while a copy of the catalogue still names it.
fn remove(id: i64, window: &mut Window, cx: &mut App) {
    confirm_removal(
        "Remover imagem?",
        "Ela sai da galeria do jogo. As cópias automáticas do catálogo ainda a guardam por alguns dias.",
        window,
        cx,
        move |window, cx| {
            crate::state::change(window, cx, "Imagem removida", move |api| async move {
                api.delete_gallery_image(id)
                    .await
                    .map(|()| Edit::GalleryImageRemoved(id))
            });
        },
    );
}
