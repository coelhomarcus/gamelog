use std::{cmp::Reverse, collections::HashMap};

use chrono::{DateTime, NaiveDate};
use reqwest::{Client, RequestBuilder, header};
use serde::{Deserialize, de::IgnoredAny};
use serde_json::{Value, json};
use uroboros_shared::{
    AccountList, BoxArt, BoxImage, DatePrecision, Platform, PlatformGame, Provider, Release,
    Screenshot, SearchResult, Showcase,
};

use super::fetch_json;
use crate::{
    config::VndbAccount,
    error::{Error, Result},
};

const NAME: &str = "VNDB";
const LIST_PAGE_SIZE: usize = 100;
/// VNDB users vote 0 (safe) to 2 (explicit); the API returns the average.
const EXPLICIT_THRESHOLD: f32 = 1.3;

/// Searching is public; only the user's list needs an account.
pub struct Vndb {
    http: Client,
    api: String,
    account: Option<VndbAccount>,
}

#[derive(Deserialize)]
struct Response<T> {
    results: Vec<T>,
    #[serde(default)]
    more: bool,
}

#[derive(Deserialize)]
struct User {
    id: String,
}

/// Dates and votes are the user's own; `vn` is the subset of fields a row needs.
#[derive(Deserialize)]
struct ListEntry {
    id: String,
    /// 10 to 100.
    vote: Option<u8>,
    added: i64,
    started: Option<String>,
    finished: Option<String>,
    #[serde(default)]
    labels: Vec<Label>,
    vn: ListedNovel,
}

#[derive(Deserialize)]
struct Label {
    id: i64,
}

/// Every other name of a novel.
#[derive(Deserialize)]
struct Names {
    alttitle: Option<String>,
    #[serde(default)]
    titles: Vec<Title>,
    #[serde(default)]
    aliases: Vec<String>,
}

impl Names {
    fn into_list(self) -> Vec<String> {
        let titles = self.titles.into_iter();
        self.alttitle
            .into_iter()
            .chain(titles.flat_map(|t| [Some(t.title), t.latin]).flatten())
            .chain(self.aliases)
            .collect()
    }
}

#[derive(Deserialize)]
struct ListedNovel {
    title: String,
    #[serde(flatten)]
    names: Names,
    image: Option<Image>,
    /// `2027-03-15`, `2027-03`, `2027` or `TBA`.
    released: Option<String>,
}

#[derive(Deserialize)]
struct VisualNovel {
    id: String,
    title: String,
    #[serde(flatten)]
    names: Names,
    released: Option<String>,
    image: Option<Image>,
    description: Option<String>,
    #[serde(default)]
    developers: Vec<Developer>,
    #[serde(default)]
    platforms: Vec<String>,
    #[serde(default)]
    screenshots: Vec<Image>,
}

#[derive(Deserialize)]
struct Title {
    title: String,
    latin: Option<String>,
}

#[derive(Deserialize)]
struct Image {
    url: String,
    /// Covers have none.
    thumbnail: Option<String>,
    sexual: f32,
    violence: f32,
}

impl Image {
    fn is_explicit(&self) -> bool {
        self.sexual >= EXPLICIT_THRESHOLD || self.violence >= EXPLICIT_THRESHOLD
    }
}

/// A release, for what it was sold in.
#[derive(Deserialize)]
struct Package {
    #[serde(default)]
    vns: Vec<IgnoredAny>,
    #[serde(default)]
    images: Vec<PackageImage>,
}

#[derive(Deserialize)]
struct PackageImage {
    #[serde(rename = "type")]
    side: PackageSide,
    #[serde(flatten)]
    image: Image,
    dims: [u32; 2],
    /// Taken with a camera, at whatever angle, and not scanned.
    #[serde(default)]
    photo: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
enum PackageSide {
    #[serde(rename = "pkgfront")]
    Front,
    #[serde(rename = "pkgback")]
    Back,
    #[serde(rename = "pkgside")]
    Spine,
    /// What comes in the box, and the art of those sold without one.
    #[serde(other)]
    Other,
}

impl Package {
    fn side(&self, side: PackageSide) -> Option<&PackageImage> {
        self.images.iter().find(|image| image.side == side)
    }

