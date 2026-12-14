//! One file over HTTP, taken up where it stopped.
//!
//! The bytes go to `<name>.part` beside the final file. How long that is says where to resume, so
//! nothing is lost when the app closes or the computer turns off in the middle.

use std::{
    future::Future,
    io,
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use reqwest::{
    Client, Response, StatusCode, Url,
    header::{CONTENT_RANGE, ETAG, HeaderMap, IF_RANGE, LAST_MODIFIED, RANGE},
};
use serde::{Deserialize, Serialize};
use tokio::{
    fs::{self, File, OpenOptions},
    io::{AsyncWriteExt as _, BufWriter},
    sync::watch,
};

use super::disk;
use crate::{api::ApiError, shortcut};

/// Waits between attempts that bring nothing. After the last one, the download has failed.
const RETRIES: [Duration; 5] = [
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(15),
    Duration::from_secs(30),
    Duration::from_secs(60),
];
const BUFFER: usize = 1024 * 1024;

/// How far the file in progress is, read by the screen while the task writes it.
#[derive(Debug, Default)]
pub struct Progress {
    done: AtomicU64,
    /// Zero until it is known.
    total: AtomicU64,
}

impl Progress {
    pub fn new(done: u64, total: Option<u64>) -> Self {
        let progress = Self::default();
        progress.set(done, total);
        progress
    }

    pub fn set(&self, done: u64, total: Option<u64>) {
        self.done.store(done, Ordering::Relaxed);
        self.total.store(total.unwrap_or(0), Ordering::Relaxed);
    }

    pub fn advance(&self, bytes: u64) {
        self.done.fetch_add(bytes, Ordering::Relaxed);
    }

    pub fn done(&self) -> u64 {
        self.done.load(Ordering::Relaxed)
    }

    pub fn total(&self) -> Option<u64> {
        Some(self.total.load(Ordering::Relaxed)).filter(|total| *total > 0)
    }
}

/// Asked to stop by the other end of the channel, which may also be gone.
pub type Stop = watch::Receiver<bool>;

/// What is known of the file from before, to go on with it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Partial {
    pub file_name: Option<String>,
    /// The tag or the date of the file on the server: with another one, it is another file.
    pub validator: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Ended {
    Complete(PathBuf),
    Stopped,
}

/// Messages are shown to the user, hence the Portuguese.
#[derive(Debug, thiserror::Error)]
pub enum TransferError {
    #[error("{0}")]
    Link(ApiError),
    #[error("A loja respondeu {0}.")]
    Status(StatusCode),
    #[error("A conexão com a loja caiu.")]
    Connection,
    #[error("A loja mandou um endereço inválido.")]
    BadAddress,
    #[error("Falta espaço no disco: são mais {}.", crate::format::bytes(*.0))]
    NoSpace(u64),
    #[error("Não foi possível gravar o arquivo: {0}")]
    Disk(#[from] io::Error),
}

impl TransferError {
    /// Whether another attempt may go better without the user doing anything.
    fn is_passing(&self) -> bool {
        match self {
            Self::Link(error) => matches!(
                error,
                ApiError::Offline | ApiError::Upstream(_) | ApiError::Other(_)
            ),
            Self::Status(_) | Self::Connection => true,
            Self::BadAddress | Self::NoSpace(_) | Self::Disk(_) => false,
        }
    }
}

/// Downloads a file into `dir`, asking `link` for its address at every attempt: an address only
/// works for a while. `known` is told what changes about the file as soon as it does.
pub async fn run<F>(
    dir: &Path,
    mut partial: Partial,
    link: impl Fn() -> F,
    progress: &Progress,
    mut stop: Stop,
    known: impl Fn(&Partial),
) -> Result<Ended, TransferError>
where
    F: Future<Output = Result<String, ApiError>>,
{
    let mut failures = 0;
    loop {
        let before = progress.done();
        let Some(address) = unless_stopped(&mut stop, link()).await else {
            return Ok(Ended::Stopped);
        };
        let result = match address {
            Ok(address) => attempt(dir, &mut partial, &address, progress, &mut stop, &known).await,
            Err(error) => Err(TransferError::Link(error)),
        };
        let error = match result {
            Ok(ended) => return Ok(ended),
            Err(error) => error,
        };
        if progress.done() > before {
            failures = 0;
        }
        let Some(wait) = RETRIES
            .get(failures)
            .copied()
            .filter(|_| error.is_passing())
        else {
            return Err(error);
        };
        failures += 1;
        let wait = if cfg!(test) { Duration::ZERO } else { wait };
        let waited = unless_stopped(&mut stop, tokio::time::sleep(wait)).await;
        if waited.is_none() {
            return Ok(Ended::Stopped);
        }
    }
}

/// What `work` gives, or `None` when asked to stop first. Nothing that writes to disk goes through
/// here: dropped in the middle, it could lose bytes or still be writing when the file is resumed.
async fn unless_stopped<T>(stop: &mut Stop, work: impl Future<Output = T>) -> Option<T> {
    let stopped = async {
        if stop.wait_for(|stop| *stop).await.is_err() {
            // Nobody is left to ask, so nobody will.
            std::future::pending::<()>().await;
        }
    };
    tokio::select! {
        biased;
        () = stopped => None,
        done = work => Some(done),
    }
}

/// One request and everything it brings.
async fn attempt(
    dir: &Path,
    partial: &mut Partial,
    address: &str,
    progress: &Progress,
    stop: &mut Stop,
    known: &impl Fn(&Partial),
) -> Result<Ended, TransferError> {
    let url = Url::parse(address).map_err(|_| TransferError::BadAddress)?;
    let name = file_name(&url);
    fs::create_dir_all(dir).await?;
    if partial.file_name.as_ref() != Some(&name) {
        // The store now gives another file for it, such as a newer version.
        // Bytes of it nobody knows the origin of are no use either.
        for stale in partial.file_name.iter().chain([&name]) {
            fs::remove_file(part_path(dir, stale)).await.ok();
        }
        *partial = Partial {
            file_name: Some(name.clone()),
            validator: None,
        };
        known(partial);
    }
    let part = part_path(dir, &name);
    let mut have = length(&part).await;
    let first = request(&url, have, partial.validator.as_deref());
    let Some(first) = unless_stopped(stop, first).await else {
        return Ok(Ended::Stopped);
    };
    let mut response = first?;
    if response.status() == StatusCode::RANGE_NOT_SATISFIABLE {
        if whole_length(response.headers()) == Some(have) && have > 0 {
            // It was complete already: only the last step was missing.
            return finish(dir, &name, &part).await;
        }
        have = 0;
        let Some(again) = unless_stopped(stop, request(&url, 0, None)).await else {
            return Ok(Ended::Stopped);
        };
        response = again?;
    }
    let total = match response.status() {
        StatusCode::PARTIAL_CONTENT => {
            let total = whole_length(response.headers());
            if range_start(response.headers()) != Some(have) {
                // Not what was asked for. The next attempt starts over.
                fs::remove_file(&part).await.ok();
                return Err(TransferError::Connection);
            }
            total
        }
        StatusCode::OK => {
            // The whole file, because there was nothing of it or because it changed.
            have = 0;
            response.content_length()
        }
        status => return Err(TransferError::Status(status)),
    };
    let validator = validator(response.headers());
    if partial.validator != validator {
        partial.validator = validator;
        known(partial);
    }
    if let (Some(total), Some(free)) = (total, disk::free_space(dir)) {
        let missing = total.saturating_sub(have).saturating_sub(free);
        if missing > 0 {
            return Err(TransferError::NoSpace(missing));
        }
    }
    progress.set(have, total);
    let file = OpenOptions::new()
        .create(true)
        .write(true)
        .append(have > 0)
        .truncate(have == 0)
        .open(&part)
        .await?;
    if save(response, file, progress, stop).await? == Saved::Stopped {
        return Ok(Ended::Stopped);
    }
    if total.is_some_and(|total| progress.done() != total) {
        return Err(TransferError::Connection);
    }
    finish(dir, &name, &part).await
}

async fn request(url: &Url, have: u64, validator: Option<&str>) -> Result<Response, TransferError> {
    let mut request = client()?.get(url.clone());
    if have > 0 {
        request = request.header(RANGE, format!("bytes={have}-"));
        if let Some(validator) = validator {
            // Anything else than that very file comes whole again.
            request = request.header(IF_RANGE, validator);
        }
    }
    request.send().await.map_err(|_| TransferError::Connection)
}

async fn save(
    mut response: Response,
    file: File,
    progress: &Progress,
    stop: &mut Stop,
) -> Result<Saved, TransferError> {
    let mut file = BufWriter::with_capacity(BUFFER, file);
    // However it ends, what arrived is written: the next attempt goes on from there.
    let ended = loop {
        match unless_stopped(stop, response.chunk()).await {
            Some(Ok(Some(bytes))) => {
                file.write_all(&bytes).await?;
                progress.advance(bytes.len() as u64);
            }
            Some(Ok(None)) => break Ok(Saved::Whole),
            Some(Err(_)) => break Err(TransferError::Connection),
            None => break Ok(Saved::Stopped),
        }
    };
    file.flush().await?;
    ended
}

#[derive(Debug, PartialEq)]
enum Saved {
    Whole,
    Stopped,
}

async fn finish(dir: &Path, name: &str, part: &Path) -> Result<Ended, TransferError> {
    let path = dir.join(name);
    // Over what a previous download of the same file left.
    fs::rename(part, &path).await?;
    Ok(Ended::Complete(path))
}

/// No limit of time for the whole file, only for silence.
fn client() -> Result<&'static Client, TransferError> {
    static CLIENT: OnceLock<Option<Client>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            Client::builder()
                .connect_timeout(Duration::from_secs(15))
                .read_timeout(Duration::from_secs(45))
                .build()
                .ok()
        })
        .as_ref()
        .ok_or(TransferError::Connection)
}

