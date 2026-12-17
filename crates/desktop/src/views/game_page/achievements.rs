//! Steam achievements and PlayStation trophies of the game. Beside the text, a box with how far
//! the user got and the last ones unlocked, as the library of Steam has it; the whole list opens in
//! a dialog of its own, where each one has room for its name, what it asks and how rare it is.

use crate::widgets::Button;
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, scroll::ScrollableElement as _, v_flex};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{Achievement, AchievementSet, TrophyGrade};

use crate::{
    api::Subject,
    format,
    hint::Hint as _,
    images::{Cache, ImageSize, Picture},
    state::{Achievements, AppState},
    theme::{self, TypeScale as _, color},
    widgets::{
        Glassy as _, ICON_BUTTON, block_title, choice, choices, dialog_body_height, dialog_title,
        fact_card, meter, open_dialog, panel, placeholder, platform_icon, refresh_button, sheen,
        tab, tab_bar,
    },
};

/// Icons in a row of the box, and the rows it shows.
const COLUMNS: usize = 6;
const ROWS: usize = 2;
const TILE_GAP: Pixels = px(8.);
/// The padding of the box and its border.
const FRAME: Pixels = px(30.);
/// However wide the box is.
const LARGEST: Pixels = px(56.);
/// Of an icon with its name beside it.
const ROW_ICON: Pixels = px(48.);
/// Unlocked by fewer players than this, in percent, an achievement is rare, as Steam marks it.
const RARE: f32 = 10.;

/// The box, `width` wide. Nothing for a game whose accounts have no achievements.
pub(super) fn achievements_card(
    subject: Subject,
    title: String,
    entry: Achievements,
    width: Pixels,
    cx: &mut App,
) -> Option<impl IntoElement + use<>> {
    let pending = matches!(entry, Achievements::Pending);
    // They fill the box, which is as wide as the page when there is one column only.
    let side = ((width - FRAME - TILE_GAP * (COLUMNS - 1) as f32) / COLUMNS as f32)
        .floor()
        .min(LARGEST);
    let again = subject.clone();
    let refresh = refresh_button(Button::new("achievements-refresh"), pending, ICON_BUTTON)
        .glassy()
        .tooltip("Ler de novo")
        .on_click(move |_, _, cx| {
            let subject = again.clone();
            AppState::global(cx).update(cx, |state, cx| state.load_achievements(subject, true, cx));
        });
    let note = |text: SharedString| {
        div()
            .text_step(theme::CAPTION)
            .text_color(color(theme::MUTED))
            .child(text)
    };
    let body = match entry {
        // The shape of what is coming, so the column does not jump when it arrives.
        Achievements::Pending => v_flex()
            .gap_3()
            .child(placeholder().w(px(120.)))
            .child(placeholder().h(px(4.)).rounded_full())
            .child(grid().children((0..COLUMNS * ROWS).map(|_| placeholder().size(side))))
            .into_any_element(),
        Achievements::Failed(error) => div()
            .id("achievements-error")
            .child(note("Não foi possível ler as conquistas.".into()))
            .hint(error)
            .into_any_element(),
        Achievements::Ready(report) => {
            if report.sets.is_empty() && report.errors.is_empty() {
                return None;
            }
            let total: usize = report.sets.iter().map(|set| set.achievements.len()).sum();
            // The last unlocked first, then what most players have, which is next in reach.
            let mut every: Vec<Achievement> = report
                .sets
                .iter()
                .flat_map(|set| set.achievements.iter().cloned())
                .collect();
            sort(&mut every);
            let last = (every.first().is_some_and(|first| first.unlocked))
                .then(|| latest(&every.remove(0), cx));
            let tiles: Vec<_> = every
                .into_iter()
                .take(COLUMNS * ROWS)
                .enumerate()
                .map(|(n, achievement)| tile(n, achievement, side, cx))
                .collect();
            v_flex()
                .gap_3()
                .children(report.sets.iter().map(progress))
                .children(report.errors.iter().map(|error| {
                    div()
                        .text_step(theme::LABEL)
                        .text_color(color(theme::DANGER))
                        .child(error.clone())
                }))
                .children(last)
                .when(!tiles.is_empty(), |this| this.child(grid().children(tiles)))
                .when(total > 0, |this| {
                    this.child(
                        Button::new("achievements-all")
                            .glassy()
                            .w_full()
                            .label(format!("Ver todas ({total})"))
                            .on_click(move |_, window, cx| {
                                let subject = subject.clone();
                                AchievementsDialog::open(subject, title.clone(), window, cx);
                            }),
                    )
                })
                .into_any_element()
        }
    };
    Some(
        panel()
            .p_3p5()
            .gap_3()
            .child(
                h_flex()
                    .justify_between()
                    .child(block_title("Conquistas"))
                    .child(refresh),
            )
            .child(body),
    )
}

