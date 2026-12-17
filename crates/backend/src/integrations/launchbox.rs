//! The LaunchBox Games Database: scans of the boxes of games, sent by who has them. It has no search
//! for other apps, only a file with all it knows, published every day.

use std::{
    collections::{BTreeMap, HashMap},
    fs::File,
    io::{BufRead, BufReader, Seek as _, Write as _},
    time::{Duration, Instant},
};

use quick_xml::{Reader, escape::resolve_predefined_entity, events::Event};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use uroboros_shared::{BoxArt, BoxImage};
use zip::ZipArchive;

use crate::{
    error::{Error, Result},
    matching::normalize,
    sync::BoxPhase,
};

const NAME: &str = "LaunchBox";
const IMAGES: &str = "https://images.launchbox-app.com";
/// For over 100 MB, however slow the connection.
const TIMEOUT: Duration = Duration::from_secs(30 * 60);
/// Boxes kept of one game.
const ENOUGH: usize = 6;

/// The systems of the catalogue, as LaunchBox calls them.
const SYSTEMS: &[(&str, &str)] = &[
    ("Windows", "PC"),
    ("Sony Playstation 5", "PS5"),
    ("Sony Playstation 4", "PS4"),
    ("Sony Playstation 3", "PS3"),
    ("Sony Playstation 2", "PS2"),
    ("Sony Playstation", "PS1"),
    ("Sony Playstation Vita", "PSVITA"),
    ("Sony PSP", "PSP"),
    ("Nintendo Switch 2", "NS2"),
    ("Nintendo Switch", "NS"),
    ("Nintendo Wii U", "WIIU"),
    ("Nintendo Wii", "WII"),
    ("Nintendo 3DS", "3DS"),
    ("Nintendo DS", "DS"),
    ("Nintendo GameCube", "GC"),
    ("Nintendo 64", "N64"),
    ("Super Nintendo Entertainment System", "SNES"),
    ("Nintendo Entertainment System", "NES"),
    ("Nintendo Game Boy Advance", "GBA"),
    ("Nintendo Game Boy Color", "GBC"),
    ("Nintendo Game Boy", "GB"),
    ("Microsoft Xbox Series X/S", "XSX"),
    ("Microsoft Xbox One", "XONE"),
    ("Microsoft Xbox 360", "X360"),
    ("Microsoft Xbox", "XBOX"),
    ("Sega Dreamcast", "DC"),
    ("Sega Saturn", "SAT"),
    ("Sega Genesis", "MD"),
];

/// Whose boxes to show first. Those of anywhere else come after, and the last are those of Japan, for
/// the games that were sold elsewhere too, and of the world, which often have the cover of the stores
/// and not that of a box.
const REGIONS: &[&str] = &[
    "United States",
    "North America",
    "Brazil",
    "South America",
    "Europe",
    "United Kingdom",
    "",
];
const LAST_REGIONS: &[&str] = &["Japan", "World"];

/// A game LaunchBox has the box of.
#[derive(Debug, Clone, PartialEq)]
pub struct BoxedGame {
    /// As [`normalize`] leaves them. Empty when it was found by one.
    pub titles: Vec<String>,
    /// As the catalogue writes it.
    pub system: String,
    pub year: Option<i32>,
    pub explicit: bool,
    /// The best first.
    pub boxes: Vec<Sides>,
}

/// Where a box was sold, empty when it is not said, the files of its front, its spine and its back,
/// which may be missing, and those of what came in it. A tuple, since there are tens of thousands of
/// them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sides(
    pub String,
    pub String,
    pub Option<String>,
    pub Option<String>,
    #[serde(default)] pub Option<Media>,
);

/// The photographs of what came in a box: the label of its disc, or the front and the back of its
/// cartridge or card. Those LaunchBox calls "Cart - 3D" are drawings of one in perspective, of no use
/// to put on its sides.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Media {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disc: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cart_front: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cart_back: Option<String>,
}

impl BoxedGame {
    pub fn into_boxes(self) -> impl Iterator<Item = BoxArt> {
        let (system, explicit) = (self.system, self.explicit);
        self.boxes
            .into_iter()
            .map(move |side| side.into_art(Some(system.clone()), explicit))
    }
}