    fn art(&self) -> Option<BoxArt> {
        let side = |side| {
            let image = &self.side(side)?.image;
            Some(BoxImage {
                url: image.url.clone(),
                explicit: image.is_explicit(),
            })
        };
        Some(BoxArt {
            front: side(PackageSide::Front)?,
            spine: side(PackageSide::Spine),
            back: Some(side(PackageSide::Back)?),
            system: None,
            region: None,
            disc: None,
            cart_front: None,
            cart_back: None,
        })
    }

    /// How good the images are to draw the box with, from what matters most: all the sides, of this
    /// novel alone, which the user would not rather have hidden, flat and large enough.
    fn worth(&self) -> (bool, bool, bool, bool, u32) {
        /// Pixels past which a larger scan shows no better.
        const ENOUGH: u32 = 1_000_000;
        let drawn = [PackageSide::Front, PackageSide::Spine, PackageSide::Back];
        let sides: Vec<_> = (drawn.into_iter())
            .filter_map(|side| self.side(side))
            .collect();
        let size = (self.side(PackageSide::Front))
            .map_or(0, |image| image.dims[0].saturating_mul(image.dims[1]));
        (
            self.side(PackageSide::Spine).is_some(),
            self.vns.len() <= 1,
            !sides.iter().any(|image| image.image.is_explicit()),
            !sides.iter().any(|image| image.photo),
            size.min(ENOUGH),
        )
    }
}

#[derive(Deserialize)]
struct Developer {
    name: String,
}

impl Vndb {
    pub fn new(http: Client, api: String, account: Option<VndbAccount>) -> Self {
        Self { http, api, account }
    }

    pub fn has_account(&self) -> bool {
        self.account.is_some()
    }

    pub async fn search(&self, query: &str) -> Result<Vec<SearchResult>> {
        self.novels(json!(["search", "=", query]), "searchrank")
            .await
    }

    /// `id` looks like `v97`.
    pub async fn details(&self, id: &str) -> Result<Option<SearchResult>> {
        let found = self.novels(json!(["id", "=", id]), "id").await?;
        Ok(found.into_iter().next())
    }

    /// What VNDB shows of a novel. `None` when it has no such novel.
    pub async fn showcase(&self, id: &str) -> Result<Option<Showcase>> {
        let body = json!({
            "filters": ["id", "=", id],
            "fields": "title, released, description, developers.name, screenshots.url, \
                       screenshots.thumbnail, screenshots.sexual, screenshots.violence",
        });
        let response: Response<VisualNovel> =
            fetch_json(NAME, self.http.post(format!("{}/vn", self.api)).json(&body)).await?;
        Ok(response.results.into_iter().next().map(Showcase::from))
    }

    async fn novels(&self, filters: Value, sort: &str) -> Result<Vec<SearchResult>> {
        let body = json!({
            "filters": filters,
            "fields": "title, alttitle, titles.title, titles.latin, aliases, released, \
                       image.url, image.sexual, image.violence, description, developers.name, \
                       platforms",
            "sort": sort,
            "results": 25,
        });
        let response: Response<VisualNovel> =
            fetch_json(NAME, self.http.post(format!("{}/vn", self.api)).json(&body)).await?;
        Ok(response
            .results
            .into_iter()
            .map(SearchResult::from)
            .collect())
    }

