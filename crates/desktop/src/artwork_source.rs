//! Public artwork lookup. Only fixed HTTPS providers; never upload game data.
use frontend_core::Game;
use reqwest::{blocking::Client, Url};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Read,
    path::Path,
    time::Duration,
};

type Result<T> = std::result::Result<T, String>;
const INDEX_LIMIT: u64 = 16 * 1024 * 1024;
const IMAGE_LIMIT: u64 = 8 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Candidate {
    pub title: String,
    pub system: String,
    pub filename: String,
}
impl Candidate {
    pub fn url(&self) -> Result<Url> {
        let repo = repository(&self.system).ok_or("No artwork catalog for this console yet.")?;
        if !valid_filename(&self.filename) {
            return Err("Invalid artwork filename.".into());
        }
        let mut url = Url::parse("https://raw.githubusercontent.com/").unwrap();
        url.path_segments_mut().unwrap().extend([
            "libretro-thumbnails",
            repo,
            "master",
            "Named_Boxarts",
            &self.filename,
        ]);
        Ok(url)
    }
}
pub enum Lookup {
    Image { bytes: Vec<u8>, source: String },
    Choices(Vec<Candidate>),
    Missing(String),
}
#[derive(Deserialize)]
struct Tree {
    tree: Vec<Entry>,
    #[serde(default)]
    truncated: bool,
}
#[derive(Deserialize)]
struct Entry {
    path: String,
    #[serde(rename = "type")]
    kind: String,
}
#[derive(Serialize, Deserialize)]
struct Index {
    fetched: u64,
    files: Vec<String>,
}

