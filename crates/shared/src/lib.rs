//! Domain types and API payloads shared by the server and the desktop app.

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

/// Where a game stands in the backlog.
///
/// There is deliberately no `Finished` variant: finishing a game is recorded by hand as a
/// [`FinishedEntry`], never derived from a status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameStatus {
    Playing,
    Backlog,
    Wishlist,
    Paused,
    Dropped,
}

impl GameStatus {
    pub const ALL: [Self; 5] = [
        Self::Playing,
        Self::Backlog,
        Self::Wishlist,
        Self::Paused,
        Self::Dropped,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Playing => "playing",
            Self::Backlog => "backlog",
            Self::Wishlist => "wishlist",
            Self::Paused => "paused",
            Self::Dropped => "dropped",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.as_str() == value)
    }
}

/// The editable part of a game. Updates replace every field.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GameInput {
    pub title: String,
    pub status: Option<GameStatus>,
    pub platform: Option<String>,
    pub started_on: Option<NaiveDate>,
    pub notes: String,
    pub cover_url: Option<String>,
    /// The cover was flagged as sexual or violent by its source.
    pub cover_explicit: bool,
    pub hero_url: Option<String>,
    /// The logo the user chose. Without one, the page looks for it ([`PageArt`]).
    pub logo_url: Option<String>,
    pub logo_place: Option<LogoPlace>,
    pub summary: Option<String>,
    pub release_date: Option<NaiveDate>,
    pub developer: Option<String>,
    pub genres: Vec<String>,
    pub igdb_id: Option<i64>,
    pub vndb_id: Option<String>,
    pub steam_app_id: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Game {
    pub id: i64,
    #[serde(flatten)]
    pub data: GameInput,
    /// Filled by the server on request, never by the user, so it is not part of [`GameInput`].
    #[serde(default)]
    pub time_to_beat: Option<TimeToBeat>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimeSource {
    Igdb,
    Howlongtobeat,
}

/// How long players take to finish a game, in seconds. A time nobody reported stays empty.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimeToBeat {
    pub source: TimeSource,
    /// The id of the game at the source.
    pub external_id: String,
    /// The story alone.
    pub main: Option<u32>,
    /// The story and some side content.
    pub extra: Option<u32>,
    /// Everything.
    pub complete: Option<u32>,
    /// How many players the averages come from, when the source says.
    pub submissions: Option<u32>,
    pub fetched_at: DateTime<Utc>,
}

impl TimeToBeat {
    pub fn is_empty(&self) -> bool {
        self.main.is_none() && self.extra.is_none() && self.complete.is_none()
    }
}

/// The editable part of one completed playthrough.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FinishedInput {
    pub game_id: i64,
    pub started_on: Option<NaiveDate>,
    pub finished_on: Option<NaiveDate>,
    pub platform: Option<String>,
    pub notes: String,
    /// 1 to 10.
    pub rating: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FinishedEntry {
    pub id: i64,
    #[serde(flatten)]
    pub data: FinishedInput,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Platform {
    Steam,
    Playstation,
    Vndb,
    /// JAST Store, once JAST USA: visual novels sold as files to download.
    Jast,
}

impl Platform {
    pub const ALL: [Self; 4] = [Self::Steam, Self::Playstation, Self::Vndb, Self::Jast];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Steam => "steam",
            Self::Playstation => "playstation",
            Self::Vndb => "vndb",
            Self::Jast => "jast",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.as_str() == value)
    }
}

/// The list of the account a game is in.
///
/// `Finished` is what VNDB says. It only helps the user fill in a [`FinishedEntry`]; nothing
/// turns one into the other without them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountList {
    /// Owned or played, with nothing more specific known.
    #[default]
    Library,
    Playing,
    Finished,
    Paused,
    Dropped,
    Wishlist,
}

impl AccountList {
    pub const ALL: [Self; 6] = [
        Self::Library,
        Self::Playing,
        Self::Finished,
        Self::Paused,
        Self::Dropped,
        Self::Wishlist,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Library => "library",
            Self::Playing => "playing",
            Self::Finished => "finished",
            Self::Paused => "paused",
            Self::Dropped => "dropped",
            Self::Wishlist => "wishlist",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|list| list.as_str() == value)
    }
}

