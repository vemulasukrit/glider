//! Free pictures to paint from: Wikipedia knows what has a name (a famous painting, a building, a person),
//! Wikimedia Commons and Openverse have photos that everybody may use. None needs an account. Only the search
//! words go out. Openverse allows few searches a day, so it is asked last, and not again once it said no.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use futures_util::future::join_all;
use glider_core::{Library, Model, Picture, picture_of};
use reqwest::{Client, Url};
use serde_json::Value;

/// So many are looked at.
const MANY: usize = 6;
/// No picture is larger than this many bytes.
const HEAVY: usize = 14_000_000;
/// Smaller ones show no detail worth painting.
const SMALLEST: u64 = 700;

pub struct FreePictures {
    web: Client,
    /// Openverse wants to be left alone until then.
    rest: Mutex<Option<Instant>>,
}

impl FreePictures {
    pub fn new() -> anyhow::Result<FreePictures> {
        let web = Client::builder().user_agent("GliderDesktopHelper/0.1").timeout(Duration::from_secs(12)).build()?;
        Ok(FreePictures { web, rest: Mutex::default() })
    }

    async fn ask(&self, at: &str, with: &[(&str, &str)]) -> Option<Value> {
        let url = Url::parse_with_params(at, with).ok()?;
        self.web.get(url).send().await.ok()?.error_for_status().ok()?.json().await.ok()
    }

    async fn picture(&self, at: &str) -> Option<Picture> {
        let answer = self.web.get(at).send().await.ok()?.error_for_status().ok()?;
        if answer.content_length().is_some_and(|n| n > HEAVY as u64) {
            return None;
        }
        let bytes = answer.bytes().await.ok().filter(|b| b.len() <= HEAVY)?;
        picture_of(&bytes)
    }

    /// The main picture of the article with this very name.
    async fn named(&self, words: &str) -> Option<Model> {
        let with = |size| [("action", "query"), ("format", "json"), ("redirects", "1"), ("prop", "pageimages"), ("piprop", "thumbnail"), ("pithumbsize", size), ("titles", words)];
        let at = "https://en.wikipedia.org/w/api.php";
        let link = |v: Option<Value>| {
            let page = v?["query"]["pages"].as_object()?.values().next()?.clone();
            Some((page["title"].as_str()?.to_string(), page["thumbnail"]["source"].as_str()?.to_string()))
        };
        let (small, large) = (with("500"), with("1280"));
        let (small, large) = tokio::join!(self.ask(at, &small), self.ask(at, &large));
        let ((title, small), (_, large)) = (link(small)?, link(large)?);
        Some(Model { title, credit: "from Wikipedia".into(), small: self.picture(&small).await?, large })
    }

    /// Photos of Wikimedia Commons. Its search is often busy for a moment and then works.
    async fn commons(&self, words: &str) -> Vec<Model> {
        let search = format!("{words} filetype:bitmap");
        let with = [
            ("action", "query"), ("format", "json"), ("generator", "search"), ("gsrnamespace", "6"), ("gsrlimit", "10"), ("gsrsearch", &search),
            ("prop", "imageinfo"), ("iiprop", "url|size|extmetadata"), ("iiurlwidth", "500"), ("iiextmetadatafilter", "LicenseShortName|Artist"),
        ];
        let mut pages = Vec::new();
        for wait in [0, 700, 1500] {
            tokio::time::sleep(Duration::from_millis(wait)).await;
            let Some(found) = self.ask("https://commons.wikimedia.org/w/api.php", &with).await else { return Vec::new() };
            if found["error"].is_null() {
                pages = in_order(&found);
                break;
            }
        }
        let good = pages.into_iter().filter(|p| {
            let side = |name: &str| p["imageinfo"][0][name].as_u64().unwrap_or(0);
            side("width").max(side("height")) >= SMALLEST
        });
        let get = good.take(MANY).map(|p| async move {
            let i = &p["imageinfo"][0];
            let about = |name: &str| plain(i["extmetadata"][name]["value"].as_str().unwrap_or_default());
            let title = p["title"].as_str()?.trim_start_matches("File:").rsplit_once('.')?.0.to_string();
            let credit = format!("by {}, {}", about("Artist"), about("LicenseShortName"));
            Some(Model { title, credit, small: self.picture(i["thumburl"].as_str()?).await?, large: smaller(i["url"].as_str()?) })
        });
        join_all(get).await.into_iter().flatten().collect()
    }

    /// The main pictures of the articles that fit the words.
    async fn articles(&self, words: &str) -> Vec<Model> {
        let with = |size| [("action", "query"), ("format", "json"), ("generator", "search"), ("gsrlimit", "5"), ("gsrsearch", words), ("prop", "pageimages"), ("piprop", "thumbnail"), ("pithumbsize", size)];
        let at = "https://en.wikipedia.org/w/api.php";
        let (small, large) = (with("500"), with("1280"));
        let (small, large) = tokio::join!(self.ask(at, &small), self.ask(at, &large));
        let (Some(small), Some(large)) = (small, large) else { return Vec::new() };
        let link = |p: &Value| p["thumbnail"]["source"].as_str().map(str::to_string);
        let large = in_order(&large);
        let get = in_order(&small).into_iter().filter_map(|p| {
            let big = large.iter().find(|l| l["title"] == p["title"]).and_then(link)?;
            Some((p["title"].as_str()?.to_string(), link(&p)?, big))
        });
        let get = get.take(3).map(|(title, small, large)| async move { Some(Model { title, credit: "from Wikipedia".into(), small: self.picture(&small).await?, large }) });
        join_all(get).await.into_iter().flatten().collect()
    }

