//! Cold catalog queries use the public search API with verified Blender settings.
//! Keep account-dependent access unknown until the signed-in add-on checks it.
use crate::{catalog, preview, process, Outcome};
use reqwest::{blocking::Client, redirect::Policy, Url};
use serde_json::{json, Map, Value};
use std::{
    collections::VecDeque,
    env, fs,
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex, OnceLock},
    time::{Duration, Instant, UNIX_EPOCH},
};
use uuid::Uuid;

const TTL: Duration = Duration::from_secs(30);
const MAX_PAGE: u64 = 8 * 1024 * 1024;
const SETTINGS: &str = "catalog-profile-v1.json";
static HTTP: LazyLock<Option<Client>> = LazyLock::new(|| {
    Client::builder()
        .https_only(true)
        .redirect(Policy::none())
        .user_agent(concat!("Blendkit-Asset-Bridge/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(9))
        .connect_timeout(Duration::from_secs(4))
        .pool_idle_timeout(Duration::from_secs(60))
        .gzip(true)
        .build()
        .ok()
});

fn store_path() -> Option<PathBuf> {
    let dir = PathBuf::from(env::var_os("LOCALAPPDATA")?);
    if !dir.is_absolute() {
        return None;
    }
    Some(dir.join("Blendkit Studio").join(SETTINGS))
}
fn modified(path: &Path) -> Option<u64> {
    fs::metadata(path)
        .ok()?
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_nanos()
        .try_into()
        .ok()
}
fn exe() -> Option<&'static Path> {
    static PATH: OnceLock<Option<PathBuf>> = OnceLock::new();
    PATH.get_or_init(|| process::blender_path().ok()).as_deref()
}
fn version(v: &Value) -> bool {
    v.as_str().is_some_and(|s| {
        s.len() <= 24
            && s.split('.').count() == 3
            && s.split('.')
                .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
    })
}
fn valid(p: &Value, bin: &Path) -> bool {
    let Some(pref) = p["preferences"].as_str() else {
        return false;
    };
    let pref = Path::new(pref);
    version(&p["blender"])
        && version(&p["addon"])
        && p["filter"].is_boolean()
        && pref.is_absolute()
        && !pref.to_string_lossy().starts_with(r"\\")
        && pref.file_name().is_some_and(|n| n == "userpref.blend")
        && p["binary"].as_str() == bin.to_str()
        && p["binary_stamp"]
            .as_u64()
            .is_some_and(|t| modified(bin) == Some(t))
        && p["stamp"]
            .as_u64()
            .is_some_and(|t| modified(pref) == Some(t))
}
pub fn save_profile(settings: &Value) {
    // A disabled add-on, disabled networking or unrecognised installation
    // must invalidate a previous opt-in. The file never contains account data.
    let Some(dest) = store_path() else { return };
    let Some(parent) = dest.parent() else { return };
    let Some(bin) = exe() else { return };
    let profile = json!({"blender":settings["blender"],"addon":settings["addon"],
        "filter":settings["filter"],"stamp":settings["stamp"],"preferences":settings["preferences"],
        "binary":bin,"binary_stamp":modified(bin),"default_folders":settings["default_folders"]});
    if !valid(&profile, bin) {
        let _ = fs::remove_file(&dest);
        return;
    }
    if fs::create_dir_all(parent).is_err() {
        return;
    }
    if let Ok(mut tmp) = tempfile::NamedTempFile::new_in(parent) {
        if serde_json::to_writer(&mut tmp, &profile).is_ok() {
            let _ = tmp.persist(dest);
        }
    }
}
fn profile() -> Option<Value> {
    // A customized installation uses its own add-on for every lookup.
    for key in [
        "BLENDER_USER_CONFIG",
        "BLENDER_USER_RESOURCES",
        "BLENDKIT_SERVER",
        "BLENDERKIT_SERVER",
    ] {
        if env::var_os(key).is_some() {
            return None;
        }
    }
    let path = store_path()?;
    let meta = fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > 8192 {
        return None;
    }
    let p: Value = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    valid(&p, exe()?).then_some(p)
}
fn url(a: &Value, p: &Value) -> Option<Url> {
    let kind = a["kind"].as_str()?;
    let mut q = a["query"].as_str()?.to_owned();
    q.push_str(&format!(" asset_type:{kind}"));
    if a["free_only"] == true {
        q.push_str(" is_free:true")
    }
    for (key, param) in [("license", "license"), ("category", "category_subtree")] {
        if let Some(v) = a[key].as_str() {
            q.push_str(&format!(" {param}:{v}"))
        }
    }
    if let Some(n) = a["max_faces"].as_u64() {
        q.push_str(&format!(" faceCount_lte:{n}"))
    }
    if kind == "model" && p["filter"] == true {
        q.push_str(" sexualizedContent:False")
    }
    q.push_str(&format!(" order:{}", a["order"].as_str()?));
    let mut url = Url::parse("https://www.blendkit.com/api/v1/search/").ok()?;
    url.query_pairs_mut()
        .append_pair("query", &q)
        .append_pair("dict_parameters", "1")
        .append_pair("page_size", &a["limit"].to_string())
        .append_pair("addon_version", p["addon"].as_str()?)
        .append_pair("blender_version", p["blender"].as_str()?);
    if a["page"].as_u64()? > 1 {
        url.query_pairs_mut()
            .append_pair("page", &a["page"].to_string());
    }
    Some(url)
}

pub fn default_library() -> Option<Value> {
    let p = profile()?;
    let folders = p["default_folders"].as_object()?;
    let root = process::home().ok()?.join("blenderkit_data");
    if folders.is_empty() || dunce::canonicalize(&root).ok()? != root {
        return None;
    }
    Some(json!({"root":root,"folders":folders}))
}

struct Page {
    out: Value,
    entries: Vec<Record>,
}
struct Record {
    summary: Value,
    details: Value,
    preview: Value,
}
fn record(v: &Value, a: &Value) -> Option<Record> {
    let exact = a["asset_base_id"].is_string();
    if (exact && v["assetBaseId"] != a["asset_base_id"])
        || (!exact && v["assetType"] != a["kind"])
        || !matches!(
            v["assetType"].as_str()?,
            "model" | "material" | "hdr" | "scene" | "brush" | "nodegroup" | "printable" | "addon"
        )
        || v["isPrivate"] == true
        || (a["free_only"] == true && v["isFree"] != true)
        || (a["license"].is_string() && v["license"] != a["license"])
    {
        return None;
    }
    let id = Uuid::parse_str(v["assetBaseId"].as_str()?)
        .ok()?
        .to_string();
    let version = Uuid::parse_str(v["id"].as_str()?).ok()?.to_string();
    let mut sizes = Map::new();
    for f in v["files"].as_array()? {
        let key = match f["fileType"].as_str().unwrap_or_default() {
            "blend" => "original",
            "resolution_0_5K" => "512",
            "resolution_1K" => "1k",
            "resolution_2K" => "2k",
            "resolution_4K" => "4k",
            "resolution_8K" => "8k",
            "zip_file" => "archive",
            _ => continue,
        };
        sizes.insert(key.into(), f["fileUploadSize"].clone());
    }
    let params = &v["dictParameters"];
    let free = v["isFree"] == true;
    let allowed = if free && v["canDownload"] == true {
        Some(true)
    } else {
        None
    };
    let display = v["displayName"]
        .as_str()
        .filter(|s| !s.is_empty())
        .or(v["name"].as_str())?;
    let access = v["accessLabel"].as_str().or(v["access"].as_str());
    let mut summary = json!({"asset_base_id":id,"name":display,"type":v["assetType"],
        "creator":v["author"]["fullName"],"license":v["license"],"access":access,"free":free,
        "can_download":allowed,"sizes_bytes":sizes});
    let mut details = summary.clone();
    if params["faceCount"].is_number() {
        summary["faces"] = params["faceCount"].clone()
    }
    details["version_id"] = json!(version);
    details["library_name"] = v["name"].clone();
    details["category"] = v["category"].clone();
    details["source"] = json!(format!(
        "https://www.blendkit.com/asset-gallery-detail/{id}/"
    ));
    details["tags"] = Value::Array(
        v["tags"]
            .as_array()
            .into_iter()
            .flatten()
            .take(24)
            .cloned()
            .collect(),
    );
    details["blender_version"] = v["sourceAppVersion"].clone();
    let mut allow = Map::new();
    for k in [
        "faceCount",
        "faceCountRender",
        "textureResolutionMax",
        "textureSizeMeters",
        "textureCount",
        "nodeCount",
        "animated",
        "purePbr",
        "procedural",
        "uv",
        "dimensionX",
        "dimensionY",
        "dimensionZ",
        "engine",
        "nodeType",
        "trueHDR",
    ] {
        if let Some(value) = params.get(k) {
            allow.insert(k.into(), value.clone());
        }
    }
    details["parameters"] = Value::Object(allow);
    let middle = if v["assetType"] == "hdr" {
        "thumbnailLargeUrlNonsquared"
    } else {
        "thumbnailMiddleUrl"
    };
    let candidates: Vec<_> = [middle, "thumbnailSmallUrl"]
        .into_iter()
        .filter_map(|k| v[k].as_str())
        .filter(|s| {
            preview::validated_url(s).is_some_and(|u| u.query().is_none() && u.fragment().is_none())
        })
        .collect();
    Some(Record {
        summary,
        details,
        preview: json!({"version_id":version,"candidates":candidates}),
    })
}
fn parse_page(data: Value, a: &Value) -> Option<Page> {
    let items = data["results"].as_array()?;
    if items.len() > a["limit"].as_u64()? as usize {
        return None;
    }
    let entries: Vec<_> = items.iter().filter_map(|v| record(v, a)).collect();
    if entries.is_empty() {
        return None;
    }
    let assets: Vec<_> = entries.iter().map(|e| &e.summary).collect();
    let out = json!({"matches":data["count"].as_u64()?,"page":a["page"],"more":!data["next"].is_null(),
        "assets":assets,"source":"public_catalog","access_check":"A null can_download needs a signed-in check. Use blendkit_details or verified_access=true."});
    Some(Page { out, entries })
}
fn fetch(url: Url, a: &Value) -> Outcome<Option<Page>> {
    let Some(client) = HTTP.as_ref() else {
        return Ok(None);
    };
    let Ok(resp) = client.get(url).header("Accept", "application/json").send() else {
        return Ok(None);
    };
    match resp.status().as_u16() {
        200 => {}
        429 => return Err("Blendkit rate limit reached. Wait before retrying.".into()),
        _ => return Ok(None),
    }
    let mut buf = Vec::new();
    if resp.take(MAX_PAGE + 1).read_to_end(&mut buf).is_err() || buf.len() as u64 > MAX_PAGE {
        return Ok(None);
    }
    Ok(serde_json::from_slice(&buf)
        .ok()
        .and_then(|data| parse_page(data, a)))
}
struct Slot {
    key: String,
    stamp: u64,
    started: Instant,
    result: OnceLock<Outcome<Option<Page>>>,
}
static PAGES: LazyLock<Mutex<VecDeque<Arc<Slot>>>> = LazyLock::new(Default::default);

impl Record {
    fn metadata(&self, preview: bool) -> Option<Value> {
        if preview {
            self.preview["candidates"]
                .as_array()
                .filter(|v| !v.is_empty())
                .map(|_| self.preview.clone())
        } else {
            (self.details["can_download"] == true).then(|| self.details.clone())
        }
    }
}

pub fn metadata(args: &Value, preview: bool) -> Outcome<Option<Value>> {
    let Some(p) = profile() else { return Ok(None) };
    let stamp = p["stamp"].as_u64().unwrap_or_default();
    {
        let pages = PAGES.lock().unwrap();
        for slot in pages
            .iter()
            .rev()
            .filter(|s| s.stamp == stamp && s.started.elapsed() < TTL)
        {
            if let Some(Ok(Some(page))) = slot.result.get() {
                if let Some(e) = page
                    .entries
                    .iter()
                    .find(|e| e.summary["asset_base_id"] == args["asset_base_id"])
                {
                    return Ok(e.metadata(preview));
                }
            }
        }
    }
    if catalog::ready() {
        return Ok(None);
    }
    let uid = args["asset_base_id"].as_str().ok_or("Missing asset ID")?;
    let mut url = Url::parse("https://www.blendkit.com/api/v1/search/").unwrap();
    url.query_pairs_mut()
        .append_pair("query", &format!("asset_base_id:{uid} order:_score"))
        .append_pair("dict_parameters", "1")
        .append_pair("page_size", "3")
        .append_pair("addon_version", p["addon"].as_str().unwrap_or_default());
    let Some(entry) = slot(&url, stamp) else {
        return Ok(None);
    };
    let request = json!({"asset_base_id":uid,"limit":3,"page":1});
    let result = entry
        .result
        .get_or_init(|| fetch(url, &request))
        .as_ref()
        .map_err(Clone::clone)?;
    Ok(result
        .as_ref()
        .and_then(|page| page.entries.first())
        .and_then(|e| e.metadata(preview)))
}

pub fn run(mut args: Value) -> Outcome {
    let verified = args
        .as_object_mut()
        .and_then(|o| o.remove("verified_access"))
        == Some(Value::Bool(true));
    if verified {
        PAGES.lock().unwrap().clear();
        return catalog::call("search", args);
    }
    let Some(p) = profile() else {
        return catalog::call("search", args);
    };
    let Some(url) = url(&args, &p) else {
        return catalog::call("search", args);
    };
    let stamp = p["stamp"].as_u64().unwrap_or_default();
    let Some(slot) = slot(&url, stamp) else {
        return catalog::call("search", args);
    };
    match slot.result.get_or_init(|| fetch(url, &args)) {
        Ok(Some(page)) => {
            if page
                .entries
                .iter()
                .any(|r| r.summary["can_download"].is_null())
            {
                catalog::prepare();
            }
            Ok(page.out.clone())
        }
        Ok(None) => catalog::call("search", args),
        Err(e) => Err(e.clone()),
    }
}

fn slot(url: &Url, stamp: u64) -> Option<Arc<Slot>> {
    let key = url.to_string();
    let mut pages = PAGES.lock().unwrap();
    pages.retain(|s| s.started.elapsed() < TTL && s.stamp == stamp);
    if let Some(prev) = pages.iter().find(|s| s.key == key) {
        Some(prev.clone())
    } else if catalog::ready() {
        None
    } else {
        if pages.len() >= 32 {
            pages.pop_front();
        }
        let slot = Arc::new(Slot {
            key,
            stamp,
            started: Instant::now(),
            result: OnceLock::new(),
        });
        pages.push_back(slot.clone());
        Some(slot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn online_profile_requires_matching_preferences_and_executable() {
        let temp = tempfile::tempdir().unwrap();
        let pref = temp.path().join("userpref.blend");
        let bin = temp.path().join("blender.exe");
        for path in [&pref, &bin] {
            fs::write(path, []).unwrap();
        }
        let p = json!({"blender":"5.3.0","addon":"3.21.9","filter":true,"preferences":pref,"stamp":modified(&pref),"binary":bin,"binary_stamp":modified(&bin)});
        assert!(valid(&p, &bin));
        for field in [
            "stamp",
            "binary_stamp",
            "preferences",
            "binary",
            "addon",
            "filter",
            "blender",
        ] {
            let mut bad = p.clone();
            bad[field] = Value::Null;
            assert!(!valid(&bad, &bin));
        }
        fs::remove_file(&pref).unwrap();
        assert!(!valid(&p, &bin));
    }

    #[test]
    fn filters_and_paging_are_kept_separate_from_text() {
        let a = json!({"kind":"model","query":"rock & cave","license":"cc_zero","category":"nature","free_only":true,"order":"-score","page":2,"limit":4,"max_faces":3000});
        let p = json!({"filter":true,"addon":"3.21.9","blender":"5.3.0"});
        let url = url(&a, &p).unwrap();
        assert_eq!(url.host_str(), Some("www.blendkit.com"));
        let fields: std::collections::HashMap<_, _> = url.query_pairs().collect();
        assert_eq!(fields["query"],"rock & cave asset_type:model is_free:true license:cc_zero category_subtree:nature faceCount_lte:3000 sexualizedContent:False order:-score");
        assert_eq!(fields["page"], "2");
        assert_eq!(fields["page_size"], "4");
    }

    #[test]
    fn full_plan_is_visible_and_checked_by_the_addon() {
        let mut item = json!({"assetBaseId":Uuid::new_v4().to_string(),"id":Uuid::new_v4().to_string(),
            "assetType":"hdr","isFree":false,"canDownload":false,"accessLabel":"Full Plan","name":"Sky",
            "files":[{"fileType":"resolution_1K","fileUploadSize":123,"downloadUrl":"private"}],
            "thumbnailLargeUrlNonsquared":"https://public.blendkit.com/hi.png?token=private",
            "thumbnailSmallUrl":"https://public.blendkit.com/lo.png","description":"private"});
        let a = json!({"kind":"hdr","limit":4,"page":1});
        let result = record(&item, &a).unwrap();
        assert_eq!(result.summary["access"], "Full Plan");
        assert!(result.summary["can_download"].is_null());
        assert_eq!(result.summary["sizes_bytes"]["1k"], 123);
        assert!(!result.details.to_string().contains("private"));
        assert_eq!(
            result.preview["candidates"],
            json!(["https://public.blendkit.com/lo.png"])
        );
        assert!(record(&item, &json!({"kind":"hdr","free_only":true})).is_none());
        item["isFree"] = true.into();
        item["canDownload"] = true.into();
        assert_eq!(record(&item, &a).unwrap().details["can_download"], true);
        item["isPrivate"] = true.into();
        assert!(record(&item, &a).is_none());
    }
}