/// A game reported by an account: Steam, PlayStation, VNDB or JAST Store. It is not part of the
/// catalogue until the user adds it, at which point `game_id` points to the catalogue entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlatformGame {
    pub platform: Platform,
    pub external_id: String,
    pub name: String,
    pub list: AccountList,
    /// What its store shows it with: a banner on Steam, the only art there is elsewhere.
    pub image_url: Option<String>,
    /// The box art, where the account has it apart from the image.
    #[serde(default)]
    pub cover_url: Option<String>,
    /// The small square it has in a list. Only Steam gives one.
    #[serde(default)]
    pub icon_url: Option<String>,
    /// The image was flagged as sexual or violent by its source.
    pub image_explicit: bool,
    pub playtime_minutes: i64,
    pub last_played_at: Option<DateTime<Utc>>,
    /// Trophy completion percentage.
    pub trophy_progress: Option<u8>,
    /// Console generation, such as "PS5".
    pub system: Option<String>,
    /// When it entered the list.
    pub added_at: Option<DateTime<Utc>>,
    pub started_on: Option<NaiveDate>,
    pub finished_on: Option<NaiveDate>,
    /// 1 to 10.
    pub rating: Option<u8>,
    /// Other names of the game, to recognise it in the catalogue.
    #[serde(default)]
    pub alternative_titles: Vec<String>,
    pub game_id: Option<i64>,
    /// The playthrough in "Zerados" this stands for, as told by the user.
    #[serde(default)]
    pub finished_id: Option<i64>,
    /// The user undid the link, so syncs leave it alone.
    #[serde(default)]
    pub unlinked: bool,
    /// The user does not want to see it in the account.
    #[serde(default)]
    pub hidden: bool,
    /// Lent by another member of the Steam family, not owned.
    #[serde(default)]
    pub shared: bool,
    /// The PlayStation trophy list of the game (`npCommunicationId`).
    #[serde(default)]
    pub trophy_id: Option<String>,
    /// Extra content for another game, the one named in `alternative_titles`: a DLC or a patch of
    /// JAST Store. It is never that game, and is brought apart from it.
    #[serde(default)]
    pub is_addition: bool,
    /// When the store says the game comes out. Only some stores say, and only for some lists.
    #[serde(default)]
    pub release: Option<Release>,
    /// What the user chose to see in place of the images above.
    #[serde(default)]
    pub artwork: ChosenArtwork,
}

/// How much of a release date a store gives.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DatePrecision {
    #[default]
    Day,
    Month,
    Quarter,
    Year,
}

/// When a game comes out, as precisely as its store says and no more.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    /// The first day of the period the store gives. `None` when the store says only that the
    /// game is coming.
    pub date: Option<NaiveDate>,
    #[serde(default)]
    pub precision: DatePrecision,
}

impl Release {
    pub fn on(date: NaiveDate) -> Self {
        Self {
            date: Some(date),
            precision: DatePrecision::Day,
        }
    }

    /// Announced, with no date.
    pub fn coming() -> Self {
        Self {
            date: None,
            precision: DatePrecision::Day,
        }
    }

    /// A date of the period, made into the first day of it.
    pub fn within(date: NaiveDate, precision: DatePrecision) -> Self {
        use chrono::Datelike as _;
        let month = match precision {
            DatePrecision::Day | DatePrecision::Month => date.month(),
            DatePrecision::Quarter => (date.month0() / 3) * 3 + 1,
            DatePrecision::Year => 1,
        };
        let day = if precision == DatePrecision::Day {
            date.day()
        } else {
            1
        };
        Self {
            date: NaiveDate::from_ymd_opt(date.year(), month, day),
            precision,
        }
    }

    /// The last day of the period, when there is one.
    pub fn last_day(&self) -> Option<NaiveDate> {
        let date = self.date?;
        let months = match self.precision {
            DatePrecision::Day => return Some(date),
            DatePrecision::Month => 1,
            DatePrecision::Quarter => 3,
            DatePrecision::Year => 12,
        };
        date.checked_add_months(chrono::Months::new(months))?
            .pred_opt()
    }

    /// Not out yet as of `today`: announced without a date, or due today or later. A game due
    /// some time in a period counts as coming until the period ends.
    pub fn is_upcoming(&self, today: NaiveDate) -> bool {
        self.last_day().is_none_or(|last| last >= today)
    }
}