/// The rarest the user unlocked, shown in the box of rarity.
const RAREST: usize = 3;
/// Of the icon of one of them.
const RAREST_ICON: Pixels = px(36.);

/// How rare what the user got is: how many trophies of each grade, and the rarest unlocked. Nothing
/// until the achievements are read, or when they say neither.
pub(super) fn rarity_card(entry: &Achievements, cx: &mut App) -> Option<impl IntoElement + use<>> {
    let Achievements::Ready(report) = entry else {
        return None;
    };
    let every = || report.sets.iter().flat_map(|set| set.achievements.iter());
    // As the console counts them.
    let grades: Vec<_> = [
        TrophyGrade::Platinum,
        TrophyGrade::Gold,
        TrophyGrade::Silver,
        TrophyGrade::Bronze,
    ]
    .into_iter()
    .filter_map(|grade| {
        let of_grade = || every().filter(move |a| a.grade == Some(grade));
        let total = of_grade().count();
        (total > 0).then(|| grade_count(grade, of_grade().filter(|a| a.unlocked).count(), total))
    })
    .collect();
    let mut rarest: Vec<&Achievement> = every()
        .filter(|a| a.unlocked && a.rarity.is_some())
        .collect();
    rarest.sort_by(|a, b| {
        a.rarity
            .unwrap_or(100.)
            .total_cmp(&b.rarity.unwrap_or(100.))
    });
    let rarest: Vec<_> = rarest
        .into_iter()
        .take(RAREST)
        .map(|achievement| rare_line(achievement, cx))
        .collect();
    if grades.is_empty() && rarest.is_empty() {
        return None;
    }
    Some(
        fact_card("Raridade", None, None)
            .when(!grades.is_empty(), |this| {
                this.child(h_flex().gap_2().children(grades))
            })
            .when(!rarest.is_empty(), |this| {
                this.child(
                    v_flex()
                        .gap_2p5()
                        .child(
                            div()
                                .text_step(theme::LABEL)
                                .text_color(color(theme::MUTED))
                                .child("As mais raras que você pegou"),
                        )
                        .children(rarest),
                )
            }),
    )
}

/// The trophies of one grade the user has, of all there are.
fn grade_count(grade: TrophyGrade, unlocked: usize, total: usize) -> Div {
    h_flex()
        .flex_1()
        .justify_center()
        .gap_1p5()
        .py_1p5()
        .rounded(theme::RADIUS_SM)
        .bg(color(theme::STRONG).opacity(0.06))
        .text_step(theme::CAPTION)
        .child(
            Icon::new(IconName::Trophy)
                .size_4()
                .text_color(color(grade_tint(grade))),
        )
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(theme::STRONG))
                .child(unlocked.to_string()),
        )
        .child(
            div()
                .text_color(color(theme::MUTED))
                .child(format!("/{total}")),
        )
}

