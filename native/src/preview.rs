//! Public previews use validated catalog metadata or the local add-on.
use crate::{catalog, host::Reply, Outcome};
use base64::{engine::general_purpose::STANDARD, Engine};
use reqwest::{blocking::Client, redirect::Policy, Url};
use serde_json::Value;
use std::{
    collections::VecDeque,
    io::Read,
    sync::{Arc, LazyLock, Mutex, OnceLock},
    time::{Duration, Instant},
};

const MAX_IMAGE: usize = 4 * 1024 * 1024;
const TTL: Duration = Duration::from_secs(90);
const CAPACITY: usize = 8;
const UNAVAILABLE: &str =
    "No supported preview is available. Check the asset page from blendkit_details.";

struct Image {
    created: Instant,
    mime: &'static str,
    data: String,
}
type Slot = Arc<Mutex<Option<Image>>>;
type Cache = VecDeque<(String, Slot)>;
static IMAGES: LazyLock<Mutex<Cache>> =
    LazyLock::new(|| Mutex::new(VecDeque::with_capacity(CAPACITY)));
static HTTP: OnceLock<Result<Client, String>> = OnceLock::new();

pub fn clear() {
    IMAGES.lock().unwrap().clear();
}

fn slot(key: String) -> Slot {
    let mut list = IMAGES.lock().unwrap();
    let item = if let Some(pos) = list.iter().position(|(k, _)| *k == key) {
        list.remove(pos).unwrap().1
    } else {
        if list.len() >= CAPACITY {
            list.pop_back();
        }
        Arc::new(Mutex::new(None))
    };
    list.push_front((key, item.clone()));
    item
}

pub(crate) fn validated_url(text: &str) -> Option<Url> {
    let u = Url::parse(text).ok()?;
    if u.scheme() != "https"
        || !matches!(
            u.host_str(),
            Some("public.blendkit.com" | "public.blenderkit.com")
        )
        || !u.username().is_empty()
        || u.password().is_some()
        || u.port().is_some()
    {
        return None;
    }
    Some(u)
}

fn mime(data: &[u8]) -> Option<&'static str> {
    if data.len() > MAX_IMAGE || data.len() < 24 {
        return None;
    }
    if data.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR") && data.ends_with(b"IEND\xaeB\x60\x82") {
        return Some("image/png");
    }
    if data.starts_with(b"\xff\xd8\xff") && data.ends_with(b"\xff\xd9") {
        return Some("image/jpeg");
    }
    None
}

fn fetch(http: &Client, url: &str) -> Option<Image> {
    let reply = http.get(validated_url(url)?).send().ok()?;
    if reply.status() != 200 || reply.content_length().is_some_and(|n| n > MAX_IMAGE as u64) {
        return None;
    }
    let mut bytes = Vec::with_capacity(reply.content_length().unwrap_or(8192) as usize);
    reply
        .take(MAX_IMAGE as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(Image {
        created: Instant::now(),
        mime: mime(&bytes)?,
        data: STANDARD.encode(bytes),
    })
}

pub fn show(args: Value) -> Outcome<Reply> {
    let uid = args["asset_base_id"]
        .as_str()
        .ok_or("Missing asset ID.")?
        .to_string();
    let item = match crate::search::metadata(&args, true)? {
        Some(item) => item,
        None => catalog::call("preview", args)?,
    };
    let version = item["version_id"].as_str().ok_or(UNAVAILABLE)?;
    let cell = slot(format!("{uid}/{version}"));
    // Only requests for this specific asset wait for the same in-flight fetch.
    let mut image = cell.lock().unwrap();
    if image.as_ref().is_none_or(|v| v.created.elapsed() >= TTL) {
        let http = HTTP
            .get_or_init(|| {
                Client::builder()
                    .https_only(true)
                    .redirect(Policy::none())
                    .connect_timeout(Duration::from_secs(4))
                    .timeout(Duration::from_secs(12))
                    .pool_idle_timeout(Duration::from_secs(30))
                    .user_agent(concat!("Blendkit-Asset-Bridge/", env!("CARGO_PKG_VERSION")))
                    .build()
                    .map_err(|_| "HTTPS preview service unavailable.".to_string())
            })
            .as_ref()
            .map_err(Clone::clone)?;
        *image = item["candidates"]
            .as_array()
            .ok_or(UNAVAILABLE)?
            .iter()
            .filter_map(Value::as_str)
            .take(2)
            .find_map(|url| fetch(http, url));
    }
    let data = image.as_ref().ok_or(UNAVAILABLE)?;
    Ok(Reply::Image {
        mime: data.mime.to_owned(),
        data: data.data.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn accept_only_provider_https() {
        assert!(validated_url("https://public.blenderkit.com/example.png").is_some());
        for text in [
            "http://public.blendkit.com/",
            "https://public.blendkit.com.invalid/",
            "https://public.blendkit.com:4664/",
            "https://user@public.blendkit.com/",
        ] {
            assert!(validated_url(text).is_none());
        }
    }
    #[test]
    fn verify_png_truncation_and_size() {
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDRxxxxxxxxxIEND\xaeB\x60\x82";
        assert_eq!(mime(png), Some("image/png"));
        assert!(mime(&png[..png.len() - 1]).is_none());
        assert!(mime(b"<html>error</html>").is_none());
        let mut big = png.to_vec();
        big.resize(MAX_IMAGE + 1, 0);
        assert!(mime(&big).is_none());
    }
    #[test]
    fn bounded_lru() {
        clear();
        let first = slot("A".into());
        assert!(Arc::ptr_eq(&first, &slot("A".into())));
        for i in 0..CAPACITY {
            slot(i.to_string());
        }
        assert_eq!(IMAGES.lock().unwrap().len(), CAPACITY);
        assert!(!Arc::ptr_eq(&first, &slot("A".into())));
    }
}