impl PlatformGame {
    pub fn new(platform: Platform, external_id: String, name: String) -> Self {
        Self {
            platform,
            external_id,
            name,
            list: AccountList::default(),
            image_url: None,
            cover_url: None,
            icon_url: None,
            image_explicit: false,
            playtime_minutes: 0,
            last_played_at: None,
            trophy_progress: None,
            system: None,
            added_at: None,
            started_on: None,
            finished_on: None,
            rating: None,
            alternative_titles: vec![],
            game_id: None,
            finished_id: None,
            unlinked: false,
            hidden: false,
            shared: false,
            trophy_id: None,
            is_addition: false,
            release: None,
            artwork: ChosenArtwork::default(),
        }
    }

    /// What to show where a cover goes.
    pub fn cover(&self) -> Option<&str> {
        (self.artwork.cover_url.as_deref())
            .or(self.cover_url.as_deref())
            .or(self.image_url.as_deref())
    }

    /// Whether [`Self::cover`] is flagged as sexual or violent.
    pub fn cover_explicit(&self) -> bool {
        match self.artwork.cover_url {
            Some(_) => self.artwork.cover_explicit,
            None => self.image_explicit,
        }
    }
}

/// Images the user gave an account game. Once it is in the catalogue, those of its [`Game`] count.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChosenArtwork {
    pub cover_url: Option<String>,
    #[serde(default)]
    pub cover_explicit: bool,
    pub hero_url: Option<String>,
    #[serde(default)]
    pub logo_url: Option<String>,
    #[serde(default)]
    pub logo_place: Option<LogoPlace>,
}

impl ChosenArtwork {
    pub fn is_empty(&self) -> bool {
        self.cover_url.is_none()
            && self.hero_url.is_none()
            && self.logo_url.is_none()
            && self.logo_place.is_none()
    }
}

/// Where on the banner the logo of a game is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogoPosition {
    TopLeft,
    Top,
    TopRight,
    Left,
    Center,
    Right,
    /// Where Steam puts those nobody moved.
    #[default]
    BottomLeft,
    Bottom,
    BottomRight,
}

impl LogoPosition {
    /// Row by row, as they are on the banner.
    pub const ALL: [Self; 9] = [
        Self::TopLeft,
        Self::Top,
        Self::TopRight,
        Self::Left,
        Self::Center,
        Self::Right,
        Self::BottomLeft,
        Self::Bottom,
        Self::BottomRight,
    ];
}

/// How the user placed a logo over its banner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogoPlace {
    pub position: LogoPosition,
    /// In percent of the usual size.
    pub size: u8,
}

impl LogoPlace {
    pub const SIZES: std::ops::RangeInclusive<u8> = 50..=200;
}

impl Default for LogoPlace {
    fn default() -> Self {
        Self {
            position: LogoPosition::default(),
            size: 100,
        }
    }
}

/// What the top of the page of a game is drawn with when the user chose nothing: the art Steam made
/// for its library, or what SteamGridDB has.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageArt {
    pub logo_url: Option<String>,
    pub hero_url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NewsKind {
    /// A fix or a patch, which comes without a picture.
    SmallUpdate,
    Update,
    MajorUpdate,
    Event,
    News,
}

/// Something the developer of a Steam game announced.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewsItem {
    pub kind: NewsKind,
    pub title: String,
    pub published_at: DateTime<Utc>,
    /// How it begins, in plain text.
    pub summary: Option<String>,
    pub image_url: Option<String>,
    /// Its page in the store.
    pub url: String,
}

/// Gives an account game its images. Without any, it goes back to those of its store. In a backup,
/// it may name a game that is no longer in the account.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccountArtwork {
    pub platform: Platform,
    pub external_id: String,
    #[serde(flatten)]
    pub artwork: ChosenArtwork,
}

/// Hides an account game from its account, or shows it again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HidePlatformGame {
    pub platform: Platform,
    pub external_id: String,
    pub hidden: bool,
}

/// Adds a platform game to the catalogue, or links it to a game that is already there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AddPlatformGame {
    pub platform: Platform,
    pub external_id: String,
    /// Link to this game instead of creating one.
    pub game_id: Option<i64>,
    pub status: Option<GameStatus>,
}

/// Says which game of the catalogue, and which playthrough, an account game is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinkPlatformGame {
    pub platform: Platform,
    pub external_id: String,
    /// `None` undoes the link.
    pub game_id: Option<i64>,
    pub finished_id: Option<i64>,
}

