//! Background artwork jobs. Downloaded covers are separate from manual images.
use crate::artwork_source::{Candidate, Downloader, Lookup};
use eframe::egui;
use frontend_core::Game;
use std::{
    collections::VecDeque,
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
};

#[derive(Clone)]
struct Job {
    home: PathBuf,
    games: Vec<Game>,
    chosen: Option<Candidate>,
    replace_downloaded: bool,
}
#[derive(Clone, Debug)]
pub enum Outcome {
    Downloaded,
    Kept,
    Review(Vec<Candidate>),
    Missing(String),
    Failed(String),
    Cancelled,
}
#[derive(Clone)]
struct Report {
    game: Game,
    outcome: Outcome,
    replace_downloaded: bool,
}
enum Event {
    Progress(String),
    Finished(Report),
    Done,
}
#[derive(Default)]
pub struct Artwork {
    receiver: Option<mpsc::Receiver<Event>>,
    pending: VecDeque<Job>,
    cancel: Arc<AtomicBool>,
    scan_control: frontend_core::ImportControl,
    reports: Vec<Report>,
    progress: String,
    show_report: bool,
    worker_error: Option<String>,
}
impl Drop for Artwork {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.scan_control.cancel();
    }
}
impl Artwork {
    pub fn busy(&self) -> bool {
        self.receiver.is_some() || !self.pending.is_empty()
    }
    pub fn enqueue(&mut self, home: &Path, games: Vec<Game>, ctx: &egui::Context) {
        if games.is_empty() {
            return;
        }
        if !self.busy() {
            self.reports.clear();
            self.worker_error = None;
        }
        // One job per imported/bulk group. Never block the UI waiting for HTTP.
        self.pending.push_back(Job {
            home: home.into(),
            games,
            chosen: None,
            replace_downloaded: false,
        });
        self.start_next(ctx);
    }
    pub fn redownload(&mut self, home: &Path, game: Game, ctx: &egui::Context) {
        if !self.busy() {
            self.worker_error = None;
        }
        self.pending.push_back(Job {
            home: home.into(),
            games: vec![game],
            chosen: None,
            replace_downloaded: true,
        });
        self.start_next(ctx);
    }
    fn start_next(&mut self, ctx: &egui::Context) {
        if self.receiver.is_some() {
            return;
        }
        let Some(job) = self.pending.pop_front() else {
            return;
        };
        let (send, receiver) = mpsc::sync_channel(32);
        self.receiver = Some(receiver);
        self.cancel = Arc::new(AtomicBool::new(false));
        self.scan_control = frontend_core::ImportControl::default();
        let scan_control = self.scan_control.clone();
        let cancel = Arc::clone(&self.cancel);
        let ctx = ctx.clone();
        self.progress = "Looking for cover art…".into();
        std::thread::spawn(move || {
            let mut downloader = Downloader::new();
            let total = job.games.len();
            for (index, game) in job.games.into_iter().enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                if send
                    .send(Event::Progress(format!(
                        "Artwork {}/{} · {}",
                        index + 1,
                        total,
                        game.title
                    )))
                    .is_err()
                {
                    return;
                }
                ctx.request_repaint();
                let outcome = if has_art(&job.home, &game, !job.replace_downloaded) {
                    Outcome::Kept
                } else {
                    match downloader.as_mut() {
                        Ok(downloader) => fetch(
                            downloader,
                            &job.home,
                            &game,
                            job.chosen.as_ref(),
                            job.replace_downloaded,
                            &cancel,
                            &scan_control,
                        ),
                        Err(error) => Outcome::Failed(error.clone()),
                    }
                };
                if send
                    .send(Event::Finished(Report {
                        game,
                        outcome,
                        replace_downloaded: job.replace_downloaded,
                    }))
                    .is_err()
                {
                    return;
                }
                ctx.request_repaint();
            }
            let _ = send.send(Event::Done);
            ctx.request_repaint();
        });
    }
    pub fn poll(&mut self, ctx: &egui::Context) -> bool {
        let mut changed = false;
        let mut done = false;
        if let Some(receiver) = &self.receiver {
            loop {
                match receiver.try_recv() {
                    Ok(Event::Progress(text)) => self.progress = text,
                    Ok(Event::Finished(report)) => {
                        changed |= matches!(report.outcome, Outcome::Downloaded);
                        if let Some(old) = self
                            .reports
                            .iter_mut()
                            .find(|r| r.game.id == report.game.id)
                        {
                            *old = report;
                        } else {
                            self.reports.push(report);
                        }
                    }
                    Ok(Event::Done) => {
                        done = true;
                        break;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.worker_error = Some("Artwork download stopped unexpectedly. Completed covers were kept; retry the remaining downloads.".into());
                        self.pending.clear();
                        done = true;
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                }
            }
        }
        if done {
            self.receiver = None;
            self.start_next(ctx);
        }
        changed
    }
    pub fn status(&mut self, ui: &mut egui::Ui) {
        if let Some(error) = &self.worker_error {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
        }
        if self.busy() {
            ui.horizontal_wrapped(|ui| {
                ui.spinner();
                ui.label(&self.progress);
                if ui
                    .add_enabled(
                        !self.cancel.load(Ordering::Relaxed),
                        egui::Button::new("Cancel artwork"),
                    )
                    .clicked()
                {
                    self.cancel.store(true, Ordering::Relaxed);
                    self.scan_control.cancel();
                    self.pending.clear();
                    self.progress = "Cancelling downloads…".into();
                }
            });
        } else if self.reports.is_empty() && self.cancel.load(Ordering::Relaxed) {
            ui.label("Cover downloads cancelled.");
        } else if !self.reports.is_empty() {
            let downloaded = self
                .reports
                .iter()
                .filter(|r| matches!(r.outcome, Outcome::Downloaded))
                .count();
            let kept = self
                .reports
                .iter()
                .filter(|r| matches!(r.outcome, Outcome::Kept))
                .count();
            let remaining = self.reports.len() - downloaded - kept;
            ui.label(format!(
                "Covers: {downloaded} downloaded · {kept} unchanged · {remaining} to review{}",
                if self.cancel.load(Ordering::Relaxed) {
                    " · Cancelled"
                } else {
                    ""
                }
            ));
        }
        if !self.reports.is_empty() && ui.small_button("Cover results").clicked() {
            self.show_report = true;
        }
    }
    pub fn window(&mut self, ctx: &egui::Context, home: &Path, games: &[Game]) {
        if !self.show_report {
            return;
        }
        let mut open = true;
        let busy = self.busy();
        let mut selection = None;
        egui::Window::new("Cover results")
            .open(&mut open)
            .default_width(620.0)
            .show(ctx, |ui| {
                if let Some(error) = &self.worker_error {
                    ui.colored_label(egui::Color32::LIGHT_RED, error);
                }
                ui.label("Check the title and region before choosing a cover.");
                ui.horizontal(|ui| {
                    ui.hyperlink_to("GameTDB", "https://www.gametdb.com");
                    ui.hyperlink_to(
                        "Libretro artwork",
                        "https://github.com/libretro-thumbnails/libretro-thumbnails",
                    );
                });
                egui::ScrollArea::vertical()
                    .max_height(440.0)
                    .show(ui, |ui| {
                        for report in &self.reports {
                            ui.push_id(&report.game.id, |ui| {
                                ui.separator();
                                ui.strong(&report.game.title);
                                match &report.outcome {
                                    Outcome::Downloaded => {
                                        ui.label("Cover downloaded · Defender scan passed.");
                                    }
                                    Outcome::Kept => {
                                        ui.label("Existing cover kept.");
                                    }
                                    Outcome::Cancelled => {
                                        ui.label("Cancelled before saving.");
                                    }
                                    Outcome::Missing(reason) | Outcome::Failed(reason) => {
                                        ui.label(reason);
                                    }
                                    Outcome::Review(choices) => {
                                        ui.label("Choose the matching release:");
                                        for candidate in choices {
                                            ui.horizontal_wrapped(|ui| {
                                                if ui
                                                    .add_enabled(
                                                        !busy,
                                                        egui::Button::new("Use this cover"),
                                                    )
                                                    .clicked()
                                                {
                                                    selection = Some((
                                                        report.game.id.clone(),
                                                        candidate.clone(),
                                                        report.replace_downloaded,
                                                    ));
                                                }
                                                if let Ok(url) = candidate.url() {
                                                    ui.hyperlink_to(&candidate.title, url.as_str());
                                                }
                                            });
                                        }
                                    }
                                }
                            });
                        }
                    });
                ui.small("Choose a local image from the game’s details to replace its cover.");
            });
        self.show_report = open;
        if let Some((id, choice, replace_downloaded)) = selection {
            if let Some(game) = games.iter().find(|g| g.id == id) {
                self.pending.push_back(Job {
                    home: home.into(),
                    games: vec![game.clone()],
                    chosen: Some(choice),
                    replace_downloaded,
                });
                self.start_next(ctx);
            }
        }
    }
}

