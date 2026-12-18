# Asset Bridge for Blendkit

**Windows x64 · v2.2.1 · 10 MCP tools**

[Cursor ZIP](https://github.com/VibelessCode/blendkit-mcp/releases/download/v2.2.1/Blendkit-Cursor.zip) · [Claude Code](#claude-code) · [Claude Desktop](https://github.com/VibelessCode/blendkit-mcp/releases/download/v2.2.1/Blendkit-Desktop.mcpb) · [Codex ZIP](https://github.com/VibelessCode/blendkit-mcp/releases/download/v2.2.1/Blendkit-Plugin.zip) · [Benchmarks](benchmarks/README.md)

This independent local plugin uses the official [Blendkit](https://www.blendkit.com/) Blender add-on. It searches the full catalog by default, including Full Plan assets covered by your subscription. Downloads respect the signed-in account's access. The plugin cannot purchase assets or change subscriptions.

## Try it

Once installed, mention Blendkit in a new conversation.

> Find three weathered copper materials, compare their previews and apply the best one to the vase in a copy of my Blender file. Use a 2K daylight HDRI from my Full Plan.

Use `blendkit_status` to check account access. To work on a saved project without touching the original, use `blendkit_build`. To edit an open scene, choose its process with `blendkit_instances` and use `blendkit_import_live`. Live edits stay unsaved. Live import requires a running `rust-blender-mcp` bridge. Add-on archives stay unopened.

## Install on Windows

Enable online access and the official Blendkit add-on in Blender, then sign in there. Set `BLENDER_PATH` only if Blender is outside the usual location. Blender runs the helper scripts with its built-in Python. All four integrations use the same native Rust server. No separate Python or Rust installation is needed. Choose one setup per client to avoid duplicate tools.

### Cursor

1. Download [Blendkit-Cursor.zip](https://github.com/VibelessCode/blendkit-mcp/releases/download/v2.2.1/Blendkit-Cursor.zip). Extract it and copy the enclosed `blendkit-mcp` folder into `%USERPROFILE%\.cursor\plugins\local`. Create the parent folders if necessary.
2. Check that `%USERPROFILE%\.cursor\plugins\local\blendkit-mcp\.cursor-plugin\plugin.json` exists. Keep `mcp.json` and the `plugins` folder together at the same level as `.cursor-plugin`.
3. Reload the Cursor window, enable the local MCP server if prompted and check for **10 tools**. Local imports must be allowed by your organization. See [Cursor's local plugin instructions](https://cursor.com/docs/plugins).

### Claude Code

Run this command in PowerShell with a current Claude Code CLI.

```powershell
claude plugin install blendkit --marketplace VibelessCode/blendkit-mcp
```

Alternatively, in Claude Code use `/plugin install blendkit --marketplace VibelessCode/blendkit-mcp`. Restart the session. Check `/mcp` for the connected server and use `/blendkit:blendkit` to invoke the skill. The [marketplace](.claude-plugin/marketplace.json) is hosted in this repository. See [Claude Code's plugin documentation](https://code.claude.com/docs/en/plugin-marketplaces).

### Claude Desktop

Download [Blendkit-Desktop.mcpb](https://github.com/VibelessCode/blendkit-mcp/releases/download/v2.2.1/Blendkit-Desktop.mcpb) and keep it packaged. In [Claude Desktop settings](https://support.claude.com/en/articles/10949351-getting-started-with-local-mcp-servers-on-claude-desktop), open **Desktop app → Extensions → Manage → Advanced settings → Install Extension** and select the file. Older versions list **Extensions** directly in Settings. This unsigned local extension provides the 10 MCP tools. The skill commands belong to Claude Code. Your organization may restrict local extensions.

To check the installation, ask “Find three copper materials in Blendkit and show their previews.” The [release assets](https://github.com/VibelessCode/blendkit-mcp/releases/tag/v2.2.1) include SHA-256 digests for each download. To rebuild the Desktop bundle from the current repository, run `./desktop/pack.ps1` in PowerShell. The file goes into `desktop/dist/`.

### Codex

Extract the [Codex ZIP](https://github.com/VibelessCode/blendkit-mcp/releases/download/v2.2.1/Blendkit-Plugin.zip) into a permanent directory. In PowerShell, open the extracted directory containing this README. If the Local Studio marketplace is already registered at this location, skip the first command.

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

![Blendkit median first search fell from 3,328.94 ms to 167.96 ms after settings verification](benchmarks/first-search.png)

[Per-query timings, Codex calls and earlier Python and Rust builds](benchmarks/README.md) · [Raw first-search data](benchmarks/first-search.json)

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