/// Everything the desktop app needs, fetched in one request.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Library {
    pub games: Vec<Game>,
    pub finished: Vec<FinishedEntry>,
    pub platform_games: Vec<PlatformGame>,
    /// The latest first. Missing from servers older than the sessions.
    #[serde(default)]
    pub sessions: Vec<PlaySession>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    Igdb,
    Vndb,
    Steam,
}

impl Provider {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Igdb => "igdb",
            Self::Vndb => "vndb",
            Self::Steam => "steam",
        }
    }
}

/// A game found in a metadata provider.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchResult {
    pub provider: Provider,
    pub external_id: String,
    pub title: String,
    /// Other names the provider knows, used only for matching.
    #[serde(default)]
    pub alternative_titles: Vec<String>,
    pub cover_url: Option<String>,
    pub cover_explicit: bool,
    pub hero_url: Option<String>,
    pub summary: Option<String>,
    pub release_date: Option<NaiveDate>,
    pub developer: Option<String>,
    pub genres: Vec<String>,
    pub platforms: Vec<String>,
}

impl SearchResult {
    /// Copies provider metadata into `input`. What the user typed (title, status, dates,
    /// notes) is left alone, and a field the provider does not know keeps its value.
    pub fn apply_to(&self, input: &mut GameInput) {
        if self.cover_url.is_some() {
            input.cover_url = self.cover_url.clone();
            input.cover_explicit = self.cover_explicit;
        }
        replace_if_some(&mut input.hero_url, &self.hero_url);
        replace_if_some(&mut input.summary, &self.summary);
        replace_if_some(&mut input.release_date, &self.release_date);
        replace_if_some(&mut input.developer, &self.developer);
        if !self.genres.is_empty() {
            input.genres = self.genres.clone();
        }
        match self.provider {
            Provider::Igdb => input.igdb_id = self.external_id.parse().ok(),
            Provider::Steam => input.steam_app_id = self.external_id.parse().ok(),
            Provider::Vndb => input.vndb_id = Some(self.external_id.clone()),
        }
    }
}

fn replace_if_some<T: Clone>(target: &mut Option<T>, source: &Option<T>) {
    if source.is_some() {
        target.clone_from(source);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtworkKind {
    Cover,
    Hero,
    /// The name of the game as drawn by its artists, over nothing.
    Logo,
    /// Square, for a shortcut on the desktop.
    Icon,
}

/// Where images to choose from come from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtworkSource {
    #[default]
    Steamgriddb,
    Rawg,
}

/// A game of an [`ArtworkSource`], found by name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArtworkGame {
    /// The id at the source.
    pub id: i64,
    pub name: String,
    pub year: Option<i32>,
}

/// An image offered by an [`ArtworkSource`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Artwork {
    pub url: String,
    pub thumb_url: String,
    pub explicit: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrophyGrade {
    Bronze,
    Silver,
    Gold,
    Platinum,
}

/// One Steam achievement or PlayStation trophy.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Achievement {
    pub name: String,
    /// Withheld by some sources while a hidden achievement is locked.
    pub description: Option<String>,
    pub icon_url: Option<String>,
    pub unlocked: bool,
    pub unlocked_at: Option<DateTime<Utc>>,
    /// The source keeps it secret until it is unlocked.
    pub hidden: bool,
    /// PlayStation only.
    pub grade: Option<TrophyGrade>,
    /// Percent of players who have it.
    pub rarity: Option<f32>,
}

/// The achievements of one account game linked to a catalogue game.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AchievementSet {
    pub platform: Platform,
    pub external_id: String,
    pub name: String,
    pub achievements: Vec<Achievement>,
}

/// Achievements of a game, and the accounts that could not be read.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AchievementReport {
    pub sets: Vec<AchievementSet>,
    /// One line per account that failed. The others are still shown.
    pub errors: Vec<String>,
}

/// Who the user is on a connected account, for the sidebar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccountProfile {
    pub platform: Platform,
    pub name: String,
    pub avatar_url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Presence {
    Online,
    Away,
    /// Or hiding it: the platforms do not tell the two apart.
    Offline,
}

/// The game a friend has open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FriendGame {
    pub name: String,
    /// Only for games of the Steam store.
    pub steam_app_id: Option<i64>,
}

/// A friend the user has on a connected account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Friend {
    /// The id at the platform.
    pub id: String,
    pub name: String,
    pub avatar_url: Option<String>,
    pub presence: Presence,
    pub game: Option<FriendGame>,
    /// The console in use, such as "PS5".
    pub system: Option<String>,
    pub last_seen: Option<DateTime<Utc>>,
}