    /// The boxes of a novel that have both a front and a back, the best first.
    pub async fn boxes(&self, novel: &str) -> Result<Vec<BoxArt>> {
        /// Some were sold again and again.
        const ENOUGH: usize = 12;
        let body = json!({
            "filters": ["vn", "=", ["id", "=", novel]],
            "fields": "vns.id, images.type, images.url, images.dims, images.sexual, \
                       images.violence, images.photo",
            "sort": "released",
            "results": 100,
        });
        let request = self.http.post(format!("{}/release", self.api));
        let response: Response<Package> = fetch_json(NAME, request.json(&body)).await?;
        let mut releases = response.results;
        // The oldest first among equals, as they came.
        releases.sort_by_key(|release| Reverse(release.worth()));
        Ok((releases.iter())
            .filter_map(Package::art)
            .take(ENOUGH)
            .collect())
    }

    /// The whole list of the user: wishlist, progress, dates and votes.
    pub async fn account_games(&self) -> Result<Vec<PlatformGame>> {
        let account = self.account.as_ref().ok_or(Error::NotConfigured(NAME))?;
        let user = self.user_id(account).await?;
        let mut games = Vec::new();
        for page in 1.. {
            let body = json!({
                "user": user,
                "fields": "vote, added, started, finished, labels.id, vn.title, \
                           vn.alttitle, vn.titles.title, vn.titles.latin, vn.aliases, \
                           vn.image.url, vn.image.sexual, vn.image.violence, vn.released",
                "sort": "added",
                "reverse": true,
                "results": LIST_PAGE_SIZE,
                "page": page,
            });
            let request = self.http.post(format!("{}/ulist", self.api)).json(&body);
            let response: Response<ListEntry> =
                fetch_json(NAME, authorize(request, account)).await?;
            games.extend(
                response
                    .results
                    .into_iter()
                    .filter_map(ListEntry::into_game),
            );
            if !response.more {
                break;
            }
        }
        Ok(games)
    }

    async fn user_id(&self, account: &VndbAccount) -> Result<String> {
        let name = account.user.as_str();
        let is_id = name
            .strip_prefix('u')
            .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()));
        if is_id {
            return Ok(name.to_owned());
        }
        // The reply has the query as its only key, with `null` when nobody has that name.
        let found: HashMap<String, Option<User>> = fetch_json(
            NAME,
            self.http
                .get(format!("{}/user", self.api))
                .query(&[("q", name)]),
        )
        .await?;
        found
            .into_values()
            .flatten()
            .next()
            .map(|user| user.id)
            .ok_or_else(|| Error::upstream(NAME, "user not found; check VNDB_USER"))
    }
}

fn authorize(request: RequestBuilder, account: &VndbAccount) -> RequestBuilder {
    match &account.token {
        Some(token) => request.header(header::AUTHORIZATION, format!("Token {token}")),
        None => request,
    }
}

impl ListEntry {
    /// `None` for blacklisted novels: the user asked not to see them.
    fn into_game(self) -> Option<PlatformGame> {
        Some(PlatformGame {
            list: account_list(&self.labels)?,
            image_explicit: self.vn.image.as_ref().is_some_and(Image::is_explicit),
            image_url: self.vn.image.map(|image| image.url),
            added_at: DateTime::from_timestamp(self.added, 0),
            started_on: self.started.as_deref().and_then(|date| date.parse().ok()),
            finished_on: self.finished.as_deref().and_then(|date| date.parse().ok()),
            rating: self.vote.map(|vote| ((vote + 5) / 10).clamp(1, 10)),
            alternative_titles: self.vn.names.into_list(),
            release: self.vn.released.as_deref().and_then(release),
            ..PlatformGame::new(Platform::Vndb, self.id, self.vn.title)
        })
    }
}

/// VNDB has fixed ids for its own labels. A novel can have several, so the one that says the
/// most about now wins. Custom labels are ignored.
fn account_list(labels: &[Label]) -> Option<AccountList> {
    const BLACKLIST: i64 = 6;
    let has = |id| labels.iter().any(|label| label.id == id);
    let known = [
        (1, AccountList::Playing),
        (2, AccountList::Finished),
        (3, AccountList::Paused),
        (4, AccountList::Dropped),
        (5, AccountList::Wishlist),
    ];
    match known.into_iter().find(|(id, _)| has(*id)) {
        Some((_, list)) => Some(list),
        None if has(BLACKLIST) => None,
        None => Some(AccountList::Library),
    }
}