    /// The answer of Openverse. When the searches of a day are used up, it says how long that lasts.
    async fn openverse(&self, with: &[(&str, &str)]) -> Option<Value> {
        let resting = || self.rest.lock().unwrap_or_else(|e| e.into_inner());
        if resting().is_some_and(|until| Instant::now() < until) {
            return None;
        }
        let url = Url::parse_with_params("https://api.openverse.org/v1/images/", with).ok()?;
        let answer = self.web.get(url).send().await.ok()?;
        if answer.status().as_u16() == 429 {
            let told = answer.headers().get("retry-after").and_then(|v| v.to_str().ok()?.parse().ok());
            *resting() = Some(Instant::now() + Duration::from_secs(told.unwrap_or(3600)));
            return None;
        }
        answer.error_for_status().ok()?.json().await.ok()
    }

    async fn photos(&self, words: &str) -> Vec<Model> {
        let with = [("q", words), ("page_size", "12"), ("license", "cc0,pdm,by,by-sa"), ("mature", "false")];
        let Some(found) = self.openverse(&with).await else { return Vec::new() };
        let all = found["results"].as_array().cloned().unwrap_or_default();
        let good = all.iter().filter(|r| r["width"].as_u64().unwrap_or(0).max(r["height"].as_u64().unwrap_or(0)) >= SMALLEST).take(MANY);
        let get = good.map(|r| async move {
            let text = |name: &str| r[name].as_str().unwrap_or_default().to_string();
            let credit = format!("by {}, CC {} {}", text("creator"), text("license").to_uppercase(), text("license_version"));
            Some(Model { title: text("title"), credit, small: self.picture(&text("thumbnail")).await?, large: smaller(&text("url")) })
        });
        join_all(get).await.into_iter().flatten().collect()
    }
}

#[async_trait]
impl Library for FreePictures {
    async fn find(&self, words: &str) -> Vec<Model> {
        let (named, photos, articles) = tokio::join!(self.named(words), self.commons(words), self.articles(words));
        let mut all: Vec<Model> = Vec::new();
        for m in named.into_iter().chain(photos).chain(articles) {
            if !all.iter().any(|o| o.large == m.large) {
                all.push(m);
            }
        }
        if all.len() < 3 {
            all.extend(self.photos(words).await);
        }
        all
    }

    async fn large(&self, model: &Model) -> Option<Picture> {
        self.picture(&model.large).await
    }
}

/// The pages of a search, best first.
fn in_order(found: &Value) -> Vec<Value> {
    let mut pages: Vec<Value> = found["query"]["pages"].as_object().map(|p| p.values().cloned().collect()).unwrap_or_default();
    pages.sort_by_key(|p| p["index"].as_u64());
    pages
}

/// A name that comes as a piece of a web page, without its tags.
fn plain(html: &str) -> String {
    let mut inside = false;
    let text: String = html.chars().filter(|c| match c {
        '<' => { inside = true; false }
        '>' => { inside = false; false }
        _ => !inside,
    }).collect();
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(60).collect()
}

/// Originals at Wikimedia may have a hundred million pixels. It also makes smaller ones.
fn smaller(url: &str) -> String {
    match url.strip_prefix("https://upload.wikimedia.org/wikipedia/commons/").and_then(|p| p.rsplit('/').next()) {
        Some(name) => format!("https://commons.wikimedia.org/wiki/Special:FilePath/{name}?width=1280"),
        None => url.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_originals_are_asked_for_in_a_sane_size() {
        assert_eq!(smaller("https://upload.wikimedia.org/wikipedia/commons/a/ab/Red_cat.jpg"), "https://commons.wikimedia.org/wiki/Special:FilePath/Red_cat.jpg?width=1280");
        assert_eq!(smaller("https://live.staticflickr.com/1/2_b.jpg"), "https://live.staticflickr.com/1/2_b.jpg");
    }

    #[test]
    fn names_lose_their_tags_and_pages_get_their_order() {
        assert_eq!(plain("<a href=\"//x\">Ann  <b>Lee</b></a>\n"), "Ann Lee");
        let found = serde_json::json!({"query": {"pages": {"7": {"title": "b", "index": 2}, "9": {"title": "a", "index": 1}}}});
        assert_eq!(in_order(&found).iter().map(|p| p["title"].as_str().unwrap()).collect::<Vec<_>>(), ["a", "b"]);
    }

    #[tokio::test]
    #[ignore = "asks the real libraries for the words in WORDS"]
    async fn really_finds() {
        let free = FreePictures::new().unwrap();
        let words = std::env::var("WORDS").unwrap();
        for link in ["https://en.wikipedia.org/w/api.php?action=query&format=json&titles=Mona%20Lisa&prop=pageimages&piprop=thumbnail&pithumbsize=500"] {
            let answer = free.web.get(link).send().await;
            println!("{:?}", answer.map(|a| (a.status(), a.version())));
        }
        let t = std::time::Instant::now();
        println!("named: {:?}", free.named(&words).await.map(|m| (m.title, m.small, m.large)));
        println!("{:.2} s", t.elapsed().as_secs_f32());
        for m in free.find(&words).await {
            println!("{} | {} | {:?} | {}", m.title, m.credit, m.small, m.large);
        }
        println!("{:.2} s", t.elapsed().as_secs_f32());
    }
}