pub struct Downloader {
    client: Client,
    indices: HashMap<String, Result<Vec<String>>>,
}
impl Downloader {
    pub fn new() -> Result<Self> {
        Ok(Self {
            client: Client::builder()
                .user_agent("MultiConsole-Artwork/0.1")
                .connect_timeout(Duration::from_secs(4))
                .timeout(Duration::from_secs(12))
                .redirect(reqwest::redirect::Policy::none())
                .https_only(true)
                .build()
                .map_err(|e| e.to_string())?,
            indices: HashMap::new(),
        })
    }
    fn get(&self, url: Url, limit: u64) -> Result<Option<Vec<u8>>> {
        validate_url(&url)?;
        let response = self.client.get(url).send().map_err(|_| {
            "Artwork service could not be reached. Check your connection and retry.".to_string()
        })?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if matches!(response.status().as_u16(), 403 | 429) {
            return Err(
                "Artwork service rate limit or access restriction. Please try again later.".into(),
            );
        }
        if !response.status().is_success() {
            return Err(format!(
                "Artwork service returned HTTP {}. Try again later.",
                response.status().as_u16()
            ));
        }
        if response.content_length().is_some_and(|n| n > limit) {
            return Err("Artwork response exceeds the size limit.".into());
        }
        let mut bytes = Vec::new();
        response
            .take(limit + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 > limit {
            return Err("Artwork response exceeds the size limit.".into());
        }
        Ok(Some(bytes))
    }
    fn index(&mut self, home: &Path, system: &str) -> Result<Vec<String>> {
        let repo = repository(system).ok_or("No artwork catalog for this console yet.")?;
        if let Some(result) = self.indices.get(repo) {
            return result.clone();
        }
        let result = self.load_index(home, repo);
        self.indices.insert(repo.into(), result.clone());
        result
    }
    fn load_index(&self, home: &Path, repo: &str) -> Result<Vec<String>> {
        let path = home.join("artwork-cache").join(format!("{repo}.json"));
        let cached = fs::File::open(&path).ok().and_then(|f| {
            let mut bytes = Vec::new();
            f.take(INDEX_LIMIT + 1).read_to_end(&mut bytes).ok()?;
            if bytes.len() as u64 > INDEX_LIMIT {
                return None;
            }
            let cache: Index = serde_json::from_slice(&bytes).ok()?;
            (cache.files.len() <= 50_000 && cache.files.iter().all(|f| valid_filename(f)))
                .then_some(cache)
        });
        if let Some(cache) = &cached {
            if frontend_core::now_seconds().saturating_sub(cache.fetched) < 7 * 86400 {
                return Ok(cache.files.clone());
            }
        }
        let url = Url::parse(&format!(
            "https://api.github.com/repos/libretro-thumbnails/{repo}/git/trees/master?recursive=1"
        ))
        .unwrap();
        let bytes = match self.get(url, INDEX_LIMIT) {
            Ok(Some(bytes)) => bytes,
            other => {
                if let Some(cache) = cached {
                    return Ok(cache.files);
                }
                return Err(other
                    .err()
                    .unwrap_or("Artwork catalog was not found.".into()));
            }
        };
        let tree: Tree =
            serde_json::from_slice(&bytes).map_err(|_| "Invalid artwork catalog response.")?;
        if tree.truncated {
            return Err(
                "Artwork catalog was incomplete. Retry later or choose a local thumbnail.".into(),
            );
        }
        let mut files: Vec<String> = tree
            .tree
            .into_iter()
            .filter(|e| e.kind == "blob")
            .filter_map(|e| {
                e.path
                    .strip_prefix("Named_Boxarts/")
                    .filter(|f| valid_filename(f))
                    .map(str::to_owned)
            })
            .collect();
        files.sort();
        files.dedup();
        if files.len() > 50_000 {
            return Err("Artwork catalog is too large.".into());
        }
        fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
        frontend_core::save_json(
            &path,
            &Index {
                fetched: frontend_core::now_seconds(),
                files: files.clone(),
            },
        )?;
        Ok(files)
    }
    pub fn lookup(
        &mut self,
        home: &Path,
        game: &Game,
        chosen: Option<&Candidate>,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Lookup> {
        if let Some(choice) = chosen {
            if choice.system != game.system {
                return Err("Artwork belongs to a different console.".into());
            }
            return self.download(choice);
        }
        if let Ok(Some(id)) = frontend_core::artwork_disc_id(&game.path, &game.system) {
            let region = match id.as_bytes()[3] {
                b'E' => "US",
                b'J' => "JA",
                b'K' => "KO",
                b'D' => "DE",
                b'F' => "FR",
                b'S' => "ES",
                b'I' => "IT",
                _ => "EN",
            };
            let mut seen = HashSet::new();
            for region in [region, "EN", "US"] {
                if cancelled() {
                    return Err("Cancelled".into());
                }
                if !seen.insert(region) {
                    continue;
                }
                let url = Url::parse(&format!(
                    "https://art.gametdb.com/wii/cover/{region}/{id}.png"
                ))
                .unwrap();
                if let Some(bytes) = self.get(url.clone(), IMAGE_LIMIT)? {
                    return Ok(Lookup::Image {
                        bytes,
                        source: url.into(),
                    });
                }
            }
        }
        if cancelled() {
            return Err("Cancelled".into());
        }
        let files = self.index(home, &game.system)?;
        let (automatic, choices) = matches(&game.title, &files);
        let choices: Vec<_> = choices
            .into_iter()
            .map(|filename| Candidate {
                title: filename.trim_end_matches(".png").into(),
                system: game.system.clone(),
                filename,
            })
            .collect();
        if automatic && choices.len() == 1 {
            if cancelled() {
                return Err("Cancelled".into());
            }
            self.download(&choices[0])
        } else if choices.is_empty() {
            Ok(Lookup::Missing(
                "No clear title match. Choose a local thumbnail in game details.".into(),
            ))
        } else {
            Ok(Lookup::Choices(choices))
        }
    }
    fn download(&self, candidate: &Candidate) -> Result<Lookup> {
        let url = candidate.url()?;
        Ok(match self.get(url.clone(), IMAGE_LIMIT)? {
            Some(bytes) => Lookup::Image {
                bytes,
                source: url.into(),
            },
            None => Lookup::Missing(
                "This cover is no longer available. Retry later or choose a local thumbnail."
                    .into(),
            ),
        })
    }
}

fn validate_url(url: &Url) -> Result<()> {
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some_and(|p| p != 443)
        || !matches!(
            url.host_str(),
            Some("api.github.com" | "raw.githubusercontent.com" | "art.gametdb.com")
        )
    {
        return Err("Artwork URL is not an allowed provider.".into());
    }
    Ok(())
}
fn valid_filename(name: &str) -> bool {
    name.ends_with(".png")
        && name.len() <= 512
        && !name
            .chars()
            .any(|c| c.is_control() || matches!(c, '/' | '\\'))
        && name != ".png"
}
fn repository(system: &str) -> Option<&'static str> {
    Some(match system {
        "n64" => "Nintendo_-_Nintendo_64",
        "gamecube" => "Nintendo_-_GameCube",
        "wii" => "Nintendo_-_Wii",
        "wiiu" => "Nintendo_-_Wii_U",
        "switch" => "Nintendo_-_Nintendo_Switch",
        "gba" => "Nintendo_-_Game_Boy_Advance",
        "gb" => "Nintendo_-_Game_Boy",
        "gbc" => "Nintendo_-_Game_Boy_Color",
        "ps1" => "Sony_-_PlayStation",
        "psp" => "Sony_-_PlayStation_Portable",
        "ps3" => "Sony_-_PlayStation_3",
        "ps4" => "Sony_-_PlayStation_4",
        "xbox360" => "Microsoft_-_Xbox_360",
        "dreamcast" => "Sega_-_Dreamcast",
        "saturn" => "Sega_-_Saturn",
        _ => return None,
    })
}
fn clean_title(title: &str) -> String {
    let mut text = title
        .trim()
        .trim_end_matches(".png")
        .trim_end_matches(".nkit")
        .to_lowercase();
    for (from, to) in [("(u)", "(usa)"), ("(e)", "(europe)"), ("(j)", "(japan)")] {
        text = text.replace(from, to);
    }
    text
}
fn compact(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}
fn title_parts(title: &str) -> (String, HashSet<String>) {
    let text = clean_title(title);
    let mut base = String::new();
    let mut regions = HashSet::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '(' || c == '[' {
            let close = if c == '(' { ')' } else { ']' };
            let tag: String = chars.by_ref().take_while(|&c| c != close).collect();
            let parts: Vec<_> = tag.split(',').map(str::trim).collect();
            let is_region = parts.iter().all(|p| {
                matches!(
                    *p,
                    "usa"
                        | "europe"
                        | "japan"
                        | "world"
                        | "australia"
                        | "korea"
                        | "china"
                        | "taiwan"
                        | "germany"
                        | "france"
                        | "spain"
                        | "italy"
                        | "uk"
                )
            });
            if is_region {
                regions.extend(parts.into_iter().map(str::to_owned));
            } else if tag.starts_with("rev ")
                || tag.starts_with("v1.")
                || tag == "!"
                || parts.iter().all(|p| {
                    matches!(
                        *p,
                        "en" | "fr"
                            | "es"
                            | "de"
                            | "it"
                            | "ja"
                            | "pt"
                            | "nl"
                            | "ko"
                            | "zh"
                            | "sv"
                            | "no"
                            | "da"
                            | "fi"
                    )
                })
            {
            } else {
                base.push_str(&tag);
            }
        } else {
            base.push(c);
        }
    }
    let base = base.trim();
    let base = base.strip_prefix("the ").unwrap_or(base);
    let base = base.strip_suffix(", the").unwrap_or(base);
    (compact(base), regions)
}
/// No fuzzy guessing: edition/sequel words stay significant; conflicting regions
/// become review choices, never an automatic cover replacement.
fn matches(title: &str, files: &[String]) -> (bool, Vec<String>) {
    let exact = compact(&clean_title(title));
    let exact_matches: Vec<_> = files
        .iter()
        .filter(|f| compact(&clean_title(f)) == exact)
        .cloned()
        .collect();
    if exact_matches.len() == 1 {
        return (true, exact_matches);
    }
    let (base, region) = title_parts(title);
    if base.is_empty() {
        return (false, vec![]);
    }
    let same_title: Vec<_> = files
        .iter()
        .filter(|f| title_parts(f).0 == base)
        .cloned()
        .collect();
    let regional: Vec<_> = same_title
        .iter()
        .filter(|f| {
            let (_, r) = title_parts(f);
            region.is_empty() || !region.is_disjoint(&r)
        })
        .cloned()
        .collect();
    if regional.len() == 1 {
        return (true, regional);
    }
    let mut choices = if regional.is_empty() {
        same_title
    } else {
        regional
    };
    choices.truncate(32);
    (false, choices)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matches_preserve_sequels_editions_regions_and_require_ambiguity_review() {
        let files = [
            "BattleTanx (USA).png",
            "BattleTanx (Europe).png",
            "BattleTanx - Global Assault (USA).png",
            "BattleTanx (USA) (Beta).png",
        ]
        .map(str::to_owned);
        assert_eq!(
            matches("BattleTanx (USA) (Rev 1)", &files),
            (true, vec![files[0].clone()])
        );
        assert_eq!(
            matches("BattleTanx (U) [!]", &files).1,
            vec![files[0].clone()]
        );
        assert!(!matches("BattleTanx", &files).0);
        assert!(!matches("BattleTanx (Japan)", &files).0);
        assert!(matches("BattleTanx 2 (USA)", &files).1.is_empty());
        assert!(matches("BattleTanx HD (USA)", &files).1.is_empty());
        assert!(
            matches(
                "The Wind Waker (USA).nkit",
                &["Wind Waker, The (USA).png".into()]
            )
            .0
        );
    }
    #[test]
    fn provider_urls_encode_titles_and_reject_external_hosts_and_paths() {
        let c = Candidate {
            title: "Example".into(),
            system: "n64".into(),
            filename: "Test #1 & 2 (USA).png".into(),
        };
        let url = c.url().unwrap();
        assert_eq!(url.fragment(), None);
        assert_eq!(url.query(), None);
        assert!(validate_url(&url).is_ok());
        for bad in [
            "http://art.gametdb.com/a",
            "https://art.gametdb.com.evil.test/a",
            "https://localhost/a",
            "https://api.github.com:444/a",
        ] {
            assert!(validate_url(&Url::parse(bad).unwrap()).is_err());
        }
        assert!(!valid_filename("../cover.png"));
        assert!(!valid_filename("folder\\cover.png"));
    }
}
