"""Local background Blender worker. Only allow-listed metadata leaves this process."""
from collections import OrderedDict
import importlib
import json
import os
from pathlib import Path
import sys
import time
from uuid import UUID

import bpy

RES = {"original": "blend", "512": "resolution_0_5K",
       **{f"{n}k": f"resolution_{n}K" for n in (1, 2, 4, 8)}}
TYPES = ("model", "material", "hdr", "scene", "brush", "nodegroup", "printable", "addon")
FOLDERS = dict(zip(TYPES, ("models", "materials", "hdrs", "scenes", "brushes",
                          "nodegroups", "printables", "addons")))
FIELDS = ("faceCount", "faceCountRender", "textureResolutionMax", "textureSizeMeters",
          "textureCount", "nodeCount", "animated", "purePbr", "procedural", "uv",
          "dimensionX", "dimensionY", "dimensionZ", "engine", "nodeType", "trueHDR")


class Problem(Exception):
    pass


class Cache:
    """Session-local TTL/LRU cache. Never store a full provider record or a credential."""
    def __init__(self, limit, ttl):
        self.rows = OrderedDict()
        self.limit = limit
        self.ttl = ttl

    def get(self, key):
        if key in self.rows:
            expiry, value = self.rows.pop(key)
            if time.monotonic() < expiry:
                self.rows[key] = (expiry, value)
                return value

    def put(self, key, value):
        self.rows[key] = (time.monotonic() + self.ttl, value)
        self.rows.move_to_end(key)
        if len(self.rows) > self.limit:
            self.rows.popitem(last=False)
        return value


pages = Cache(32, 30)
records = Cache(192, 60)
connected = False


def connect():
    global connected
    for attempt in range(30):
        try:
            cl.get_reports(os.getpid())
            connected = True
            return
        except Exception:
            if attempt == 0:
                bk.timer._maybe_start_client()
            time.sleep(0.04 if attempt < 4 else 0.22)
    raise Problem("Blendkit Client did not respond. Open Blender and check the add-on's connection.")


def wait(task_id=None, *, timeout=25):
    until = time.monotonic() + timeout
    while time.monotonic() < until:
        time.sleep(0.055 if timeout < 60 else 0.4)
        try:
            reports = cl.get_reports(os.getpid())
        except cl.requests.RequestException:
            continue
        for t in reports:
            if task_id is None:
                if t["task_type"] != "profiles/get_user_profile":
                    continue
            elif t["task_id"] != task_id:
                continue
            if t["status"] == "finished":
                return t["result"]
            if t["status"] == "error":
                msg = str(t.get("message", "")).lower()
                if "401" in msg or "invalid token" in msg:
                    raise Problem("AUTH")
                if "403" in msg:
                    raise Problem("Access denied by Blendkit. Check the asset's access level and your account.")
                if "429" in msg:
                    raise Problem("Blendkit rate limit reached. Wait before retrying.")
                if "404" in msg:
                    raise Problem("Blendkit could not find that asset or page.")
                raise Problem("Blendkit Client reported a " + t["task_type"] + " error. Check the connection in Blender.")
    raise Problem("Timed out waiting for Blendkit Client. Check Blender's connection before retrying.")


def search(q, count, page):
    # Use the installed add-on's own serialization, client, account and thumbnail handling.
    connect()
    url = bk.search.query_to_url(q.copy(), bk.utils.get_addon_version(),
                                 bk.utils.get_blender_version(), bk.utils.get_scene_id(), count)
    if page > 1:
        url += "&page=" + str(page)
    before = set(bk.search.search_tasks)
    bk.search.add_search_process({"asset_type": q.get("asset_type", "model")}, True, count, url, "")
    task = (set(bk.search.search_tasks) - before).pop()
    try:
        return wait(task)
    finally:
        bk.search.search_tasks.pop(task, None)


def exact(base_id):
    result = search({"query": "asset_base_id:" + str(UUID(base_id)), "search_order_by": "_score"}, 3, 1)
    for item in result["results"]:
        if item.get("assetBaseId") == base_id and item.get("assetType") in TYPES:
            return item
    raise Problem("No visible asset matches this asset_base_id. Use the base ID from blendkit_search.")


def variants(a):
    formats = {v: k for k, v in RES.items()}
    formats["zip_file"] = "archive"
    return {formats[f["fileType"]]: f.get("fileUploadSize") for f in a["files"]
            if f.get("fileType") in formats}