/// Why the friends of an account could not be read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FriendsProblem {
    /// The friend list of the user is not public, which Steam requires.
    PrivateList,
    /// The platform refused the sign-in.
    Expired,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountFriends {
    pub platform: Platform,
    pub friends: Vec<Friend>,
    pub problem: Option<FriendsProblem>,
}

/// A Steam friend who owns a game, and how long they have played it. Only friends whose game
/// details are public can be told apart; the others are left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FriendOwner {
    /// The id at Steam.
    pub id: String,
    pub name: String,
    pub avatar_url: Option<String>,
    pub playtime_minutes: i64,
}

/// A game the Steam friends played in the last two weeks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrendingGame {
    pub steam_app_id: i64,
    pub name: String,
    /// The wide art of the store.
    pub image_url: Option<String>,
    /// Who played it, most first. Their `playtime_minutes` are those of the two weeks.
    pub players: Vec<FriendOwner>,
}

impl TrendingGame {
    /// Minutes all the friends played it in the two weeks.
    pub fn minutes(&self) -> i64 {
        self.players.iter().map(|p| p.playtime_minutes).sum()
    }
}

/// A store whose shelves the app shows. Each has a page of its own: what two stores sell is never
/// mixed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Store {
    Steam,
    Jast,
}

impl Store {
    pub const ALL: [Self; 2] = [Self::Steam, Self::Jast];

    pub fn as_str(self) -> &'static str {
        self.platform().as_str()
    }

    /// The account where what is bought in this store goes.
    pub fn platform(self) -> Platform {
        match self {
            Self::Steam => Platform::Steam,
            Self::Jast => Platform::Jast,
        }
    }

    /// The shelves of the store, in the order its integration answers with them, so its page can
    /// be laid out while they come. The integrations test that they agree.
    pub fn shelves(self) -> &'static [ShelfKind] {
        match self {
            Self::Steam => &[
                ShelfKind::TopSellers,
                ShelfKind::NewReleases,
                ShelfKind::Deals,
                ShelfKind::Upcoming,
                ShelfKind::HighlyRated,
                ShelfKind::Free,
            ],
            Self::Jast => &[
                ShelfKind::Featured,
                ShelfKind::Deals,
                ShelfKind::Hot,
                ShelfKind::TopSellers,
                ShelfKind::NewReleases,
                ShelfKind::Upcoming,
                ShelfKind::HighlyRated,
            ],
        }
    }
}

/// What a game costs in a store now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoreOffer {
    pub discount_percent: u8,
    /// Before the discount. Both as the store writes them, such as "R$ 199,90".
    pub initial_formatted: String,
    pub current_formatted: String,
}

/// A game a store sells.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoreItem {
    pub store: Store,
    /// What the store calls it: the app of Steam, the code of a product of JAST Store.
    pub id: String,
    pub name: String,
    /// Wide art, as stores show their games in lines.
    pub image_url: Option<String>,
    /// The image was flagged as sexual or violent by the store.
    #[serde(default)]
    pub image_explicit: bool,
    /// `None` for a game that is free or has no price yet.
    pub offer: Option<StoreOffer>,
    #[serde(default)]
    pub is_free: bool,
    /// When it comes out, for a game that is not out yet.
    #[serde(default)]
    pub upcoming: Option<Release>,
    /// Its page on the site of the store.
    pub url: String,
}

impl StoreItem {
    /// The app it is on Steam, when that is where it is sold.
    pub fn steam_app_id(&self) -> Option<i64> {
        match self.store {
            Store::Steam => self.id.parse().ok(),
            Store::Jast => None,
        }
    }
}

/// What the games of a shelf have in common. The stores draw up their own lists; these are the ones
/// they share, and not every store has every one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShelfKind {
    Featured,
    Deals,
    /// Selling well these days.
    Hot,
    TopSellers,
    NewReleases,
    Upcoming,
    HighlyRated,
    Free,
}

/// A line of the page of a store, such as its deals or its best sellers. Games the user already has
/// in an account are left out: a store shows what one can still get.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoreShelf {
    pub kind: ShelfKind,
    pub items: Vec<StoreItem>,
}