impl From<VisualNovel> for Showcase {
    fn from(vn: VisualNovel) -> Self {
        Self {
            summary: vn.description.as_deref().map(strip_markup),
            release_date: vn.released.as_deref().and_then(parse_release),
            developers: vn.developers.into_iter().map(|d| d.name).collect(),
            screenshots: vn
                .screenshots
                .into_iter()
                .map(|shot| Screenshot {
                    explicit: shot.is_explicit(),
                    thumb_url: shot.thumbnail.unwrap_or_else(|| shot.url.clone()),
                    url: shot.url,
                })
                .collect(),
            ..Self::default()
        }
    }
}

impl From<VisualNovel> for SearchResult {
    fn from(vn: VisualNovel) -> Self {
        Self {
            provider: Provider::Vndb,
            external_id: vn.id,
            title: vn.title,
            alternative_titles: vn.names.into_list(),
            cover_explicit: vn.image.as_ref().is_some_and(Image::is_explicit),
            cover_url: vn.image.map(|image| image.url),
            hero_url: None,
            summary: vn.description.as_deref().map(strip_markup),
            release_date: vn.released.as_deref().and_then(parse_release),
            developer: vn.developers.into_iter().next().map(|d| d.name),
            genres: vec!["Visual Novel".into()],
            platforms: vn.platforms.iter().map(|p| system_name(p)).collect(),
        }
    }
}

fn system_name(code: &str) -> String {
    match code {
        "win" => "PC".into(),
        "swi" => "Switch".into(),
        "psv" => "PS Vita".into(),
        other => other.to_uppercase(),
    }
}

/// Release dates may be partial ("2002-03", "2002") or words ("TBA").
/// A release date with only the parts VNDB knows. `TBA` is announced without a date.
fn release(value: &str) -> Option<Release> {
    if value.eq_ignore_ascii_case("tba") {
        return Some(Release::coming());
    }
    let precision = match value.split('-').count() {
        1 => DatePrecision::Year,
        2 => DatePrecision::Month,
        _ => DatePrecision::Day,
    };
    Some(Release::within(parse_release(value)?, precision))
}

fn parse_release(value: &str) -> Option<NaiveDate> {
    let mut parts = value.split('-');
    let year = parts.next()?.parse().ok()?;
    let mut next_or_first = || parts.next().map_or(Some(1), |part| part.parse().ok());
    NaiveDate::from_ymd_opt(year, next_or_first()?, next_or_first()?)
}

/// Removes BBCode-like tags, keeping their text. Other bracketed text stays.
fn strip_markup(text: &str) -> String {
    const TAGS: &[&str] = &["b", "i", "u", "s", "url", "spoiler", "quote", "raw", "code"];
    let mut output = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('[') {
        output.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find(']') {
            Some(end)
                if after[..end]
                    .trim_start_matches('/')
                    .split('=')
                    .next()
                    .is_some_and(|tag| TAGS.contains(&tag.to_lowercase().as_str())) =>
            {
                rest = &after[end + 1..];
            }
            _ => {
                output.push('[');
                rest = after;
            }
        }
    }
    output.push_str(rest);
    output.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_tags_but_keeps_other_brackets() {
        assert_eq!(
            strip_markup("A [b]bold[/b] [url=https://x.y]link[/url] [From Steam]"),
            "A bold link [From Steam]"
        );
        assert_eq!(strip_markup("open [ bracket"), "open [ bracket");
    }

    #[test]
    fn parses_partial_dates() {
        assert_eq!(
            parse_release("2002-03"),
            NaiveDate::from_ymd_opt(2002, 3, 1)
        );
        assert_eq!(parse_release("2002"), NaiveDate::from_ymd_opt(2002, 1, 1));
        assert_eq!(parse_release("TBA"), None);
    }
}
