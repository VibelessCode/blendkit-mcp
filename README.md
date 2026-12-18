# Asset Bridge for Blendkit

**[Download v2.2.1 for Windows x64](https://github.com/VibelessCode/blendkit-mcp/releases/download/v2.2.1/Blendkit-Plugin.zip)** · [Release notes and checksum](https://github.com/VibelessCode/blendkit-mcp/releases/tag/v2.2.1)

This independent local Codex plugin uses the official [Blendkit](https://www.blendkit.com/) Blender add-on. It searches the full catalog by default, including Full Plan assets covered by your subscription. Downloads respect the signed-in account's access. The plugin cannot purchase assets or change subscriptions.

## Try it

In a new Codex conversation, select **Asset Bridge for Blendkit** or mention Blendkit in your request.

> Find three weathered copper materials, compare their previews and apply the best one to the vase in a copy of my Blender file. Use a 2K daylight HDRI from my Full Plan.

Use `blendkit_status` to check account access. To work on a saved project without touching the original, use `blendkit_build`. To edit an open scene, choose its process with `blendkit_instances` and use `blendkit_import_live`. Live edits stay unsaved. Live import requires a running `rust-blender-mcp` bridge. Add-on archives stay unopened.

## Install on Windows

The ZIP includes a native Rust MCP server for Windows x64. Use a current Codex CLI and Blender with online access and the official Blendkit add-on enabled. Sign in within Blender. Set `BLENDER_PATH` only if Blender is outside the usual location. Blender runs the add-on and scene helper scripts in its built-in Python environment. No separate Python, uv or Rust installation is needed to run this package.

Extract the ZIP into a permanent directory. In PowerShell, open the extracted directory containing this README. If the Local Studio marketplace is already registered at this location, skip the first command.

```powershell
codex plugin marketplace add .
codex plugin add blendkit@local-studio
codex plugin list --marketplace local-studio
```

Start a new conversation. If the plugin list is stale, restart the desktop app. See [OpenAI's local plugin instructions](https://developers.openai.com/plugins/build/plugins) for marketplace details.

### Optional rebuild

The `native` directory contains the Rust source, frozen tool schemas and locked Cargo dependencies. With the Windows MSVC Rust toolchain and C++ build tools installed, run `./native/build.ps1` from the extracted directory. The script writes the executable to `plugins/blendkit/bin`. The supplied release was built with Rust 1.100.1.

## Storage and access

Blendkit stores downloads in its configured global library. Project copies go to `~/Blendkit Studio/Projects` and download metadata goes to `~/Blendkit Studio/Receipts`. Set `BLENDKIT_AGENT_DATA` to relocate those two folders. The MCP server uses local standard input and output. Search, preview and download requests contact Blendkit. The add-on handles sign-in. On Windows it can renew an expired session through a short Blender startup if no Blender is running.

## Performance

Version 2.2.1 can search the public catalog across all access levels directly from Rust. The first use on a new PC and changes to Blender preferences require Blender to confirm its settings. Running `blendkit_status` performs that check. The plugin keeps only the Blender version, add-on version, content filter setting, default folder names when applicable, and the executable and preferences paths with their modification times in `%LOCALAPPDATA%\Blendkit Studio\catalog-profile-v1.json`. It never reads the contents of the preferences file or stores a login token. Custom server or configuration overrides use the add-on directly.

A public result with `can_download` set to `null` still belongs on the shortlist. Inspect `blendkit_details` for signed-in access or choose `verified_access=true` in search for account-specific results and private assets. Account-dependent results start Blender in the background. A permission check may still wait for Blender to finish starting. Downloads always check the current account and selected version through the official add-on.

Search pages stay in memory for 30 seconds. Public previews and free asset details use the returned metadata immediately. Direct asset ID lookups can also use public metadata. The default local library can be listed without opening Blender. Build and import operations always confirm the configured library through Blender. The worker closes after 90 seconds of inactivity and sends no idle requests.

### First search measurements

Five searches in new MCP processes covered materials, HDRIs and models, with six results per request. In the Windows test, the previous 2.1.0 release took a median 3.33 seconds. The new public catalog path took 168 ms, after the initial settings check. All 30 asset IDs matched the signed-in results. Network and machine load affect timings.

### Previous releases

The following timings came from the same sequence of calls through a local MCP client on Windows. The first search included Blender startup. Repeated calls used the same queries, and the three new searches used different keywords.

| Operation | 1.0.2 | 1.1.0 | 2.1.0 Rust |
| --- | ---: | ---: | ---: |
| First material search | 4.68 s | 3.40 s | 3.42 s |
| Repeat that search | 4.60 s | 3 ms | 1.18 ms |
| Repeat asset details | 4.69 s | 3 ms | 0.88 ms |
| Repeat preview | 4.68 s | 5 ms | 3.08 ms |
| Repeat local listing | 14 ms | 3 ms | 1.22 ms |
| Three new searches, each | 4.49–4.78 s | 228–275 ms | 212–784 ms |

For the same four material previews, the first parallel batch took 287 ms in version 2.1.0, down from 1.15 seconds with the earlier serial Blender fetcher. Repeating all four from memory took 13 ms.

## Verification and credits

Tested on Windows with Blender 5.3, Blendkit 3.21.9 and a Full Plan account. All eight catalog types returned search results. A model, material and HDRI were downloaded, imported live and rendered in a separate saved project. A Full Plan HDRI was downloaded and applied to a project copy. Local Blender fixtures covered importing scenes, brushes, geometry node groups and printables. Individual catalog items may have different dependencies or licensing. Check the [Blendkit terms](https://www.blendkit.com/terms-and-conditions-2026/) before distribution.

![Blender render of two striped vases in daylight](plugins/blendkit/assets/daylight.png)

The render combines [Ceramic Vases](https://www.blendkit.com/asset-gallery-detail/356d831e-ade8-4c3e-a842-45eb94ded335/) by Egemen Yurtseven, [Hammered Copper](https://www.blendkit.com/asset-gallery-detail/1196c3a4-d79a-4690-87aa-ef4b9ce85862/) by Vaishakh Vinod and [Diffuse Daylight Sky](https://www.blendkit.com/asset-gallery-detail/1a2760d5-a12e-442d-bf4a-0821e509635a/) by antoine f. The studio lighting test used [White Light Tunnel Studio](https://www.blendkit.com/asset-gallery-detail/765f9ff8-fbbd-4815-8cf7-645048f2df73/) by Paco Salas. All four assets are listed as royalty-free. The ZIP includes the rendered preview and excludes the original asset files.

The Blendkit wordmark belongs to Blender Kit s.r.o. and appears here for identification. The official [press kit](https://www.blendkit.com/press-kit/) includes its [usage guidelines](plugins/blendkit/assets/Logo%20usage%20guidelines.pdf).

[<img src="plugins/blendkit/assets/blendkit-logo-color-black.png" width="140" alt="Blendkit">](https://www.blendkit.com/)