/// One of the rarest: its icon, its name and how few have it.
fn rare_line(achievement: &Achievement, cx: &mut App) -> Div {
    let shown = Shown::of(achievement);
    let rarity = achievement.rarity.unwrap_or_default();
    h_flex()
        .gap_2p5()
        .child(icon(achievement, &shown, cx).flex_none().size(RAREST_ICON))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .text_step(theme::CAPTION)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(theme::STRONG))
                        .child(shown.name),
                )
                .child(
                    div()
                        .text_step(theme::LABEL)
                        .text_color(color(if is_rare(achievement) {
                            theme::GOLD
                        } else {
                            theme::MUTED
                        }))
                        .child(format!("{rarity:.1}% dos jogadores").replace('.', ",")),
                ),
        )
}

fn grid() -> Div {
    h_flex().flex_wrap().gap(TILE_GAP)
}

/// The last one unlocked, with its name and what it asked.
fn latest(achievement: &Achievement, cx: &mut App) -> impl IntoElement + use<> {
    let shown = Shown::of(achievement);
    h_flex()
        .gap_3()
        .child(icon(achievement, &shown, cx).flex_none().size(ROW_ICON))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .text_step(theme::CAPTION)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(theme::STRONG))
                        .child(shown.name),
                )
                .children(shown.description.map(|text| {
                    div()
                        .line_clamp(2)
                        .text_ellipsis()
                        .text_step(theme::LABEL)
                        .text_color(color(theme::MUTED))
                        .child(text)
                })),
        )
}

fn sort(achievements: &mut [Achievement]) {
    achievements.sort_by(|a, b| {
        b.unlocked.cmp(&a.unlocked).then_with(|| {
            if a.unlocked {
                b.unlocked_at.cmp(&a.unlocked_at)
            } else {
                b.rarity.unwrap_or(0.).total_cmp(&a.rarity.unwrap_or(0.))
            }
        })
    });
}

/// How far the user got in one account: its logo, the count and a bar.
/// How far an account got, over its bar.
fn progress(set: &AchievementSet) -> impl IntoElement + use<> {
    v_flex()
        .id(format::platform(set.platform))
        .gap_1p5()
        .child(progress_line(set, true))
        .child(progress_meter(set))
}

/// The unlocked of the total, and the share or the platinum. With the logo when nothing else says
/// which account it is.
fn progress_line(set: &AchievementSet, logo: bool) -> Div {
    let (unlocked, total, share, platinum) = standing(set);
    h_flex()
        .gap_2()
        .text_step(theme::CAPTION)
        .when(logo, |this| {
            this.child(platform_icon(set.platform).size_4())
        })
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(theme::STRONG))
                .child(crate::motion::counter(format!("{unlocked} de {total}"))),
        )
        .child(div().flex_1())
        .when(total > 0 && unlocked == total, |el| {
            el.child(crate::motion::draw(|w, cx| {
                let t = crate::motion::enter("perfect", crate::motion::EMPHASIS, w, cx);
                let gold = color(theme::GOLD);
                h_flex()
                    .gap_1()
                    .px_2()
                    .rounded_full()
                    .bg(gold.opacity(0.14 + 0.2 * (1. - t)))
                    .text_color(gold)
                    .font_weight(FontWeight::BOLD)
                    .child(Icon::new(IconName::Trophy).size(px(13.)))
                    .child("100%")
            }))
        })
        .when(platinum || total == 0 || unlocked != total, |el| {
            el.child(
                div()
                    .text_color(color(if platinum {
                        theme::PLATINUM
                    } else {
                        theme::MUTED
                    }))
                    .child(if platinum {
                        "Platinado".to_owned()
                    } else {
                        format!("{}%", (share * 100.).round().min(99.))
                    }),
            )
        })
}

fn progress_meter(set: &AchievementSet) -> Div {
    let (_, _, share, platinum) = standing(set);
    meter(
        share,
        color(if share == 1. {
            theme::GOLD
        } else if platinum {
            theme::PLATINUM
        } else {
            theme::ACCENT
        }),
    )
}