/// What a store found by name, most relevant first. Unlike a shelf it keeps what the user already
/// has: a game looked for by name is expected among the results.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StoreSearch {
    pub items: Vec<StoreItem>,
    /// Of the items the user bought, the id of the game in the account, by the id of the item.
    #[serde(default)]
    pub bought: std::collections::BTreeMap<String, String>,
}

/// What a game costs on Steam now, in cents of `currency`. Free games have none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorePrice {
    pub steam_app_id: i64,
    pub currency: String,
    /// Before the discount.
    pub initial: i64,
    pub current: i64,
    pub discount_percent: u8,
    /// As the store writes them, such as "R$ 199,90".
    pub initial_formatted: String,
    pub current_formatted: String,
}

impl From<StorePrice> for StoreOffer {
    fn from(price: StorePrice) -> Self {
        Self {
            discount_percent: price.discount_percent,
            initial_formatted: price.initial_formatted,
            current_formatted: price.current_formatted,
        }
    }
}

/// A picture of a game being played.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Screenshot {
    pub url: String,
    pub thumb_url: String,
    /// Flagged as sexual or violent by its source.
    pub explicit: bool,
}

/// What Steam players think of a game.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reviews {
    /// In the words of the store, such as "Muito positivas".
    pub label: String,
    pub percent_positive: u8,
    pub count: u32,
}

/// How a store presents a game. Read when the user looks at it and never stored.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Showcase {
    pub summary: Option<String>,
    pub release_date: Option<NaiveDate>,
    pub developers: Vec<String>,
    pub publishers: Vec<String>,
    /// Genres, or the tags players gave it.
    pub tags: Vec<String>,
    pub reviews: Option<Reviews>,
    pub screenshots: Vec<Screenshot>,
    /// Wide art of the game, for the top of its page.
    #[serde(default)]
    pub hero_url: Option<String>,
}

/// A text to put into Brazilian Portuguese.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranslationRequest {
    pub text: String,
    /// Only a translation made before, which spends nothing of the translator's monthly quota.
    #[serde(default)]
    pub cached_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Translation {
    pub text: String,
}

/// Which integrations have credentials on the server.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntegrationStatus {
    pub igdb: bool,
    /// The user's list. Searching VNDB needs no configuration.
    pub vndb: bool,
    pub steam: bool,
    pub playstation: bool,
    /// Sony refused the last sign-in, so `PSN_NPSSO` is wrong or has expired.
    #[serde(default)]
    pub playstation_expired: bool,
    #[serde(default)]
    pub jast: bool,
    pub steamgriddb: bool,
    #[serde(default)]
    pub rawg: bool,
    /// Translates descriptions into Portuguese when asked.
    #[serde(default)]
    pub deepl: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncReport {
    pub total: usize,
    /// Why the wishlist could not be read. The rest was synced and the previous wishlist kept.
    #[serde(default)]
    pub wishlist_error: Option<String>,
    /// Why the games lent by the Steam family could not be read. The previous ones were kept.
    #[serde(default)]
    pub family_error: Option<String>,
}

/// What a file of a store is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StoreFileKind {
    Game,
    Patch,
    /// Soundtracks, artbooks, wallpapers.
    Extra,
}

/// One file the user may download of a game they own on JAST Store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoreFile {
    pub kind: StoreFileKind,
    #[serde(flatten)]
    pub id: StoreFileId,
    /// As the store names it.
    pub label: String,
    pub version: Option<String>,
}

/// How JAST Store knows a file. Both ids are needed to ask for its address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct StoreFileId {
    pub game_id: i64,
    pub link_id: i64,
}

/// Where a file can be downloaded from. Signed by the store, so it only works for a while.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadLink {
    pub url: String,
}

/// Why IGDB relates two games, the closest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kinship {
    /// The same franchise or collection.
    Series,
    /// One is among the similar games of the other.
    Similar,
    /// Most of their genres and themes are the same.
    Kinds,
}

/// A game of the catalogue that is like another one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimilarGame {
    pub game_id: i64,
    pub kinship: Kinship,
}

/// A game not in the catalogue that the user may like, from IGDB.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recommendation {
    pub game: SearchResult,
    /// Catalogue games the user rated well that IGDB says are similar, the best rated first.
    pub because: Vec<i64>,
}

/// Outcome of automatic metadata matching. `game` is `None` when nothing matched safely.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MatchReport {
    pub game: Option<Game>,
}

/// Version of [`Backup`] this build writes. Raise it when a change would make an older
/// server read a backup wrongly; a server refuses backups newer than it knows.
pub const BACKUP_VERSION: u32 = 2;

