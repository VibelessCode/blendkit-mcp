//! Verified asset paths, bounded local listing cache and receipts compatible with 1.x.
use crate::{catalog, process, Outcome};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};

struct Listing {
    loaded: Instant,
    entries: Vec<(String, Value)>,
}
static INDEX: LazyLock<Mutex<HashMap<PathBuf, Listing>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
type Folders = Vec<(String, PathBuf)>;
const AGE: Duration = Duration::from_secs(5);

pub fn invalidate() {
    INDEX.lock().unwrap().clear();
}

pub fn storage() -> Outcome<PathBuf> {
    let root = env::var_os("BLENDKIT_AGENT_DATA")
        .map(PathBuf::from)
        .unwrap_or(process::home()?.join("Blendkit Studio"));
    if !root.is_absolute() {
        return Err("BLENDKIT_AGENT_DATA must be an absolute path.".into());
    }
    Ok(root)
}

fn folders(list_only: bool) -> Outcome<Folders> {
    // Import and build validation always ask the running add-on for its current path.
    let reply = match list_only.then(crate::search::default_library).flatten() {
        Some(folders) => folders,
        None => catalog::call("library", json!({}))?,
    };
    let root = dunce::canonicalize(reply["root"].as_str().ok_or("Unknown library path.")?)
        .map_err(|_| "Blendkit global library is unavailable.")?;
    let mut out = Vec::new();
    for (kind, dir) in reply["folders"]
        .as_object()
        .ok_or("Invalid global library.")?
    {
        let name = dir.as_str().ok_or("Invalid library subfolder.")?;
        if !name.bytes().all(|b| b.is_ascii_lowercase()) || name.is_empty() {
            return Err("Invalid library folder.".into());
        }
        out.push((kind.clone(), root.join(name)));
    }
    Ok(out)
}

fn receipt(path: &str) -> Outcome<PathBuf> {
    let digest = Sha256::digest(path.as_bytes());
    Ok(storage()?.join("Receipts").join(format!("{digest:x}.json")))
}

pub fn save(data: &Value) -> Outcome<()> {
    let file = receipt(data["path"].as_str().ok_or("No asset path received.")?)?;
    let folder = file.parent().ok_or("Unknown metadata directory.")?;
    let write = || -> std::io::Result<()> {
        fs::create_dir_all(folder)?;
        let mut temp = tempfile::NamedTempFile::new_in(folder)?;
        temp.write_all(serde_json::to_string_pretty(data)?.as_bytes())?;
        temp.persist(&file)?;
        Ok(())
    };
    write().map_err(|_| {
        "Asset downloaded but receipt could not be saved. See blendkit_local before retrying."
            .to_string()
    })
}