impl Sides {
    pub(crate) fn into_art(self, system: Option<String>, explicit: bool) -> BoxArt {
        let Self(region, front, spine, back, media) = self;
        let media = media.unwrap_or_default();
        let image = |file: String| BoxImage {
            url: format!("{IMAGES}/{file}"),
            explicit,
        };
        BoxArt {
            front: image(front),
            spine: spine.map(&image),
            back: back.map(&image),
            system,
            region: (!region.is_empty()).then_some(region),
            disc: media.disc.map(&image),
            cart_front: media.cart_front.map(&image),
            cart_back: media.cart_back.map(&image),
        }
    }
}

pub struct LaunchBox {
    http: Client,
    site: String,
}

impl LaunchBox {
    pub fn new(http: Client, site: String) -> Self {
        Self { http, site }
    }

    /// Every game with a box that was scanned.
    pub async fn boxed_games(&self, mut progress: impl FnMut(BoxPhase)) -> Result<Vec<BoxedGame>> {
        let failed = |error| Error::http(NAME, error);
        let request = self.http.get(format!("{}/Metadata.zip", self.site));
        progress(BoxPhase::Downloading {
            received: 0,
            total: None,
        });
        let response = request.timeout(TIMEOUT).send().await.map_err(failed)?;
        let mut response = response.error_for_status().map_err(failed)?;
        let total = response.content_length().filter(|&size| size > 0);
        let mut received = 0;
        let mut reported = 0;
        let mut last = Instant::now();
        if total.is_some() {
            progress(BoxPhase::Downloading { received, total });
        }
        // It is gone when it is closed.
        let mut file = tempfile::tempfile().map_err(unreadable)?;
        while let Some(chunk) = response.chunk().await.map_err(failed)? {
            file.write_all(&chunk).map_err(unreadable)?;
            received += chunk.len() as u64;
            if last.elapsed() >= Duration::from_millis(250) {
                progress(BoxPhase::Downloading { received, total });
                reported = received;
                last = Instant::now();
            }
        }
        if received != reported {
            progress(BoxPhase::Downloading { received, total });
        }
        progress(BoxPhase::Reading);
        let read = tokio::task::spawn_blocking(move || read(file));
        read.await.map_err(unreadable)?
    }
}

fn unreadable(error: impl std::fmt::Display) -> Error {
    Error::upstream(NAME, error.to_string())
}

fn read(mut file: File) -> Result<Vec<BoxedGame>> {
    file.rewind().map_err(unreadable)?;
    let mut archive = ZipArchive::new(BufReader::new(file)).map_err(unreadable)?;
    let metadata = archive.by_name("Metadata.xml").map_err(unreadable)?;
    parse(BufReader::with_capacity(1 << 18, metadata)).map_err(unreadable)
}

/// What is known of a game while the file is read: its games come first, then their other titles, and
/// the images last.
#[derive(Default)]
struct Draft {
    titles: Vec<String>,
    system: &'static str,
    year: Option<i32>,
    explicit: bool,
    /// By region.
    scans: BTreeMap<String, Scans>,
}

/// The first file of each side, and of what came inside.
#[derive(Default)]
struct Scans {
    front: Option<String>,
    spine: Option<String>,
    back: Option<String>,
    disc: Option<String>,
    cart_front: Option<String>,
    cart_back: Option<String>,
}

/// An entry of the file: its fields, each a name and a text.
#[derive(Default)]
struct Entry(Vec<(String, String)>);

impl Entry {
    fn take(&mut self, name: &str) -> Option<String> {
        let found = self.0.iter().position(|(known, _)| known == name)?;
        Some(self.0.swap_remove(found).1).filter(|text| !text.is_empty())
    }
}

fn parse(file: impl BufRead) -> quick_xml::Result<Vec<BoxedGame>> {
    let mut reader = Reader::from_reader(file);
    let mut buffer = Vec::new();
    let mut drafts: HashMap<u32, Draft> = HashMap::new();
    let mut entry = Entry::default();
    // The root, the entry and the field.
    let mut depth = 0;
    loop {
        match reader.read_event_into(&mut buffer)? {
            Event::Start(tag) => {
                depth += 1;
                match depth {
                    2 => entry.0.clear(),
                    3 => {
                        let name = String::from_utf8_lossy(tag.local_name().as_ref()).into_owned();
                        entry.0.push((name, String::new()));
                    }
                    _ => {}
                }
            }
            Event::Text(text) if depth == 3 => {
                if let Some((_, value)) = entry.0.last_mut() {
                    value.push_str(&text.decode()?);
                }
            }
            Event::GeneralRef(reference) if depth == 3 => {
                let character = reference.resolve_char_ref()?;
                if let Some((_, value)) = entry.0.last_mut() {
                    match character {
                        Some(character) => value.push(character),
                        None => value.push_str(
                            resolve_predefined_entity(&reference.decode()?).unwrap_or_default(),
                        ),
                    }
                }
            }
            Event::End(tag) => {
                if depth == 2 {
                    add(&mut drafts, tag.local_name().as_ref(), &mut entry);
                }
                depth -= 1;
            }
            Event::Eof => break,
            _ => {}
        }
        buffer.clear();
    }
    let mut games: Vec<_> = drafts.into_iter().collect();
    games.sort_by_key(|(id, _)| *id);
    Ok((games.into_iter())
        .filter_map(|(_, draft)| finish(draft))
        .collect())
}