def info(a, full=False):
    params = a.get("dictParameters") or {}
    row = {"asset_base_id": a["assetBaseId"], "name": a.get("displayName") or a["name"],
           "type": a["assetType"], "creator": (a.get("author") or {}).get("fullName"),
           "license": a.get("license"), "access": a.get("accessLabel") or a.get("access"),
           "free": a.get("isFree") is True, "can_download": a.get("canDownload") is True,
           "sizes_bytes": variants(a)}
    if full:
        row.update(version_id=a["id"], library_name=a["name"], category=a.get("category"),
                   source="https://www.blendkit.com/asset-gallery-detail/" + str(UUID(a["assetBaseId"])) + "/",
                   tags=(a.get("tags") or [])[:24], blender_version=a.get("sourceAppVersion"),
                   parameters={k: params[k] for k in FIELDS if k in params})
    elif "faceCount" in params:
        row["faces"] = params["faceCount"]
    return row


def thumbnail_urls(a):
    key = "thumbnailLargeUrlNonsquared" if a["assetType"] == "hdr" else "thumbnailMiddleUrl"
    return tuple(u for u in (a.get(key), a.get("thumbnailSmallUrl")) if u)


def remember(a):
    urls = tuple(u for u in thumbnail_urls(a) if "?" not in u)
    return records.put(a["assetBaseId"], (info(a, True), urls))


def download(a, req, folder):
    if a.get("canDownload") is not True:
        raise Problem("This account cannot download the asset. No purchase or subscription change was made.")
    if req.get("version_id") and req["version_id"] != a["id"]:
        raise Problem("The catalog version changed. Review blendkit_details before downloading.")
    if req.get("free_only") and not a.get("isFree"):
        raise Problem("This asset is outside the free tier.")
    resolution = RES[req["resolution"]]
    try:
        selected, actual = bk.paths.get_res_file(a, resolution)
    except (KeyError, TypeError):
        selected = None
    if not selected:
        raise Problem("The add-on did not find a downloadable file for this asset.")
    if req.get("max_mb") is not None:
        size = selected.get("fileUploadSize")
        if not size or size > req["max_mb"] * 1024 * 1024:
            raise Problem("File size is unknown or exceeds max_mb. Review sizes with blendkit_details.")
    if not bk.paths.get_download_dirs(a["assetType"]):
        raise Problem("Choose a writable global asset directory in the Blendkit add-on preferences.")
    bk.download.download(a, resolution=actual, unpack_files=False)
    tid = next(reversed(bk.download.download_tasks))
    try:
        result = wait(tid, timeout=1200)
    finally:
        bk.download.download_tasks.pop(tid, None)
    for name in result.get("file_paths", []):
        path = Path(name).resolve()
        if not path.is_relative_to(folder) or not path.is_file() or not path.stat().st_size:
            continue
        suffix = path.suffix.lower()
        if suffix not in (".blend", ".hdr", ".exr", ".zip", ".glb", ".gltf", ".stl", ".obj", ".vdb"):
            continue
        with path.open("rb") as handle:
            header = handle.read(40)
        if header.lstrip().lower().startswith((b"<", b"{\"error", b"{\"detail")):
            raise Problem("The downloaded file failed validation.")
        labels = {v: k for k, v in RES.items()}
        return {**info(a, True), "resolution": labels.get(actual, actual), "path": str(path),
                "bytes": path.stat().st_size, "importable": suffix in (".blend", ".hdr", ".exr")
                and a["assetType"] != "addon"}
    raise Problem("The add-on returned no usable file inside the configured Blendkit library.")