/// Unlocked, total, the share unlocked and whether the platinum is among them.
fn standing(set: &AchievementSet) -> (usize, usize, f32, bool) {
    let total = set.achievements.len();
    let unlocked = set.achievements.iter().filter(|a| a.unlocked).count();
    let platinum = set
        .achievements
        .iter()
        .any(|a| a.unlocked && a.grade == Some(TrophyGrade::Platinum));
    (
        unlocked,
        total,
        unlocked as f32 / total.max(1) as f32,
        platinum,
    )
}

/// What is shown of one: a secret locked keeps its secret, as on the console and in the Steam
/// client.
struct Shown {
    name: SharedString,
    description: Option<SharedString>,
    icon: Option<String>,
    is_secret: bool,
}

impl Shown {
    fn of(achievement: &Achievement) -> Self {
        let is_secret = achievement.hidden && !achievement.unlocked;
        Self {
            name: if is_secret {
                "Conquista secreta".into()
            } else {
                achievement.name.clone().into()
            },
            description: (!is_secret)
                .then(|| achievement.description.clone())
                .flatten()
                .map(Into::into),
            icon: (!is_secret).then(|| achievement.icon_url.clone()).flatten(),
            is_secret,
        }
    }
}

fn is_rare(achievement: &Achievement) -> bool {
    achievement.rarity.is_some_and(|rarity| rarity < RARE)
}

fn grade_tint(grade: TrophyGrade) -> theme::Tone {
    match grade {
        TrophyGrade::Bronze => theme::BRONZE,
        TrophyGrade::Silver => theme::SILVER,
        TrophyGrade::Gold => theme::GOLD,
        TrophyGrade::Platinum => theme::PLATINUM,
    }
}

/// The icon, filling what it is put in, dimmed while locked.
fn icon(achievement: &Achievement, shown: &Shown, cx: &mut App) -> Div {
    let picture =
        (shown.icon.as_deref()).map(|url| Cache::Other.picture(url, ImageSize::Thumb, cx));
    let inner = match picture {
        Some(Picture::Ready(image)) => img(image)
            .size_full()
            .aspect_square()
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        Some(Picture::Loading) => placeholder().size_full().rounded_none().into_any_element(),
        Some(Picture::Missing) | None => h_flex()
            .size_full()
            .justify_center()
            .text_color(color(theme::MUTED))
            .child(Icon::new(if shown.is_secret {
                IconName::Lock
            } else {
                IconName::Trophy
            }))
            .into_any_element(),
    };
    div()
        .relative()
        .rounded(theme::RADIUS_SM)
        .bg(color(theme::RAISED))
        .overflow_hidden()
        .when(!achievement.unlocked, |this| this.opacity(0.35))
        .child(inner)
        // The trophy grade as a strip along the bottom, the way PSN tints its trophies.
        .children(achievement.grade.map(|grade| {
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .w_full()
                .h(px(3.))
                .bg(color(grade_tint(grade)))
        }))
}

/// When it was unlocked, or how many players have it.
fn detail(achievement: &Achievement) -> String {
    match (achievement.unlocked, achievement.unlocked_at) {
        (true, Some(at)) => format!("Desbloqueada em {}", format::date(at.date_naive())),
        (true, None) => "Desbloqueada".to_owned(),
        (false, _) => "Bloqueada".to_owned(),
    }
}

/// [`detail`] beside the name, in the list: the icon in colour already says it was unlocked.
fn when(achievement: &Achievement) -> String {
    match (achievement.unlocked, achievement.unlocked_at) {
        (true, Some(at)) => format::date(at.date_naive()),
        _ => detail(achievement),
    }
}

fn rarity(achievement: &Achievement) -> Option<String> {
    achievement
        .rarity
        .map(|rarity| format!("{rarity:.1}% dos jogadores").replace('.', ","))
}

