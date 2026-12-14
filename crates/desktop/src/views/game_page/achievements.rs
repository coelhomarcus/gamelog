//! Steam achievements and PlayStation trophies of the game.

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{Achievement, AchievementSet, Platform, TrophyGrade};

use crate::{
    format,
    images::{self, ImageSize, Picture},
    state::{Achievements, AppState},
    theme::{self, color},
    widgets::{ICON_BUTTON, panel, placeholder, refresh_button, section_title, tag},
};

/// Space between achievements in the grid.
const ACHIEVEMENT_GAP: Pixels = px(8.);
/// The largest an achievement gets. Below it they grow to fill the row.
const ACHIEVEMENT_MAX: Pixels = px(72.);
/// Rows of achievements shown before the user asks for more.
const ACHIEVEMENT_ROWS: usize = 2;

/// Columns of the achievement grid and the side of each achievement: as few columns as keep each achievement at most `ACHIEVEMENT_MAX`,
/// so they fill the row without growing without end. The page lays its columns out from
/// its own width, so the width of the grid follows from it.
pub(super) fn achievement_columns(text_width: Pixels) -> (usize, Pixels) {
    // The panel takes its padding and border.
    let grid = text_width - px(42.);
    let columns = ((grid + ACHIEVEMENT_GAP) / (ACHIEVEMENT_MAX + ACHIEVEMENT_GAP))
        .ceil()
        .max(1.);
    let size = ((grid + ACHIEVEMENT_GAP) / columns - ACHIEVEMENT_GAP).floor();
    (columns as usize, size)
}

/// Columns of equal width that take the whole row.
fn achievement_grid(columns: usize) -> Div {
    div().grid().grid_cols(columns as u16).gap(ACHIEVEMENT_GAP)
}

/// Steam achievements and PlayStation trophies of the accounts linked to the game.
pub(super) fn achievements_section(
    id: i64,
    entry: Achievements,
    (columns, size): (usize, Pixels),
    cx: &mut App,
) -> impl IntoElement + use<> {
    let pending = matches!(entry, Achievements::Pending);
    let note = |text: &'static str| div().text_color(color(theme::MUTED)).child(text);
    let body = match entry {
        // The shape of what is coming, so the page does not jump when it arrives.
        Achievements::Pending => {
            panel()
                .gap_3()
                .child(
                    h_flex()
                        .gap_3()
                        .child(placeholder().w(px(70.)).h(px(22.)))
                        .child(placeholder().w(px(180.)))
                        .child(div().flex_1())
                        .child(placeholder().w(px(120.))),
                )
                .child(placeholder().h(px(6.)).rounded_full())
                .child(achievement_grid(columns).children(
                    (0..columns * ACHIEVEMENT_ROWS).map(|_| placeholder().w_full().h(size)),
                ))
                .into_any_element()
        }
        Achievements::Failed(error) => div()
            .id("achievements-error")
            .child(note("Não foi possível ler as conquistas."))
            .tooltip(move |window, cx| Tooltip::new(error.clone()).build(window, cx))
            .into_any_element(),
        Achievements::Ready { report, expanded } => {
            let empty = report.sets.is_empty() && report.errors.is_empty();
            let sets: Vec<_> = report
                .sets
                .into_iter()
                .enumerate()
                .map(|(index, set)| achievement_set(id, index, set, expanded, (columns, size), cx))
                .collect();
            v_flex()
                .gap_4()
                .when(empty, |this| {
                    this.child(note("Os jogos vinculados não têm conquistas."))
                })
                .children(report.errors.into_iter().map(|error| {
                    div()
                        .text_sm()
                        .text_color(color(theme::DANGER))
                        .child(error)
                }))
                .children(sets)
                .into_any_element()
        }
    };
    v_flex()
        .gap_3()
        .child(
            h_flex()
                .justify_between()
                .child(section_title("Conquistas"))
                .child(
                    refresh_button(
                        Button::new("achievements-refresh").small(),
                        pending,
                        ICON_BUTTON,
                    )
                    .tooltip("Ler de novo")
                    .on_click(move |_, _, cx| {
                        AppState::global(cx)
                            .update(cx, |state, cx| state.load_achievements(id, true, cx));
                    }),
                ),
        )
        .child(body)
}