fn add(drafts: &mut HashMap<u32, Draft>, kind: &[u8], entry: &mut Entry) {
    let Some(id) = entry.take("DatabaseID").and_then(|id| id.parse().ok()) else {
        return;
    };
    match kind {
        b"Game" => {
            let platform = entry.take("Platform").unwrap_or_default();
            let system = SYSTEMS.iter().find(|(name, _)| *name == platform);
            let (Some((_, system)), Some(name)) = (system, entry.take("Name")) else {
                return;
            };
            // A date starts with its year.
            let year = entry.take("ReleaseDate").or(entry.take("ReleaseYear"));
            let draft = Draft {
                titles: vec![normalize(&name)],
                system,
                year: year.and_then(|date| date.get(..4)?.parse().ok()),
                explicit: (entry.take("ESRB")).is_some_and(|rating| rating.starts_with("AO")),
                ..Draft::default()
            };
            drafts.insert(id, draft);
        }
        b"GameAlternateName" => {
            if let (Some(draft), Some(name)) = (drafts.get_mut(&id), entry.take("AlternateName")) {
                draft.titles.push(normalize(&name));
            }
        }
        b"GameImage" => {
            let (Some(draft), Some(file), Some(side)) = (
                drafts.get_mut(&id),
                entry.take("FileName"),
                entry.take("Type"),
            ) else {
                return;
            };
            let region = entry.take("Region").unwrap_or_default();
            let scans = draft.scans.entry(region).or_default();
            let slot = match side.as_str() {
                "Box - Front" => &mut scans.front,
                "Box - Spine" => &mut scans.spine,
                "Box - Back" => &mut scans.back,
                "Disc" => &mut scans.disc,
                "Cart - Front" => &mut scans.cart_front,
                "Cart - Back" => &mut scans.cart_back,
                _ => return,
            };
            slot.get_or_insert(file);
        }
        _ => {}
    }
}

