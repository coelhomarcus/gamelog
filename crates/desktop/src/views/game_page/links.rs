//! Where else the game is: its stores and the sites that know it, opened in the browser. A link goes
//! to the page of the game where the id of that site is known, else to a search for its title.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{AccountList, Game, Platform, PlatformGame, TimeSource};

use crate::{
    logos::Logo,
    theme::{self, TypeScale as _, color},
    widgets::{glass_card, lit},
};

/// Of the logo of each site.
const LOGO: Pixels = px(20.);

/// A site and where on it the game is.
struct Link {
    name: &'static str,
    logo: Option<Logo>,
    url: String,
}

/// The sites that know the game, as many as apply. Always some: a search finds the rest.
pub(super) fn links(
    game: &Game,
    steam_app: Option<i64>,
    accounts: &[PlatformGame],
) -> impl IntoElement + use<> {
    let rows: Vec<_> = (sites(game, steam_app, accounts).into_iter().enumerate())
        .map(|(index, link)| row(index, link))
        .collect();
    glass_card("Links", None, None)
        .gap_1()
        .child(v_flex().gap_0p5().children(rows))
}

fn sites(game: &Game, steam_app: Option<i64>, accounts: &[PlatformGame]) -> Vec<Link> {
    let data = &game.data;
    let title = encode(&data.title);
    let system = data.platform.as_deref().unwrap_or_default();
    let on_playstation = system.to_ascii_uppercase().starts_with("PS")
        || accounts
            .iter()
            .any(|account| account.platform == Platform::Playstation);
    let on_pc = steam_app.is_some() || system.eq_ignore_ascii_case("PC");
    // A wish of the PlayStation account has the id of the store; a game played, that of the console.
    let wished = accounts.iter().find(|account| {
        account.platform == Platform::Playstation && account.list == AccountList::Wishlist
    });
    let hltb = (game.time_to_beat.as_ref())
        .filter(|times| times.source == TimeSource::Howlongtobeat)
        .map(|times| times.external_id.clone());
    [
        steam_app.map(|id| Link {
            name: "Loja Steam",
            logo: Some(Logo::Steam),
            url: format!("https://store.steampowered.com/app/{id}"),
        }),
        on_playstation.then(|| Link {
            name: "PlayStation Store",
            logo: Some(Logo::Playstation),
            url: match wished {
                Some(wish) => {
                    format!(
                        "https://store.playstation.com/pt-br/product/{}",
                        wish.external_id
                    )
                }
                None => format!("https://store.playstation.com/pt-br/search/{title}"),
            },
        }),
        Some(Link {
            name: "IGDB",
            logo: Some(Logo::Igdb),
            url: format!("https://www.igdb.com/search?type=1&q={title}"),
        }),
        Some(Link {
            name: "HowLongToBeat",
            logo: Some(Logo::HowLongToBeat),
            url: match hltb {
                Some(id) => format!("https://howlongtobeat.com/game/{id}"),
                None => format!("https://howlongtobeat.com/?q={title}"),
            },
        }),
        (data.vndb_id.clone()).map(|id| Link {
            name: "VNDB",
            logo: Some(Logo::Vndb),
            url: format!("https://vndb.org/{id}"),
        }),
        on_pc.then(|| Link {
            name: "PCGamingWiki",
            logo: None,
            url: match steam_app {
                Some(id) => format!("https://www.pcgamingwiki.com/api/appid.php?appid={id}"),
                None => format!("https://www.pcgamingwiki.com/w/index.php?search={title}"),
            },
        }),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn row(index: usize, link: Link) -> impl IntoElement + use<> {
    let url = link.url;
    // PCGamingWiki has no logo among ours: a book stands for the wiki.
    let logo = match link.logo {
        Some(logo) => logo.tile(LOGO).into_any_element(),
        None => h_flex()
            .flex_none()
            .size(LOGO)
            .justify_center()
            .rounded(LOGO * 0.22)
            .bg(color(theme::RAISED))
            .child(Icon::new(IconName::BookOpen).size_3p5())
            .into_any_element(),
    };
    h_flex()
        .id(("link", index))
        .gap_2p5()
        .px_2()
        .py_1p5()
        .rounded(theme::RADIUS_SM)
        .border_1()
        .border_color(transparent_black())
        .cursor_pointer()
        .hover(lit)
        .on_click(move |_, _, cx| cx.open_url(&url))
        .child(logo)
        .child(
            div()
                .flex_1()
                .text_step(theme::CAPTION)
                .text_color(color(theme::STRONG))
                .child(link.name),
        )
        .child(
            Icon::new(IconName::ExternalLink)
                .size_3p5()
                .text_color(color(theme::MUTED)),
        )
}

/// `text` as part of an address: what is not a letter, a digit or one of `-_.~` is written as
/// its bytes.
fn encode(text: &str) -> String {
    let mut encoded = String::new();
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(byte as char);
            }
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::encode;

    #[test]
    fn encodes_a_title_for_an_address() {
        assert_eq!(encode("Lies of P: Overture"), "Lies%20of%20P%3A%20Overture");
        assert_eq!(encode("Ōkami"), "%C5%8Ckami");
    }
}