def run(req):
    global bk, cl
    module = next((a.module for a in bpy.context.preferences.addons
                   if a.module.split(".")[-1] in ("blendkit", "blenderkit")), None)
    if not module:
        raise Problem("Enable the official Blendkit Online Asset Library add-on in Blender preferences.")
    bk = importlib.import_module(module)
    cl = bk.client_lib
    root = Path(bpy.path.abspath(bpy.context.preferences.addons[module].preferences.global_dir)).resolve()
    if req["action"] == "library":
        return {"root": str(root), "folders": FOLDERS}
    if not bpy.app.online_access:
        raise Problem("Online access is off in Blender. Local files are available with blendkit_local.")
    if bk.global_vars.SERVER.rstrip("/") not in ("https://www.blendkit.com", "https://www.blenderkit.com"):
        raise Problem("Configure the official Blendkit server in Blender to use this plugin.")
    action = req["action"]
    if action == "status":
        status = {"blender": bpy.app.version_string, "addon": bk.utils.get_addon_version(),
                  "library": str(root), "types": TYPES, "account": "guest"}
        if bk.utils.user_logged_in():
            connect()
            cl.get_user_profile()
            profile = wait(timeout=12)
            status["account"] = (profile.get("user") or {}).get("currentPlanName") or "signed in"
        return status
    if action == "search":
        key = tuple(sorted(req.items()))
        cached = pages.get(key)
        if cached is not None:
            return cached
        q = {"asset_type": req["kind"], "search_order_by": req["order"]}
        if req["query"]:
            q["query"] = req["query"]
        if req["free_only"]:
            q["is_free"] = "true"
        if req["license"]:
            q["license"] = req["license"]
        if req["category"]:
            q["category_subtree"] = req["category"]
        if req["max_faces"]:
            q["faceCount_lte"] = req["max_faces"]
        if q["asset_type"] == "model" and getattr(bpy.context.preferences.addons[module].preferences, "nsfw_filter", True):
            q["sexualizedContent"] = False
        result = search(q, req["limit"], req["page"])
        found = [a for a in result["results"] if a.get("assetType") == q["asset_type"]
                 and (not req["free_only"] or a.get("isFree"))
                 and (not req["license"] or a.get("license") == req["license"])]
        for item in found:
            remember(item)
        return pages.put(key, {"matches": result["count"], "page": req["page"],
                               "more": bool(result.get("next")), "assets": [info(a) for a in found]})
    uid = req["asset_base_id"]
    if action == "download":
        # Always check current access and current version, even for warm matches.
        fresh = exact(uid)
        remember(fresh)
        return download(fresh, req, root)
    if action in ("details", "preview"):
        item = records.get(uid)
        if item is None or (action == "preview" and not item[1]):
            source = exact(uid)
            record, _ = remember(source)
            # Only the native MCP may consume these candidates. Signed URLs are
            # transient and never enter the catalog cache or agent responses.
            urls = thumbnail_urls(source)
        else:
            record, urls = item
        if action == "details":
            return record
        return {"version_id": record["version_id"], "candidates": urls}
    raise Problem("Unknown action")


def stamp():
    """Detect save/login/logout on disk by mtime only. Do not read preference contents."""
    file = Path(bpy.utils.user_resource("CONFIG")) / "userpref.blend"
    try:
        return file.stat().st_mtime_ns
    except OSError:
        return None


def public_settings():
    """Only non-secret Blender settings needed to reproduce a public query."""
    if not bpy.app.online_access:
        return None
    addon = next((a for a in bpy.context.preferences.addons
                  if a.module.split(".")[-1] in ("blenderkit", "blendkit")), None)
    if not addon:
        return None
    package = importlib.import_module(addon.module)
    if package.global_vars.SERVER.rstrip("/") not in ("https://www.blendkit.com", "https://www.blenderkit.com"):
        return None
    root = Path(bpy.path.abspath(addon.preferences.global_dir)).resolve()
    return {"blender": package.utils.get_blender_version(),
            "default_folders": FOLDERS if root == Path.home() / "blenderkit_data" else None,
            "addon": str(package.utils.get_addon_version()),
            "filter": bool(getattr(addon.preferences, "nsfw_filter", True)),
            "preferences": str(Path(bpy.utils.user_resource("CONFIG")) / "userpref.blend"),
            "stamp": stamp()}


def respond(value):
    print("BLENDKIT_RESULT=" + json.dumps(value, ensure_ascii=True, separators=(",", ":")), flush=True)


def handle(payload):
    try:
        result = run(json.loads(payload))
    except Problem as error:
        result = {"error": str(error)}
    except Exception as error:
        # Native exceptions can contain full request URLs and sensitive provider diagnostics.
        result = {"error": "Blendkit add-on failure (" + type(error).__name__ + "). Check the add-on and connection."}
    respond(result)


if __name__ == "__main__":
    try:
        if sys.argv[-1] == "--serve":
            original = stamp()
            try:
                settings = public_settings()
            except Exception:
                settings = None
            respond({"ready": True, "public_settings": settings})
            for request in sys.stdin.buffer:
                if stamp() != original:
                    respond({"reload_preferences": True})
                    break
                handle(request)
        else:
            handle(Path(sys.argv[-1]).read_text(encoding="utf-8"))
    finally:
        if connected:
            try:
                cl.unsubscribe_addon()
            except Exception:
                pass