/// An achievement of the box, as its icon alone, with the rest on hover. A rare one unlocked has a
/// golden ring.
fn tile(
    n: usize,
    achievement: Achievement,
    size: Pixels,
    cx: &mut App,
) -> impl IntoElement + use<> {
    let shown = Shown::of(&achievement);
    let rare = achievement.unlocked && is_rare(&achievement);
    let (name, description) = (shown.name.clone(), shown.description.clone());
    let detail: SharedString = [Some(detail(&achievement)), rarity(&achievement)]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
        .into();
    let unlocked = achievement.unlocked;
    icon(&achievement, &shown, cx)
        .id(("achievement", n))
        .flex_none()
        .size(size)
        .when(rare, |this| {
            this.border_1().border_color(color(theme::GOLD))
        })
        .hint_with(move || {
            v_flex()
                .max_w(px(280.))
                .gap_1()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(theme::STRONG))
                        .child(name.clone()),
                )
                .children(description.clone().map(|text| {
                    div()
                        .text_step(theme::CAPTION)
                        .text_color(color(theme::MUTED))
                        .child(text)
                }))
                .child(
                    div()
                        .text_step(theme::LABEL)
                        .text_color(color(if unlocked {
                            theme::ACCENT
                        } else {
                            theme::MUTED
                        }))
                        .child(detail.clone()),
                )
        })
}

#[derive(Clone, Copy, PartialEq)]
enum Filter {
    All,
    Unlocked,
    Locked,
}

impl Filter {
    const ALL: [Self; 3] = [Self::All, Self::Unlocked, Self::Locked];

    fn label(self) -> &'static str {
        match self {
            Self::All => "Todas",
            Self::Unlocked => "Desbloqueadas",
            Self::Locked => "Bloqueadas",
        }
    }

    fn keeps(self, achievement: &Achievement) -> bool {
        match self {
            Self::All => true,
            Self::Unlocked => achievement.unlocked,
            Self::Locked => !achievement.unlocked,
        }
    }
}

/// Every achievement of the game, an account per tab. Read from the state each time it is drawn,
/// so reading them again shows here at once.
pub struct AchievementsDialog {
    subject: Subject,
    /// The account shown, one tab each: their lists differ too much to read as one.
    tab: usize,
    filter: Filter,
}

impl AchievementsDialog {
    fn open(subject: Subject, title: String, window: &mut Window, cx: &mut App) {
        let view = cx.new(|_| Self {
            subject,
            tab: 0,
            filter: Filter::All,
        });
        open_dialog(window, cx, move |dialog, _, _| {
            dialog
                .title(dialog_title("Conquistas", Some(title.clone().into())))
                .w(theme::DIALOG_MD)
                .centered()
                .child(view.clone())
        });
    }
}

impl Render for AchievementsDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sets = match AppState::get(cx).achievements.get(&self.subject) {
            Some(Achievements::Ready(report)) => report.sets.clone(),
            _ => vec![],
        };
        let current = self.tab.min(sets.len().saturating_sub(1));
        // One account needs no tabs.
        let shown_tabs = if sets.len() > 1 { sets.as_slice() } else { &[] };
        let tabs: Vec<_> = shown_tabs
            .iter()
            .enumerate()
            .map(|(index, set)| {
                let (unlocked, total, _, _) = standing(set);
                tab(
                    ("achievements-tab", index),
                    Some(platform_icon(set.platform)),
                    format::platform(set.platform),
                    Some(format!("{unlocked}/{total}")),
                    index == current,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.tab = index;
                    cx.notify();
                }))
            })
            .collect();
        let Some(set) = sets.into_iter().nth(current) else {
            return v_flex().into_any_element();
        };
        let count = |filter: Filter| set.achievements.iter().filter(|a| filter.keeps(a)).count();
        let filters = choices(
            Filter::ALL.iter().position(|f| *f == self.filter),
            Filter::ALL.map(|filter| {
                choice(
                    ("achievements-filter", filter as usize),
                    format!("{} · {}", filter.label(), count(filter)),
                    self.filter == filter,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.filter = filter;
                    cx.notify();
                }))
            }),
        );
        let has_tabs = !tabs.is_empty();
        let standing = v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_4()
                    .child(progress_line(&set, !has_tabs).flex_1())
                    .child(filters),
            )
            .child(progress_meter(&set));
        let (_, t) = crate::motion::changed(
            "achievement-filter",
            (current, self.filter),
            crate::motion::NORMAL,
            window,
            cx,
        );
        let shown = group(current, set, self.filter, cx);
        v_flex()
            .gap_4()
            .when(has_tabs, |this| this.child(tab_bar(Some(current), tabs)))
            .child(standing)
            .child(
                v_flex()
                    .id("achievements-list")
                    .opacity(t)
                    .relative()
                    .top(crate::motion::distance(cx, 5.) * (1. - t))
                    .h(dialog_body_height(px(560.), false, window))
                    .overflow_y_scrollbar()
                    .pr(theme::SCROLL_GUTTER)
                    .child(shown),
            )
            .into_any_element()
    }
}