pub fn part_path(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.part"))
}

/// Bytes already on disk. Nothing there is zero.
async fn length(path: &Path) -> u64 {
    fs::metadata(path).await.map_or(0, |found| found.len())
}

/// The last part of the address, without its signature, as a name Windows takes.
fn file_name(url: &Url) -> String {
    let last = url
        .path_segments()
        .and_then(|mut segments| segments.next_back())
        .unwrap_or_default();
    shortcut::file_name(&decode(last))
}

/// Reads back what an address escapes, such as `%20`.
fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let escaped = (bytes[at] == b'%')
            .then(|| text.get(at + 1..at + 3))
            .flatten()
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        decoded.push(escaped.unwrap_or(bytes[at]));
        at += if escaped.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

/// What tells this file from another at the same address. A weak tag does not promise the same
/// bytes, so it cannot join two parts.
fn validator(headers: &HeaderMap) -> Option<String> {
    let text = |name| headers.get(name).and_then(|value| value.to_str().ok());
    text(ETAG)
        .filter(|tag| !tag.starts_with("W/"))
        .or(text(LAST_MODIFIED))
        .map(str::to_owned)
}

/// 200 in `bytes 100-199/200`, or in `bytes */200`.
fn whole_length(headers: &HeaderMap) -> Option<u64> {
    let range = headers.get(CONTENT_RANGE)?.to_str().ok()?;
    range.rsplit_once('/')?.1.trim().parse().ok()
}

