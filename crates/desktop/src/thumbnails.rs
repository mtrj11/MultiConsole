use eframe::egui::{self, ColorImage, TextureHandle};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{Cursor, Read},
    path::{Path, PathBuf},
    sync::mpsc,
};

const MAX_BYTES: u64 = 16 * 1024 * 1024;
// 512 * 256 * 256 * 4 = 128 MiB maximum texture pixels.
const CACHE_SIZE: usize = 512;

struct Request {
    id: String,
    revision: u64,
    home: PathBuf,
    game_path: PathBuf,
    chosen: Option<PathBuf>,
    ctx: egui::Context,
}
struct Loaded {
    id: String,
    revision: u64,
    manual: bool,
    result: Result<Option<ColorImage>, String>,
}
struct Cached {
    revision: u64,
    touched: u64,
    texture: Option<TextureHandle>,
}
pub struct Thumbnails {
    sender: mpsc::SyncSender<Request>,
    receiver: mpsc::Receiver<Loaded>,
    cache: HashMap<String, Cached>,
    clock: u64,
    visible: HashSet<String>,
}

impl Default for Thumbnails {
    fn default() -> Self {
        let (sender, requests) = mpsc::sync_channel::<Request>(32);
        let (results, receiver) = mpsc::sync_channel(32);
        std::thread::spawn(move || {
            let mut scanner: Option<(PathBuf, frontend_core::ThumbnailScanCache)> = None;
            while let Ok(request) = requests.recv() {
                let manual = request.chosen.is_some();
                if scanner
                    .as_ref()
                    .is_none_or(|(home, _)| home != &request.home)
                {
                    scanner = Some((
                        request.home.clone(),
                        frontend_core::ThumbnailScanCache::new(&request.home),
                    ));
                }
                let result = load(&request, &mut scanner.as_mut().unwrap().1);
                if results
                    .send(Loaded {
                        id: request.id,
                        revision: request.revision,
                        manual,
                        result,
                    })
                    .is_err()
                {
                    break;
                }
                request.ctx.request_repaint();
            }
        });
        Self {
            sender,
            receiver,
            cache: HashMap::new(),
            clock: 0,
            visible: HashSet::new(),
        }
    }
}
impl Thumbnails {
    pub fn visible_games(&mut self, ids: impl Iterator<Item = String>) {
        self.visible = ids.collect();
    }
    pub fn poll(&mut self, ctx: &egui::Context) -> Option<Result<(), String>> {
        let mut notice = None;
        while let Ok(loaded) = self.receiver.try_recv() {
            if loaded.manual {
                notice = Some(loaded.result.as_ref().map(|_| ()).map_err(Clone::clone));
            } else if let Err(error) = &loaded.result {
                if error.starts_with("Thumbnail blocked:") {
                    notice = Some(Err(error.clone()));
                }
            }
            if let Some(entry) = self
                .cache
                .get_mut(&loaded.id)
                .filter(|e| e.revision == loaded.revision)
            {
                if let Ok(image) = loaded.result {
                    entry.texture = image.map(|image| {
                        ctx.load_texture(
                            format!("cover-{}-{}", loaded.id, loaded.revision),
                            image,
                            egui::TextureOptions::LINEAR,
                        )
                    });
                }
            }
        }
        notice
    }
    pub fn get(
        &mut self,
        id: &str,
        game_path: &Path,
        home: &Path,
        ctx: &egui::Context,
    ) -> Option<TextureHandle> {
        self.clock += 1;
        if let Some(entry) = self.cache.get_mut(id) {
            entry.touched = self.clock;
            return entry.texture.clone();
        }
        let _ = self.request(id, game_path, home, None, ctx);
        None
    }
    pub fn choose(
        &mut self,
        id: &str,
        game_path: &Path,
        home: &Path,
        chosen: PathBuf,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        self.request(id, game_path, home, Some(chosen), ctx)
    }
    pub fn refresh(&mut self) {
        self.cache.clear();
    }
    fn request(
        &mut self,
        id: &str,
        game_path: &Path,
        home: &Path,
        chosen: Option<PathBuf>,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        self.clock += 1;
        let revision = self.clock;
        if self.cache.len() >= CACHE_SIZE && !self.cache.contains_key(id) {
            let oldest = self
                .cache
                .iter()
                .filter(|(id, _)| !self.visible.contains(*id))
                .min_by_key(|(_, entry)| entry.touched)
                .map(|(id, _)| id.clone());
            if let Some(oldest) = oldest {
                self.cache.remove(&oldest);
            } else {
                return Err("All thumbnail slots are currently visible. Scroll or refresh to load another thumbnail.".into());
            }
        }
        self.sender
            .try_send(Request {
                id: id.into(),
                revision,
                home: home.into(),
                game_path: game_path.into(),
                chosen,
                ctx: ctx.clone(),
            })
            .map_err(|_| "Thumbnail loading is busy. Please try again shortly.".to_owned())?;
        let texture = self.cache.remove(id).and_then(|entry| entry.texture);
        self.cache.insert(
            id.into(),
            Cached {
                revision,
                touched: revision,
                texture,
            },
        );
        Ok(())
    }
}