fn achievement_set(
    id: i64,
    index: usize,
    set: AchievementSet,
    expanded: bool,
    (columns, size): (usize, Pixels),
    cx: &mut App,
) -> impl IntoElement + use<> {
    let total = set.achievements.len();
    let first = columns * ACHIEVEMENT_ROWS;
    let unlocked = set.achievements.iter().filter(|a| a.unlocked).count();
    let share = unlocked as f32 / total.max(1) as f32;
    let platinum = set
        .achievements
        .iter()
        .any(|a| a.unlocked && a.grade == Some(TrophyGrade::Platinum));
    let mut achievements = set.achievements;
    // What was unlocked last comes first, then what most players have, which is next in reach.
    achievements.sort_by(|a, b| {
        b.unlocked.cmp(&a.unlocked).then_with(|| {
            if a.unlocked {
                b.unlocked_at.cmp(&a.unlocked_at)
            } else {
                b.rarity.unwrap_or(0.).total_cmp(&a.rarity.unwrap_or(0.))
            }
        })
    });
    let overflow = total.saturating_sub(first);
    let tiles: Vec<_> = achievements
        .into_iter()
        .take(if expanded { total } else { first })
        .enumerate()
        .map(|(n, achievement)| achievement_tile(index, n, achievement, size, cx))
        .collect();
    let what = if set.platform == Platform::Playstation {
        "troféus"
    } else {
        "conquistas"
    };
    panel()
        .gap_3()
        .child(
            h_flex()
                .gap_3()
                .child(tag(format::platform(set.platform)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(theme::STRONG))
                        .child(set.name),
                )
                .when(platinum, |this| {
                    this.child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color(theme::PLATINUM))
                            .child("Platinado"),
                    )
                })
                .child(
                    div()
                        .text_sm()
                        .text_color(color(theme::MUTED))
                        .child(format!(
                            "{unlocked} de {total} {what} · {}%",
                            (share * 100.).round()
                        )),
                ),
        )
        .child(
            div()
                .h(px(6.))
                .w_full()
                .rounded_full()
                .bg(color(theme::BORDER))
                .child(
                    div()
                        .h_full()
                        .w(relative(share))
                        .rounded_full()
                        .bg(color(theme::ACCENT)),
                ),
        )
        .child(achievement_grid(columns).children(tiles))
        .when(overflow > 0, |this| {
            this.child(
                Button::new(("achievements-more", index))
                    .ghost()
                    .label(if expanded {
                        "Mostrar menos".to_owned()
                    } else {
                        format!("Mostrar mais ({overflow})")
                    })
                    .on_click(move |_, _, cx| {
                        AppState::global(cx)
                            .update(cx, |state, cx| state.toggle_achievements(id, cx));
                    }),
            )
        })
}

/// An achievement as its icon alone. The name, description and date show on hover.
fn achievement_tile(
    set: usize,
    n: usize,
    achievement: Achievement,
    size: Pixels,
    cx: &mut App,
) -> impl IntoElement + use<> {
    // A locked secret keeps its secret, as on the console and in the Steam client.
    let secret = achievement.hidden && !achievement.unlocked;
    // The icon fills its cell, whatever size the grid gives it.
    let picture = achievement
        .icon_url
        .as_deref()
        .filter(|_| !secret)
        .map(|url| images::picture(url, ImageSize::Thumb, cx));
    let icon = match picture {
        Some(Picture::Ready(image)) => img(image)
            .size_full()
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        Some(Picture::Loading) => placeholder().size_full().rounded_none().into_any_element(),
        Some(Picture::Missing) | None => div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .text_color(color(theme::MUTED))
            .child(Icon::new(if secret {
                IconName::Lock
            } else {
                IconName::Trophy
            }))
            .into_any_element(),
    };
    let grade = achievement.grade.map(|grade| match grade {
        TrophyGrade::Bronze => theme::BRONZE,
        TrophyGrade::Silver => theme::SILVER,
        TrophyGrade::Gold => theme::GOLD,
        TrophyGrade::Platinum => theme::PLATINUM,
    });
    let name: SharedString = if secret {
        "Conquista secreta".into()
    } else {
        achievement.name.clone().into()
    };
    let description: Option<SharedString> = achievement
        .description
        .clone()
        .filter(|_| !secret)
        .map(Into::into);
    let detail: SharedString = match (achievement.unlocked, achievement.unlocked_at) {
        (true, Some(at)) => format!("Desbloqueada em {}", format::date(at.date_naive())),
        (true, None) => "Desbloqueada".to_owned(),
        (false, _) => match achievement.rarity {
            Some(rarity) => format!("Bloqueada · {rarity:.1}% dos jogadores têm").replace('.', ","),
            None => "Bloqueada".to_owned(),
        },
    }
    .into();
    let unlocked = achievement.unlocked;
    div()
        .id(SharedString::from(format!("achievement-{set}-{n}")))
        .relative()
        .w_full()
        // The grid sets the width; the height follows the same sum, so the cell stays square.
        .h(size)
        .rounded_md()
        .bg(color(theme::RAISED))
        .overflow_hidden()
        .when(!unlocked, |this| this.opacity(0.3))
        .child(icon)
        // The trophy grade as a strip along the bottom, the way PSN tints its trophies.
        .children(grade.map(|tint| {
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .w_full()
                .h(px(3.))
                .bg(color(tint))
        }))
        .tooltip(move |window, cx| {
            let (name, description, detail) = (name.clone(), description.clone(), detail.clone());
            Tooltip::element(move |_, _| {
                v_flex()
                    .max_w(px(280.))
                    .gap_1()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color(theme::STRONG))
                            .child(name.clone()),
                    )
                    .children(
                        description.clone().map(|text| {
                            div().text_sm().text_color(color(theme::MUTED)).child(text)
                        }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(color(if unlocked {
                                theme::ACCENT
                            } else {
                                theme::MUTED
                            }))
                            .child(detail.clone()),
                    )
            })
            .build(window, cx)
        })
}