/// The achievements of one account, under how far the user got there.
fn group(
    index: usize,
    set: AchievementSet,
    filter: Filter,
    cx: &mut App,
) -> impl IntoElement + use<> {
    let mut achievements: Vec<Achievement> = set
        .achievements
        .iter()
        .filter(|achievement| filter.keeps(achievement))
        .cloned()
        .collect();
    sort(&mut achievements);
    let is_empty = achievements.is_empty();
    let rows: Vec<_> = achievements
        .into_iter()
        .enumerate()
        .map(|(n, achievement)| row(index, n, achievement, cx))
        .collect();
    v_flex()
        .gap_3()
        .when(is_empty, |this| {
            this.child(
                div()
                    .text_step(theme::CAPTION)
                    .text_color(color(theme::MUTED))
                    .child("Nenhuma aqui."),
            )
        })
        .child(v_flex().gap_1().children(rows))
}

/// An achievement with room for itself: icon, name, what it asks, when it came and how rare.
fn row(set: usize, n: usize, achievement: Achievement, cx: &mut App) -> impl IntoElement + use<> {
    let shown = Shown::of(&achievement);
    let rare = is_rare(&achievement);
    let icon = icon(&achievement, &shown, cx)
        .flex_none()
        .size(ROW_ICON)
        .when(rare && achievement.unlocked, |this| {
            this.border_1().border_color(color(theme::GOLD))
        });
    h_flex()
        .id(("achievement-row", set * 10_000 + n))
        .gap_3()
        .p_2()
        .rounded(theme::RADIUS)
        .hover(|this| this.bg(sheen()))
        .child(icon)
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(
                    div()
                        .text_step(theme::BODY)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(if achievement.unlocked {
                            theme::STRONG
                        } else {
                            theme::TEXT
                        }))
                        .child(shown.name),
                )
                .children(shown.description.map(|text| {
                    div()
                        .text_step(theme::CAPTION)
                        .text_color(color(theme::MUTED))
                        .child(text)
                })),
        )
        .child(
            // On the lines of the name and of the description, so the two columns read across.
            v_flex()
                .flex_none()
                .items_end()
                .gap_0p5()
                .child(
                    div()
                        .text_step(theme::CAPTION)
                        .line_height(theme::BODY.line)
                        .text_color(color(if achievement.unlocked {
                            theme::TEXT
                        } else {
                            theme::MUTED
                        }))
                        .child(when(&achievement)),
                )
                .children(rarity(&achievement).map(|text| {
                    div()
                        .text_step(theme::LABEL)
                        .line_height(theme::CAPTION.line)
                        .text_color(color(if rare { theme::GOLD } else { theme::MUTED }))
                        .child(if rare {
                            format!("Rara · {text}")
                        } else {
                            text
                        })
                })),
        )
}