fn metadata(path: &str, size: u64) -> Option<Value> {
    let file = receipt(path).ok()?;
    if file.metadata().ok()?.len() > 256 * 1024 {
        return None;
    }
    let data: Value = serde_json::from_slice(&fs::read(&file).ok()?).ok()?;
    (data["path"] == path && data["bytes"] == size).then_some(data)
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

fn scan(kind: &str, folder: &Path) -> Listing {
    let mut entries = Vec::new();
    for dir in fs::read_dir(folder).into_iter().flatten().flatten() {
        let Ok(parent) = dunce::canonicalize(dir.path()) else {
            continue;
        };
        if !parent.starts_with(folder) || !parent.is_dir() {
            continue;
        }
        for e in fs::read_dir(parent).into_iter().flatten().flatten() {
            if !matches!(
                extension(&e.path()).as_str(),
                "blend" | "exr" | "hdr" | "zip" | "glb" | "gltf" | "stl" | "obj" | "vdb"
            ) {
                continue;
            }
            let Ok(path) = dunce::canonicalize(e.path()) else {
                continue;
            };
            let Ok(stat) = path.metadata() else {
                continue;
            };
            if !path.starts_with(folder) || !stat.is_file() {
                continue;
            }
            let Some(name) = path.to_str() else {
                continue;
            };
            let mut item = json!({"type":kind,"path":name,"bytes":stat.len()});
            if let Some(meta) = metadata(name, stat.len()) {
                for key in ["name", "asset_base_id", "license", "creator", "resolution"] {
                    if let Some(s) = meta[key].as_str() {
                        item[key] = json!(s);
                    }
                }
            }
            let words = format!(
                "{} {} {}",
                path.file_stem().unwrap_or_default().to_string_lossy(),
                item["name"].as_str().unwrap_or_default(),
                item["asset_base_id"].as_str().unwrap_or_default()
            )
            .to_lowercase();
            entries.push((words, item));
        }
    }
    entries.sort_by(|a, b| a.1["path"].as_str().cmp(&b.1["path"].as_str()));
    Listing {
        entries,
        loaded: Instant::now(),
    }
}

pub fn local(args: &Value) -> Outcome {
    let mut dirs = folders(true)?;
    dirs.sort_by(|a, b| a.1.cmp(&b.1));
    let query = args["query"].as_str().unwrap_or_default().to_lowercase();
    let words: Vec<_> = query.split_whitespace().collect();
    let kind = args["kind"].as_str();
    let limit = args["limit"].as_u64().unwrap_or(12) as usize;
    let start = args["offset"].as_u64().unwrap_or_default();
    let mut total: u64 = 0;
    let mut matches = Vec::with_capacity(limit);
    let mut index = INDEX.lock().unwrap();
    index.retain(|folder, entry| {
        entry.loaded.elapsed() < AGE && dirs.iter().any(|(_, path)| path == folder)
    });
    for (typ, folder) in dirs {
        if kind.is_some_and(|k| k != typ) {
            continue;
        }
        let listing = index
            .entry(folder.clone())
            .or_insert_with(|| scan(&typ, &folder));
        for (text, row) in &listing.entries {
            if words.iter().all(|word| text.contains(word)) {
                if total >= start && matches.len() < limit {
                    matches.push(row.clone());
                }
                total += 1;
            }
        }
    }
    Ok(json!({"total":total,"files":matches}))
}

pub fn resolve(mut items: Value) -> Outcome {
    let dirs = folders(false)?;
    for item in items.as_array_mut().ok_or("Missing asset list.")? {
        let raw = item["path"].as_str().ok_or("Missing local asset path.")?;
        if !Path::new(raw).is_absolute() {
            return Err("Use the full local path from blendkit_download or blendkit_local.".into());
        }
        let path = dunce::canonicalize(raw).map_err(|_| "Asset file not found.")?;
        let (kind, _) = dirs
            .iter()
            .find(|(_, dir)| path.starts_with(dir))
            .ok_or("Choose a file in the configured Blendkit library.")?;
        let stat = path.metadata().map_err(|_| "Asset file unavailable.")?;
        if !stat.is_file() || stat.len() == 0 {
            return Err("Asset must be a nonempty local file.".into());
        }
        let ext = extension(&path);
        let supported = match kind.as_str() {
            "addon" => false,
            "hdr" => matches!(ext.as_str(), "hdr" | "exr"),
            _ => ext == "blend",
        };
        if !supported {
            return Err("Archives, extensions and non-Blender formats are download only.".into());
        }
        let full = path.to_str().ok_or("Invalid asset path.")?;
        if let Some(meta) = metadata(full, stat.len()) {
            for key in [
                "library_name",
                "asset_base_id",
                "version_id",
                "creator",
                "license",
                "source",
            ] {
                if let Some(s) = meta[key].as_str() {
                    item[key] = json!(s);
                }
            }
        }
        item["path"] = json!(full);
        item["kind"] = json!(kind);
        item.as_object_mut()
            .ok_or("Invalid placement.")?
            .retain(|_, v| !v.is_null());
    }
    Ok(items)
}