/// `None` without both a front and a back, unless it is the front of a console somewhere: that is of a
/// box too, while those of the computer, and of nowhere in particular, are mostly covers of stores.
fn finish(mut draft: Draft) -> Option<BoxedGame> {
    let rank = |region: &str| {
        let among = |regions: &[&str]| regions.iter().position(|known| *known == region);
        let last = among(LAST_REGIONS).map_or(0, |place| place + 1);
        among(REGIONS).unwrap_or(REGIONS.len() + last)
    };
    let mut scans: Vec<_> = draft.scans.into_iter().collect();
    scans.sort_by_key(|(region, _)| rank(region));
    let first = |side: fn(&Scans) -> &Option<String>| {
        scans.iter().find_map(|(_, scans)| side(scans).clone())
    };
    // A spine says little but the title, and is much the same everywhere.
    let spine = first(|scans| &scans.spine);
    // So is what came inside: a disc of another country is still one of the game, never made up.
    let (disc, cart_front, cart_back) = (
        first(|scans| &scans.disc),
        first(|scans| &scans.cart_front),
        first(|scans| &scans.cart_back),
    );
    let media = |scans: Option<&Scans>| {
        let own = |side: fn(&Scans) -> &Option<String>| scans.and_then(|scans| side(scans).clone());
        let media = Media {
            disc: own(|scans| &scans.disc).or(disc.clone()),
            cart_front: own(|scans| &scans.cart_front).or(cart_front.clone()),
            cart_back: own(|scans| &scans.cart_back).or(cart_back.clone()),
        };
        (media != Media::default()).then_some(media)
    };
    let mut boxes: Vec<_> = (scans.iter())
        .filter_map(|(region, scans)| {
            let own = scans.spine.clone();
            let (front, back) = (scans.front.clone()?, scans.back.clone()?);
            let spine = own.or(spine.clone());
            Some(Sides(
                region.clone(),
                front,
                spine,
                Some(back),
                media(Some(scans)),
            ))
        })
        .take(ENOUGH)
        .collect();
    // Scanned in different places, the two sides are still those of the game.
    if boxes.is_empty()
        && let (Some(front), Some(back)) = (first(|scans| &scans.front), first(|scans| &scans.back))
    {
        boxes.push(Sides(
            String::new(),
            front,
            spine.clone(),
            Some(back),
            media(None),
        ));
    }
    if boxes.is_empty() && draft.system != "PC" {
        let sold = (scans.iter()).filter(|(region, _)| !["", "World"].contains(&region.as_str()));
        boxes = sold
            .filter_map(|(region, scans)| {
                let front = scans.front.clone()?;
                let spine = scans.spine.clone().or(spine.clone());
                Some(Sides(
                    region.clone(),
                    front,
                    spine,
                    None,
                    media(Some(scans)),
                ))
            })
            .take(ENOUGH)
            .collect();
    }
    if boxes.is_empty() {
        return None;
    }
    draft.titles.retain(|title| !title.is_empty());
    draft.titles.sort();
    draft.titles.dedup();
    Some(BoxedGame {
        titles: draft.titles,
        system: draft.system.to_owned(),
        year: draft.year,
        explicit: draft.explicit,
        boxes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = r#"<?xml version="1.0" standalone="yes"?>
<LaunchBox>
  <Game><Name>Ratchet &amp; Clank&#39;s</Name><ReleaseDate>2016-04-12</ReleaseDate>
    <DatabaseID>1</DatabaseID><Platform>Sony Playstation 4</Platform><Genres /></Game>
  <Game><Name>Pong</Name><DatabaseID>2</DatabaseID><Platform>Arcade</Platform></Game>
  <Game><Name>Night</Name><ReleaseYear>2001</ReleaseYear><ESRB>AO - Adults Only</ESRB>
    <DatabaseID>3</DatabaseID><Platform>Windows</Platform></Game>
  <Game><Name>Alone</Name><DatabaseID>4</DatabaseID><Platform>Windows</Platform></Game>
  <Game><Name>New</Name><DatabaseID>5</DatabaseID><Platform>Sony Playstation 5</Platform></Game>
  <Game><Name>Digital</Name><DatabaseID>6</DatabaseID><Platform>Sony Playstation 5</Platform></Game>
  <GameAlternateName><AlternateName>R&amp;C</AlternateName><DatabaseID>1</DatabaseID></GameAlternateName>
  <GameImage><DatabaseID>1</DatabaseID><FileName>jf.jpg</FileName><Type>Box - Front</Type><Region>Japan</Region></GameImage>
  <GameImage><DatabaseID>1</DatabaseID><FileName>jb.jpg</FileName><Type>Box - Back</Type><Region>Japan</Region></GameImage>
  <GameImage><DatabaseID>1</DatabaseID><FileName>nf.jpg</FileName><Type>Box - Front</Type><Region>North America</Region></GameImage>
  <GameImage><DatabaseID>1</DatabaseID><FileName>nf2.jpg</FileName><Type>Box - Front</Type><Region>North America</Region></GameImage>
  <GameImage><DatabaseID>1</DatabaseID><FileName>nb.jpg</FileName><Type>Box - Back</Type><Region>North America</Region></GameImage>
  <GameImage><DatabaseID>1</DatabaseID><FileName>ns.png</FileName><Type>Box - Spine</Type><Region>North America</Region></GameImage>
  <GameImage><DatabaseID>1</DatabaseID><FileName>ef.jpg</FileName><Type>Box - Front</Type><Region>Europe</Region></GameImage>
  <GameImage><DatabaseID>1</DatabaseID><FileName>jd.png</FileName><Type>Disc</Type><Region>Japan</Region></GameImage>
  <GameImage><DatabaseID>1</DatabaseID><FileName>nd.png</FileName><Type>Disc</Type><Region>North America</Region></GameImage>
  <GameImage><DatabaseID>1</DatabaseID><FileName>n3.png</FileName><Type>Cart - 3D</Type><Region>North America</Region></GameImage>
  <GameImage><DatabaseID>5</DatabaseID><FileName>cf.png</FileName><Type>Cart - Front</Type><Region>Japan</Region></GameImage>
  <GameImage><DatabaseID>5</DatabaseID><FileName>cb.png</FileName><Type>Cart - Back</Type></GameImage>
  <GameImage><DatabaseID>2</DatabaseID><FileName>p.jpg</FileName><Type>Box - Front</Type></GameImage>
  <GameImage><DatabaseID>3</DatabaseID><FileName>a.jpg</FileName><Type>Box - Front</Type></GameImage>
  <GameImage><DatabaseID>3</DatabaseID><FileName>b.jpg</FileName><Type>Box - Back</Type><Region>Japan</Region></GameImage>
  <GameImage><DatabaseID>4</DatabaseID><FileName>c.jpg</FileName><Type>Box - Front</Type><Region>Europe</Region></GameImage>
  <GameImage><DatabaseID>5</DatabaseID><FileName>w.jpg</FileName><Type>Box - Front</Type><Region>World</Region></GameImage>
  <GameImage><DatabaseID>5</DatabaseID><FileName>d.jpg</FileName><Type>Box - Front</Type><Region>Japan</Region></GameImage>
  <GameImage><DatabaseID>6</DatabaseID><FileName>e.jpg</FileName><Type>Box - Front</Type><Region>World</Region></GameImage>
</LaunchBox>"#;

    fn sides(region: &str, front: &str, spine: Option<&str>, back: Option<&str>) -> Sides {
        Sides(
            region.into(),
            front.into(),
            spine.map(Into::into),
            back.map(Into::into),
            None,
        )
    }

    fn disc(sides: Sides, disc: &str) -> Sides {
        let media = Media {
            disc: Some(disc.into()),
            ..Media::default()
        };
        Sides {
            4: Some(media),
            ..sides
        }
    }

    #[test]
    fn reads_the_games_with_a_box() {
        let games = parse(FILE.as_bytes()).unwrap();
        let expected = [
            BoxedGame {
                titles: vec!["r c".into(), "ratchet clanks".into()],
                system: "PS4".into(),
                year: Some(2016),
                explicit: false,
                // Each with its own disc.
                boxes: vec![
                    disc(
                        sides("North America", "nf.jpg", Some("ns.png"), Some("nb.jpg")),
                        "nd.png",
                    ),
                    disc(
                        sides("Japan", "jf.jpg", Some("ns.png"), Some("jb.jpg")),
                        "jd.png",
                    ),
                ],
            },
            BoxedGame {
                titles: vec!["night".into()],
                system: "PC".into(),
                year: Some(2001),
                explicit: true,
                boxes: vec![sides("", "a.jpg", None, Some("b.jpg"))],
            },
            // Of a console, and sold somewhere.
            BoxedGame {
                titles: vec!["new".into()],
                system: "PS5".into(),
                year: None,
                explicit: false,
                // The back of its cartridge is of nowhere in particular, and still its own.
                boxes: vec![Sides {
                    4: Some(Media {
                        disc: None,
                        cart_front: Some("cf.png".into()),
                        cart_back: Some("cb.png".into()),
                    }),
                    ..sides("Japan", "d.jpg", None, None)
                }],
            },
        ];
        assert_eq!(games, expected);
    }

    #[test]
    fn says_where_the_images_are() {
        let games = parse(FILE.as_bytes()).unwrap();
        let art = games[0].clone().into_boxes().next().unwrap();
        assert_eq!(art.front.url, "https://images.launchbox-app.com/nf.jpg");
        assert_eq!(art.system.as_deref(), Some("PS4"));
        assert_eq!(art.region.as_deref(), Some("North America"));
        let disc = art.disc.map(|disc| disc.url);
        assert_eq!(
            disc.as_deref(),
            Some("https://images.launchbox-app.com/nd.png")
        );
        assert!(art.cart_front.is_none() && art.cart_back.is_none());
    }

    /// Kept before the disc was read, a box is still read, without one.
    #[test]
    fn reads_boxes_kept_without_what_came_inside() {
        let kept: Vec<Sides> =
            serde_json::from_str(r#"[["Europe","f.jpg",null,"b.jpg"]]"#).unwrap();
        assert_eq!(kept, [sides("Europe", "f.jpg", None, Some("b.jpg"))]);
        let media = Media {
            disc: Some("d.png".into()),
            ..Media::default()
        };
        let text =
            serde_json::to_string(&Sides(String::new(), "f".into(), None, None, Some(media)))
                .unwrap();
        assert_eq!(text, r#"["","f",null,null,{"disc":"d.png"}]"#);
    }
}