/// 100 in `bytes 100-199/200`.
fn range_start(headers: &HeaderMap) -> Option<u64> {
    let range = headers.get(CONTENT_RANGE)?.to_str().ok()?;
    let range = range.trim().strip_prefix("bytes")?.trim_start();
    range.split_once('-')?.0.parse().ok()
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use wiremock::{
        Mock, MockServer, ResponseTemplate,
        matchers::{header, header_exists, method, path},
    };

    use super::*;

    const BODY: &[u8] = b"the whole game, byte by byte";

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("gamelog-{name}-{}", std::process::id()));
            std::fs::remove_dir_all(&dir).ok();
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).ok();
        }
    }

    fn partial(validator: &str) -> Partial {
        Partial {
            file_name: Some("game.zip".into()),
            validator: Some(validator.into()),
        }
    }

    async fn download(
        server: &MockServer,
        dir: &Path,
        before: Partial,
    ) -> (Result<Ended, TransferError>, u64, Vec<Partial>) {
        let (_keep, stop) = watch::channel(false);
        let progress = Progress::default();
        let known = Mutex::new(Vec::new());
        let address = format!("{}/files/game.zip?sign=1,2", server.uri());
        let ended = run(
            dir,
            before,
            || async { Ok(address.clone()) },
            &progress,
            stop,
            |partial| known.lock().unwrap().push(partial.clone()),
        )
        .await;
        (ended, progress.done(), known.into_inner().unwrap())
    }

    #[tokio::test]
    async fn downloads_a_file_whole() {
        let (server, dir) = (MockServer::start().await, Scratch::new("whole"));
        Mock::given(method("GET"))
            .and(path("/files/game.zip"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("etag", "\"one\"")
                    .set_body_bytes(BODY),
            )
            .mount(&server)
            .await;
        let (ended, done, known) = download(&server, &dir.0, Partial::default()).await;
        let path = dir.0.join("game.zip");
        assert_eq!(ended.unwrap(), Ended::Complete(path.clone()));
        assert_eq!(std::fs::read(path).unwrap(), BODY);
        assert_eq!(done, BODY.len() as u64);
        assert_eq!(known.last(), Some(&partial("\"one\"")));
        assert!(!dir.0.join("game.zip.part").exists());
    }

    #[tokio::test]
    async fn goes_on_from_what_is_on_disk() {
        let (server, dir) = (MockServer::start().await, Scratch::new("resume"));
        std::fs::write(dir.0.join("game.zip.part"), &BODY[..10]).unwrap();
        Mock::given(method("GET"))
            .and(header("range", "bytes=10-"))
            .and(header("if-range", "\"one\""))
            .respond_with(
                ResponseTemplate::new(206)
                    .insert_header("etag", "\"one\"")
                    .insert_header(
                        "content-range",
                        format!("bytes 10-{}/{}", BODY.len() - 1, BODY.len()),
                    )
                    .set_body_bytes(&BODY[10..]),
            )
            .mount(&server)
            .await;
        let (ended, done, _) = download(&server, &dir.0, partial("\"one\"")).await;
        assert!(matches!(ended, Ok(Ended::Complete(_))), "{ended:?}");
        assert_eq!(std::fs::read(dir.0.join("game.zip")).unwrap(), BODY);
        assert_eq!(done, BODY.len() as u64);
    }

    #[tokio::test]
    async fn starts_over_when_the_file_changed() {
        let (server, dir) = (MockServer::start().await, Scratch::new("changed"));
        std::fs::write(dir.0.join("game.zip.part"), b"bytes of the old version").unwrap();
        Mock::given(method("GET"))
            .and(header_exists("if-range"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("etag", "\"two\"")
                    .set_body_bytes(BODY),
            )
            .mount(&server)
            .await;
        let (ended, _, known) = download(&server, &dir.0, partial("\"one\"")).await;
        assert!(matches!(ended, Ok(Ended::Complete(_))), "{ended:?}");
        assert_eq!(std::fs::read(dir.0.join("game.zip")).unwrap(), BODY);
        assert_eq!(known, [partial("\"two\"")]);
    }

    #[tokio::test]
    async fn a_file_complete_on_disk_only_takes_its_name() {
        let (server, dir) = (MockServer::start().await, Scratch::new("complete"));
        std::fs::write(dir.0.join("game.zip.part"), BODY).unwrap();
        Mock::given(method("GET"))
            .respond_with(
                ResponseTemplate::new(416)
                    .insert_header("content-range", format!("bytes */{}", BODY.len())),
            )
            .expect(1)
            .mount(&server)
            .await;
        let (ended, _, _) = download(&server, &dir.0, partial("\"one\"")).await;
        assert!(matches!(ended, Ok(Ended::Complete(_))), "{ended:?}");
        assert_eq!(std::fs::read(dir.0.join("game.zip")).unwrap(), BODY);
    }

    #[tokio::test]
    async fn tries_again_with_a_new_address_and_then_gives_up() {
        let (server, dir) = (MockServer::start().await, Scratch::new("retry"));
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(403))
            .up_to_n_times(2)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(BODY))
            .mount(&server)
            .await;
        let (ended, _, _) = download(&server, &dir.0, Partial::default()).await;
        assert!(matches!(ended, Ok(Ended::Complete(_))), "{ended:?}");

        server.reset().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(500))
            .expect(RETRIES.len() as u64 + 1)
            .mount(&server)
            .await;
        let (ended, _, _) = download(&server, &dir.0, Partial::default()).await;
        assert!(matches!(ended, Err(TransferError::Status(_))), "{ended:?}");
    }

    #[tokio::test]
    async fn stops_when_asked() {
        let (server, dir) = (MockServer::start().await, Scratch::new("stop"));
        Mock::given(method("GET"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_bytes(BODY)
                    .set_delay(Duration::from_secs(30)),
            )
            .mount(&server)
            .await;
        let (sender, stop) = watch::channel(false);
        let address = format!("{}/game.zip", server.uri());
        let progress = Progress::default();
        let download = run(
            &dir.0,
            Partial::default(),
            || async { Ok(address.clone()) },
            &progress,
            stop,
            |_| {},
        );
        let (ended, ()) = tokio::join!(download, async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            sender.send(true).unwrap();
        });
        assert_eq!(ended.unwrap(), Ended::Stopped);
    }

    #[test]
    fn names_the_file_after_the_address() {
        let name = |address: &str| file_name(&Url::parse(address).unwrap());
        assert_eq!(
            name("https://files.example/a/Yumi%20no%20Uta.zip?e=1,2"),
            "Yumi no Uta.zip"
        );
        assert_eq!(name("https://files.example/..%5Cevil.exe"), ".. evil.exe");
        assert_eq!(name("https://files.example/"), "Jogo");
    }
}