/// Everything the database holds, as `GET /api/backup` returns it and `POST /api/restore`
/// takes it back. Ids are kept, so the links between games, playthroughs and account games
/// survive a restore.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Backup {
    pub version: u32,
    pub created_at: DateTime<Utc>,
    pub games: Vec<Game>,
    pub finished: Vec<FinishedEntry>,
    /// Their `hidden` flag and their `artwork` are ignored on restore: the two lists below are what
    /// counts.
    pub platform_games: Vec<PlatformGame>,
    pub hidden_platform_games: Vec<HiddenPlatformGame>,
    /// Missing from backups older than it.
    #[serde(default)]
    pub account_artwork: Vec<AccountArtwork>,
    /// Not in backups of version 1, which had no sessions.
    #[serde(default)]
    pub play_sessions: Vec<PlaySession>,
}

impl Backup {
    /// Whether it is of a catalogue with nothing in it, as on the first run of the app.
    pub fn is_empty(&self) -> bool {
        self.games.is_empty()
            && self.finished.is_empty()
            && self.platform_games.is_empty()
            && self.hidden_platform_games.is_empty()
            && self.account_artwork.is_empty()
            && self.play_sessions.is_empty()
    }
}

/// A stretch of time a game ran on the user's computer, as the desktop app measured it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaySession {
    pub id: i64,
    #[serde(flatten)]
    pub data: PlaySessionInput,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaySessionInput {
    pub game_id: i64,
    pub started_at: DateTime<Utc>,
    pub ended_at: DateTime<Utc>,
}

impl PlaySessionInput {
    pub fn minutes(&self) -> i64 {
        (self.ended_at - self.started_at).num_minutes()
    }
}

/// An account game the user hid. It may name a game that is no longer in the account.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HiddenPlatformGame {
    pub platform: Platform,
    pub external_id: String,
    pub hidden_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ErrorBody {
    pub error: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_round_trips_through_its_database_name() {
        for status in GameStatus::ALL {
            assert_eq!(GameStatus::parse(status.as_str()), Some(status));
            let json = serde_json::to_string(&status).unwrap();
            assert_eq!(json, format!("\"{}\"", status.as_str()));
        }
        assert_eq!(GameStatus::parse("finished"), None);
    }

    #[test]
    fn a_release_in_a_period_is_coming_until_the_period_ends() {
        let day = |text: &str| text.parse::<NaiveDate>().unwrap();
        let quarter = Release::within(day("2027-05-20"), DatePrecision::Quarter);
        assert_eq!(quarter.date, Some(day("2027-04-01")));
        assert_eq!(quarter.last_day(), Some(day("2027-06-30")));
        assert!(quarter.is_upcoming(day("2027-06-30")));
        assert!(!quarter.is_upcoming(day("2027-07-01")));

        let year = Release::within(day("2027-12-31"), DatePrecision::Year);
        assert_eq!(year.date, Some(day("2027-01-01")));
        assert_eq!(year.last_day(), Some(day("2027-12-31")));

        let month = Release::within(day("2027-02-14"), DatePrecision::Month);
        assert_eq!(month.last_day(), Some(day("2027-02-28")));

        assert!(Release::on(day("2026-12-13")).is_upcoming(day("2026-12-13")));
        assert!(!Release::on(day("2026-12-12")).is_upcoming(day("2026-12-13")));
        assert!(Release::coming().is_upcoming(day("2030-01-01")));
    }

    #[test]
    fn applying_metadata_keeps_user_fields() {
        let mut input = GameInput {
            title: "My title".into(),
            notes: "note".into(),
            summary: Some("old".into()),
            ..Default::default()
        };
        let result = SearchResult {
            provider: Provider::Steam,
            external_id: "42".into(),
            title: "Provider title".into(),
            alternative_titles: vec![],
            cover_url: Some("cover".into()),
            cover_explicit: true,
            hero_url: None,
            summary: None,
            release_date: None,
            developer: Some("Dev".into()),
            genres: vec![],
            platforms: vec![],
        };
        result.apply_to(&mut input);
        assert_eq!(input.title, "My title");
        assert_eq!(input.notes, "note");
        assert_eq!(input.summary.as_deref(), Some("old"));
        assert_eq!(input.steam_app_id, Some(42));
        assert!(input.cover_explicit);
    }
}