fn decode(
    path: &Path,
    scan: &mut impl FnMut(&[u8]) -> Result<(), String>,
) -> Result<image::RgbaImage, String> {
    let file = fs::File::open(path).map_err(|e| format!("Cannot read thumbnail: {e}"))?;
    if file.metadata().map_err(|e| e.to_string())?.len() > MAX_BYTES {
        return Err("Choose a PNG or JPEG smaller than 16 MiB.".into());
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("Thumbnail exceeds 16 MiB.".into());
    }
    scan(&bytes).map_err(|e| format!("Thumbnail blocked: {e}"))?;
    decode_bytes(bytes)
}
pub(crate) fn decode_bytes(bytes: Vec<u8>) -> Result<image::RgbaImage, String> {
    if bytes.len() as u64 > MAX_BYTES {
        return Err("Thumbnail exceeds 16 MiB.".into());
    }
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    if !matches!(
        reader.format(),
        Some(image::ImageFormat::Png | image::ImageFormat::Jpeg)
    ) {
        return Err("Choose a PNG or JPEG image.".into());
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let image = reader
        .decode()
        .map_err(|e| format!("Cannot decode thumbnail: {e}"))?;
    Ok(image.thumbnail(256, 256).to_rgba8())
}
fn load(
    request: &Request,
    scanner: &mut frontend_core::ThumbnailScanCache,
) -> Result<Option<ColorImage>, String> {
    load_with_scan(request, &mut |bytes| {
        scanner.scan(bytes, &Default::default())
    })
}
fn load_with_scan(
    request: &Request,
    scan: &mut impl FnMut(&[u8]) -> Result<(), String>,
) -> Result<Option<ColorImage>, String> {
    let managed = request
        .home
        .join("thumbnails")
        .join(format!("{}.png", request.id));
    let pixels = if let Some(path) = &request.chosen {
        let pixels = decode(path, scan)?;
        let folder = managed.parent().unwrap();
        fs::create_dir_all(folder).map_err(|e| format!("Cannot save thumbnail: {e}"))?;
        let mut temp = tempfile::NamedTempFile::new_in(folder).map_err(|e| e.to_string())?;
        pixels
            .write_to(&mut temp, image::ImageFormat::Png)
            .map_err(|e| format!("Cannot save thumbnail: {e}"))?;
        temp.as_file().sync_all().map_err(|e| e.to_string())?;
        temp.persist(&managed)
            .map_err(|e| format!("Cannot replace thumbnail: {e}"))?;
        pixels
    } else {
        // User-selected managed art takes priority over sidecars. Never alter originals.
        let candidates = std::iter::once(managed)
            .chain(["png", "jpg", "jpeg"].map(|ext| request.game_path.with_extension(ext)))
            .chain(std::iter::once(
                request
                    .home
                    .join("thumbnails/downloaded")
                    .join(format!("{}.png", request.id)),
            ));
        let mut found = None;
        for path in candidates {
            match decode(&path, scan) {
                Ok(image) => {
                    found = Some(image);
                    break;
                }
                Err(error) if error.starts_with("Thumbnail blocked:") => return Err(error),
                Err(_) => {}
            }
        }
        let Some(image) = found else {
            return Ok(None);
        };
        image
    };
    Ok(Some(ColorImage::from_rgba_unmultiplied(
        [pixels.width() as usize, pixels.height() as usize],
        pixels.as_raw(),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    // Deterministic image tests inject an approving scanner. Production always
    // invokes Defender; the explicit denial test verifies fail-closed ordering.
    fn load(request: &Request) -> Result<Option<ColorImage>, String> {
        load_with_scan(request, &mut |_| Ok(()))
    }
    #[test]
    fn scan_denial_hides_local_images_before_decode_and_keeps_files() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("game.png");
        fs::write(&path, b"untrusted image").unwrap();
        let request = Request {
            id: "abc".into(),
            revision: 1,
            home: home.path().into(),
            game_path: home.path().join("game.z64"),
            chosen: None,
            ctx: egui::Context::default(),
        };
        let mut scanned = false;
        let result = load_with_scan(&request, &mut |bytes| {
            assert_eq!(bytes, b"untrusted image");
            scanned = true;
            Err("scan denied".into())
        });
        assert!(scanned);
        assert!(result.unwrap_err().contains("scan denied"));
        assert_eq!(fs::read(path).unwrap(), b"untrusted image");
    }
    #[test]
    fn large_visible_grid_does_not_requeue_thumbnails_each_frame() {
        let (sender, requests) = mpsc::sync_channel(1024);
        let (_results, receiver) = mpsc::channel();
        let mut cache = Thumbnails {
            sender,
            receiver,
            cache: HashMap::new(),
            clock: 0,
            visible: HashSet::new(),
        };
        let ctx = egui::Context::default();
        cache.visible_games((0..200).map(|i| i.to_string()));
        for _ in 0..3 {
            for i in 0..200 {
                cache.get(
                    &i.to_string(),
                    Path::new("game.z64"),
                    Path::new("home"),
                    &ctx,
                );
            }
        }
        assert_eq!(requests.try_iter().count(), 200);
        for i in 200..600 {
            cache.get(
                &i.to_string(),
                Path::new("game.z64"),
                Path::new("home"),
                &ctx,
            );
        }
        assert!(cache.cache.len() <= CACHE_SIZE);
        assert!((0..200).all(|i| cache.cache.contains_key(&i.to_string())));
    }
    #[test]
    fn invalid_replacement_preserves_existing_thumbnail() {
        let home = tempfile::tempdir().unwrap();
        let source = home.path().join("valid.png");
        image::RgbaImage::from_pixel(800, 400, image::Rgba([50, 120, 180, 255]))
            .save(&source)
            .unwrap();
        let mut request = Request {
            id: "abc".into(),
            revision: 1,
            home: home.path().into(),
            game_path: home.path().join("game.z64"),
            chosen: Some(source),
            ctx: egui::Context::default(),
        };
        assert_eq!(load(&request).unwrap().unwrap().size, [256, 128]);
        let managed = home.path().join("thumbnails/abc.png");
        let before = fs::read(&managed).unwrap();
        let corrupt = home.path().join("broken.jpg");
        fs::write(&corrupt, b"invalid").unwrap();
        request.chosen = Some(corrupt);
        assert!(load(&request).is_err());
        assert_eq!(fs::read(managed).unwrap(), before);
    }
    #[test]
    fn missing_and_oversized_images_fall_back_without_changing_game() {
        let home = tempfile::tempdir().unwrap();
        let game = home.path().join("game.z64");
        fs::write(&game, b"rom").unwrap();
        let request = Request {
            id: "abc".into(),
            revision: 1,
            home: home.path().into(),
            game_path: game.clone(),
            chosen: None,
            ctx: egui::Context::default(),
        };
        assert!(load(&request).unwrap().is_none());
        let file = fs::File::create(game.with_extension("png")).unwrap();
        file.set_len(MAX_BYTES + 1).unwrap();
        assert!(load(&request).unwrap().is_none());
        assert_eq!(fs::read(game).unwrap(), b"rom");
    }
}