fn valid_game(game: &Game) -> bool {
    game.id == frontend_core::path_id(&game.system, &game.path)
}
fn downloaded_path(home: &Path, game: &Game) -> PathBuf {
    home.join("thumbnails/downloaded")
        .join(format!("{}.png", game.id))
}
pub fn has_downloaded_cover(home: &Path, game: &Game) -> bool {
    valid_game(game) && downloaded_path(home, game).is_file()
}
fn has_art(home: &Path, game: &Game, include_downloaded: bool) -> bool {
    if !valid_game(game) {
        return false;
    }
    home.join("thumbnails")
        .join(format!("{}.png", game.id))
        .exists()
        || (include_downloaded && downloaded_path(home, game).exists())
        || ["png", "jpg", "jpeg"]
            .iter()
            .any(|ext| game.path.with_extension(ext).exists())
}
fn fetch(
    downloader: &mut Downloader,
    home: &Path,
    game: &Game,
    chosen: Option<&Candidate>,
    replace_downloaded: bool,
    cancel: &AtomicBool,
    scan_control: &frontend_core::ImportControl,
) -> Outcome {
    if !valid_game(game) {
        return Outcome::Failed("Invalid game identity; reimport this game.".into());
    }
    let cancelled = || cancel.load(Ordering::Relaxed);
    let lookup = downloader.lookup(home, game, chosen, &cancelled);
    if cancelled() {
        return Outcome::Cancelled;
    }
    match lookup {
        Ok(Lookup::Image { bytes, source }) => {
            match save_download(
                home,
                game,
                bytes,
                &source,
                cancel,
                replace_downloaded,
                |bytes| frontend_core::scan_thumbnail_bytes(home, bytes, scan_control),
            ) {
                Ok(outcome) => outcome,
                Err(error) => Outcome::Failed(error),
            }
        }
        Ok(Lookup::Choices(choices)) => Outcome::Review(choices),
        Ok(Lookup::Missing(reason)) => Outcome::Missing(reason),
        Err(error) => Outcome::Failed(error),
    }
}
fn save_download(
    home: &Path,
    game: &Game,
    bytes: Vec<u8>,
    source: &str,
    cancel: &AtomicBool,
    replace_downloaded: bool,
    scan: impl FnOnce(&[u8]) -> Result<(), String>,
) -> Result<Outcome, String> {
    if !valid_game(game) {
        return Err("Invalid game identity.".into());
    }
    if cancel.load(Ordering::Relaxed) {
        return Ok(Outcome::Cancelled);
    }
    scan(&bytes)?;
    if cancel.load(Ordering::Relaxed) {
        return Ok(Outcome::Cancelled);
    }
    let pixels = crate::thumbnails::decode_bytes(bytes)?;
    if has_art(home, game, !replace_downloaded) {
        return Ok(Outcome::Kept);
    }
    let folder = home.join("thumbnails/downloaded");
    for path in [home.join("thumbnails"), folder.clone()] {
        if let Ok(meta) = fs::symlink_metadata(&path) {
            if meta.file_type().is_symlink() || !meta.is_dir() {
                return Err("Artwork folder is not a normal directory.".into());
            }
        } else {
            fs::create_dir(&path).map_err(|e| e.to_string())?;
        }
    }
    let mut temp = tempfile::NamedTempFile::new_in(&folder).map_err(|e| e.to_string())?;
    pixels
        .write_to(&mut temp, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    temp.as_file().sync_all().map_err(|e| e.to_string())?;
    if cancel.load(Ordering::Relaxed) {
        return Ok(Outcome::Cancelled);
    }
    if has_art(home, game, !replace_downloaded) {
        return Ok(Outcome::Kept);
    }
    let destination = downloaded_path(home, game);
    let saved = if replace_downloaded {
        temp.persist(destination)
    } else {
        temp.persist_noclobber(destination)
    };
    match saved {
        Ok(_) => {}
        Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => return Ok(Outcome::Kept),
        Err(e) => return Err(format!("Could not save cover: {e}")),
    }
    // Provenance is useful when moving this portable library to another PC.
    let _ = frontend_core::save_json(
        &folder.join(format!("{}.json", game.id)),
        &serde_json::json!({"source":source,"downloaded_at":frontend_core::now_seconds()}),
    );
    Ok(Outcome::Downloaded)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "Downloads public covers and scans them with installed Defender. Set MULTICONSOLE_ARTWORK_TEST_LIBRARY."]
    fn real_cover_downloads_pass_defender_before_installing() {
        let library: frontend_core::Library = frontend_core::load_json(Path::new(
            &std::env::var("MULTICONSOLE_ARTWORK_TEST_LIBRARY").expect("test library"),
        ))
        .unwrap();
        let home = tempfile::Builder::new()
            .prefix("artwork-live-")
            .tempdir()
            .unwrap();
        let mut downloader = Downloader::new().unwrap();
        for title in [
            "BattleTanx (USA)",
            "Legend of Zelda, The - The Wind Waker (USA).nkit",
            "Wii Sports (USA) (Rev 1).nkit",
        ] {
            let game = library
                .games
                .iter()
                .find(|g| g.title == title)
                .expect("test game");
            let outcome = fetch(
                &mut downloader,
                home.path(),
                game,
                None,
                false,
                &AtomicBool::new(false),
                &Default::default(),
            );
            println!("{}: {:?}", game.title, outcome);
            assert!(matches!(outcome, Outcome::Downloaded), "{outcome:?}");
            assert!(downloaded_path(home.path(), game).is_file());
        }
        let log_count = fs::read_dir(home.path().join("artwork-scan-logs"))
            .unwrap()
            .count();
        assert_eq!(log_count, 3);
        println!(
            "Saved scanned test covers and logs to {}",
            home.keep().display()
        );
    }
    fn save_download(
        home: &Path,
        game: &Game,
        bytes: Vec<u8>,
        source: &str,
        cancel: &AtomicBool,
    ) -> Result<Outcome, String> {
        super::save_download(home, game, bytes, source, cancel, false, |_| Ok(()))
    }
    #[test]
    fn rejected_scan_never_decodes_or_installs_the_download() {
        let dir = tempfile::tempdir().unwrap();
        let game = fixture(dir.path());
        let result = super::save_download(
            dir.path(),
            &game,
            b"untrusted".to_vec(),
            "source",
            &AtomicBool::new(false),
            false,
            |bytes| {
                assert_eq!(bytes, b"untrusted");
                Err("Defender rejected".into())
            },
        );
        assert_eq!(result.unwrap_err(), "Defender rejected");
        assert!(!downloaded_path(dir.path(), &game).exists());
    }
    fn fixture(home: &Path) -> Game {
        let path = home.join("example.z64");
        Game {
            id: frontend_core::path_id("n64", &path),
            title: "Example".into(),
            system: "n64".into(),
            profile_id: "n64".into(),
            path,
            favorite: false,
            added_at: 0,
            last_played: None,
        }
    }
    #[test]
    fn interrupted_worker_retains_partial_results_and_reports_failure() {
        let dir = tempfile::tempdir().unwrap();
        let (send, receiver) = mpsc::sync_channel(4);
        send.send(Event::Finished(Report {
            game: fixture(dir.path()),
            outcome: Outcome::Downloaded,
            replace_downloaded: false,
        }))
        .unwrap();
        drop(send); // No completion event: worker exited unexpectedly.
        let mut artwork = Artwork::default();
        artwork.receiver = Some(receiver);
        assert!(artwork.poll(&egui::Context::default()));
        assert!(!artwork.busy());
        assert!(artwork
            .worker_error
            .as_ref()
            .unwrap()
            .contains("unexpectedly"));
        assert_eq!(artwork.reports.len(), 1);
    }
    #[test]
    fn redownload_preserves_old_cover_on_scan_failure_or_cancellation() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let game = fixture(home);
        fs::create_dir_all(home.join("thumbnails/downloaded")).unwrap();
        let destination = downloaded_path(home, &game);
        fs::write(&destination, b"damaged old cover").unwrap();
        let cancel = AtomicBool::new(false);
        assert!(
            super::save_download(home, &game, png(), "source", &cancel, true, |_| Err(
                "scan failed".into()
            ))
            .is_err()
        );
        assert_eq!(fs::read(&destination).unwrap(), b"damaged old cover");
        let result = super::save_download(home, &game, png(), "source", &cancel, true, |_| {
            cancel.store(true, Ordering::Relaxed);
            Ok(())
        })
        .unwrap();
        assert!(matches!(result, Outcome::Cancelled));
        assert_eq!(fs::read(&destination).unwrap(), b"damaged old cover");
        cancel.store(false, Ordering::Relaxed);
        assert!(matches!(
            super::save_download(home, &game, png(), "source", &cancel, true, |_| Ok(())).unwrap(),
            Outcome::Downloaded
        ));
        assert_ne!(fs::read(&destination).unwrap(), b"damaged old cover");
        fs::write(game.path.with_extension("png"), b"custom image").unwrap();
        let before = fs::read(&destination).unwrap();
        assert!(matches!(
            super::save_download(home, &game, png(), "source", &cancel, true, |_| Ok(())).unwrap(),
            Outcome::Kept
        ));
        assert_eq!(fs::read(&destination).unwrap(), before);
        assert_eq!(
            fs::read(game.path.with_extension("png")).unwrap(),
            b"custom image"
        );
    }
    fn png() -> Vec<u8> {
        let mut output = std::io::Cursor::new(Vec::new());
        image::RgbaImage::new(32, 32)
            .write_to(&mut output, image::ImageFormat::Png)
            .unwrap();
        output.into_inner()
    }
    #[test]
    fn cancel_invalid_images_and_manual_art_are_never_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let game = fixture(home);
        let cancel = AtomicBool::new(true);
        assert!(matches!(
            save_download(home, &game, png(), "source", &cancel).unwrap(),
            Outcome::Cancelled
        ));
        assert!(!downloaded_path(home, &game).exists());
        cancel.store(false, Ordering::Relaxed);
        assert!(save_download(home, &game, b"not an image".to_vec(), "source", &cancel).is_err());
        fs::write(game.path.with_extension("png"), b"user art").unwrap();
        assert!(matches!(
            save_download(home, &game, png(), "source", &cancel).unwrap(),
            Outcome::Kept
        ));
        assert!(!downloaded_path(home, &game).exists());
        assert_eq!(
            fs::read(game.path.with_extension("png")).unwrap(),
            b"user art"
        );
    }
    #[test]
    fn downloads_are_separate_from_manual_images_and_published_once() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let game = fixture(home);
        let cancel = AtomicBool::new(false);
        assert!(matches!(
            save_download(home, &game, png(), "https://example.test/credit", &cancel).unwrap(),
            Outcome::Downloaded
        ));
        let before = fs::read(downloaded_path(home, &game)).unwrap();
        assert!(matches!(
            save_download(home, &game, png(), "other", &cancel).unwrap(),
            Outcome::Kept
        ));
        assert_eq!(fs::read(downloaded_path(home, &game)).unwrap(), before);
        assert!(!home
            .join("thumbnails")
            .join(format!("{}.png", game.id))
            .exists());
    }
}
