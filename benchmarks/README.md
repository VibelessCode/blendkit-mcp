# Blendkit benchmarks

The median first search fell from **3,328.94 ms** to **167.96 ms** across five queries. That is a **95.0% reduction** after Blender has verified the local settings.

## First search in a new process

| Query | Type | 2.1.0 add-on (ms) | 2.2.1 public catalog (ms) | Shared IDs |
| --- | --- | ---: | ---: | ---: |
| copper | material | 3,629.49 | 162.95 | 6/6 |
| daylight | hdr | 3,242.28 | 148.28 | 6/6 |
| hammered copper | material | 3,321.51 | 167.96 | 6/6 |
| granite rock | model | 3,605.30 | 240.15 | 6/6 |
| bronze | material | 3,328.94 | 178.77 | 6/6 |
| **Median** | | **3,328.94** | **167.96** | **30/30 total** |

[Download the five paired observations](first-search.json). Each request asked for six assets. For each query the test launched one server per version and alternated which version ran first. Timing began after MCP initialization and covered the first tool call through receipt of the JSON-RPC reply. The add-on path includes starting Blender. The public path used previously verified settings with Blender 5.3, Blendkit 3.21.9 and a Full Plan account. A new installation or changed settings can still require that startup.

The test compared sets of asset IDs within each query. Matching IDs say nothing about order or entitlement. The public search can return unknown access. Downloads still use the signed-in add-on.

## Tool calls through Codex

[Codex timing data](codex.json) show a separate run through the local Codex app server. One session per version ran a copper material search with six results, Hammered Copper details and preview, then a six-item local listing. Each operation ran 11 times in sequence. “First” is the first call of that operation in the session. “Repeat” is the median of its next ten calls.

| Tool (ms) | 2.1.0 first | 2.1.0 repeat | 2.2.1 first | 2.2.1 repeat |
| --- | ---: | ---: | ---: | ---: |
| Search | 3,477.39 | 0.98 | 164.07 | 0.74 |
| Details | 237.35 | 0.90 | 87.95 | 0.62 |
| Preview | 165.84 | 4.34 | 98.80 | 4.24 |
| Local listing | 6.71 | 1.32 | 7.12 | 0.84 |

The direct test and the Codex run have different timing boundaries. Neither measures model response time or the Cursor or Claude interface. These are small samples from one Windows x64 setup. Network conditions, account settings, cache state and server load can change the results.

## Earlier Python and Rust builds

[Historical measurements](history.json) contain the original single-call timings in milliseconds behind the [release comparison](../README.md#previous-releases). The same local MCP client ran an initial call, a repeat, then other queries. The first material search in each build included Blender startup. Both caching and the way the plugin invoked Blender changed across versions, so the timings cannot isolate language overhead.

For a separate batch of four previews, the first fetch took 1,149.9 ms with the serial 2.0.0 implementation and 287.0 ms with the parallel 2.1.0 implementation. The repeat took 12.8 ms and 13.1 ms respectively. The JSON separates these batches from individual operations.
