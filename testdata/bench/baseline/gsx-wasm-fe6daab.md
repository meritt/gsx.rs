gsx Wasm fe6daabae7814e6040992b36bc148d10bfd5690e, 2026-12-13

darwin 27.2.0 arm64, CPU Apple M1 Pro, available parallelism 10

Profile wasm, rustc 1.100.1 (20ddd0171 2026-11-25), cargo 1.100.1 (3acc79c0c 2026-11-05), Node.js v26.13.1, V8 14.6.202.34-node.40, wasm-bindgen 0.2.130, Binaryen 134

| File | SHA-256 |
| --- | --- |
| cases.json | 9e4a7c97be8fa1738d33a3c3826ac2874a5ee53be594c1646cffc9e0ad793580 |
| typical.jsonl | 6365bc88bdafebb5781af0e18c2efa9467bc753b39f5fd9d1abc294cdd9c89d1 |
| package.json | 575dac1b686f78d95e8eaad01542dbad468c0a9ab981f1eec0c44912b18f71d2 |
| gsx.js | 010898f286eb4a31c4bf762fc64113f0cc0e7f15c9a549ba19ad92851663685f |
| gsx.wasm | a4c93bd4b99d109b8dad2765667dcc62805c0234947f960f4ad8f3681cbc001a |
| bench.mjs | 58a04e1de0c60687d2346ef14a2d8d7a7a2c0801059acc33f324237b6490e819 |
| npm archive | 6e48312d5ac51a098044d0d5aa3f27f9ac7ff6992cd6fb77aad7bc4d8fcdb650 |

gsx.wasm: 930393 bytes, 375608 in gzip -9, budget 376000, 392 bytes remaining.

Each series uses the zero-based p95 index floor(0.95 × n). With up to 20 observations this selects the maximum (max). A lower index can tie the maximum before rounding (tied max). Use longer series to assess tail latency.

Cold start

| Observation | n | Median, ms | p95, ms |
| --- | ---: | ---: | ---: |
| One import and load in a fresh Node process | 5 | 4.47 | 4.88 (max) |
| First JS parse in a fresh Node process | 5 | 4.61 | 4.89 (max) |

Node maxRSS is the child process RSS high-water mark in KiB. Delta is its increase across one parse pass or the first API call after loading. It does not measure retained memory.

Installed Wasm lifetime

Short and large inputs are basic.unicode (44 UTF-16 units) and long-128k (130587 UTF-16 units). Each row starts in a new process, imports once and compiles the installed asset once. Fresh calls load(module) before every parse. Reused keeps one API across all cycles. Only calls on the reused instance after warm-up count as warmed. Release discards each result before sampling. Retain keeps all results until the last cycle ends.

Times in ms. Startup and the first short parse are single observations. Later columns show medians for cycles 3 through 8. Every fresh parse is the first on its instance.

| Instance | Results | Import | Resolve + read | Compile | First load | First short | Later load | Short | Large | Short again |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| fresh | release | 1.49 | 0.18 | 1.29 | 0.87 | 3.53 | 0.20 | 0.07 | 34.9 | 0.08 |
| reused | release | 1.57 | 0.20 | 1.31 | 0.79 | 3.58 | - | 0.05 | 33.9 | 0.07 |
| fresh | retain (24) | 1.52 | 0.19 | 1.41 | 0.85 | 3.68 | 0.23 | 0.08 | 35.7 | 0.08 |
| reused | retain (24) | 1.52 | 0.19 | 1.29 | 0.85 | 3.62 | - | 0.08 | 34.2 | 0.08 |

A separate process repeats each run with the in-process V8 inspector. Linear memory is buffer capacity in step order. It is unavailable unless exactly one WebAssembly.Memory is visible with the API held and none before loading or after release. Live Wasm allocation sizes are unavailable.

| Instance | Results | Linear bytes, first short / large / short | Linear bytes, last short / large / short |
| --- | --- | ---: | ---: |
| fresh | release | 1441792 / 18153472 / 1441792 | 1441792 / 18153472 / 1441792 |
| reused | release | 1441792 / 18153472 / 18153472 | 18153472 / 18153472 / 18153472 |
| fresh | retain (24) | 1441792 / 18153472 / 1441792 | 1441792 / 18153472 / 1441792 |
| reused | retain (24) | 1441792 / 18153472 / 18153472 | 18153472 / 18153472 / 18153472 |

After an event loop turn and forced GC, RSS and maxRSS cover the process. Heap used and total cover V8. Cleared drops caller results with the last API still held. Dropped also releases that API. The ESM stays cached. Capacity and peak RSS do not establish object lifetime.

MiB after compilation, after the final short parse in each cycle, then after clearing results and dropping the API. JSON includes every step.

| Instance | Results | Metric | Ready | Successive cycles | Cleared | Dropped |
| --- | --- | --- | ---: | --- | ---: | ---: |
| fresh | release | RSS | 62.4 | 92.3, 92.6, 107.1, 94.2, 94.3, 94.3, 94.4, 94.4 | 94.4 | 94.0 |
| fresh | release | Peak RSS | 62.4 | 105.2, 105.5, 107.1, 107.4, 107.4, 107.4, 107.4, 107.4 | 107.4 | 107.4 |
| fresh | release | JS heap used | 5.3 | 5.4, 5.4, 5.5, 5.5, 5.5, 5.5, 5.5, 5.5 | 5.5 | 5.4 |
| fresh | release | JS heap total | 7.4 | 14.1, 15.6, 17.4, 17.4, 17.4, 17.4, 17.4, 17.4 | 17.4 | 17.4 |
| reused | release | RSS | 63.0 | 104.9, 105.7, 106.3, 106.3, 106.3, 106.4, 106.4, 106.4 | 106.4 | 93.5 |
| reused | release | Peak RSS | 63.0 | 104.9, 105.7, 106.3, 106.3, 106.3, 106.4, 106.4, 106.4 | 106.4 | 106.4 |
| reused | release | JS heap used | 5.3 | 5.4, 5.4, 5.5, 5.5, 5.5, 5.5, 5.5, 5.5 | 5.5 | 5.4 |
| reused | release | JS heap total | 7.4 | 13.6, 15.4, 16.6, 16.6, 16.6, 16.6, 16.6, 16.6 | 16.6 | 16.6 |
| fresh | retain (24) | RSS | 62.2 | 107.9, 97.1, 100.2, 105.6, 111.2, 116.8, 122.6, 128.4 | 128.5 | 128.1 |
| fresh | retain (24) | Peak RSS | 62.2 | 107.9, 110.0, 113.2, 118.6, 124.1, 129.8, 135.5, 141.4 | 141.4 | 141.4 |
| fresh | retain (24) | JS heap used | 5.3 | 10.6, 15.8, 21.1, 26.3, 31.5, 36.7, 42.0, 47.2 | 5.5 | 5.4 |
| fresh | retain (24) | JS heap total | 7.4 | 17.6, 19.9, 22.6, 28.1, 33.6, 38.9, 44.4, 49.6 | 10.4 | 6.6 |
| reused | retain (24) | RSS | 62.4 | 107.3, 109.1, 111.9, 117.4, 122.9, 128.5, 133.9, 139.6 | 139.6 | 126.7 |
| reused | retain (24) | Peak RSS | 62.4 | 107.3, 109.1, 112.0, 117.5, 122.9, 128.5, 133.9, 139.6 | 139.6 | 139.6 |
| reused | retain (24) | JS heap used | 5.3 | 10.9, 15.9, 21.1, 26.3, 31.5, 36.8, 42.0, 47.2 | 5.5 | 5.4 |
| reused | retain (24) | JS heap total | 7.4 | 17.6, 19.4, 22.1, 27.4, 32.6, 37.9, 43.4, 48.6 | 10.9 | 6.9 |

Installed @meritt/gsx-wasm

Case names describe projection. Serialization uses the same input without a target. Wire bytes count the raw JSON envelope in UTF-8. Text bytes count the serialized string or emitted fields across all parts, counting the first part once.

| Case | Source | Target | Facts | Input bytes | Serialize wire / text bytes | Project wire / text bytes | Emitted / limit per part | Change |
| --- | --- | --- | --- | ---: | ---: | ---: | --- | --- |
| normal | basic.unicode | bluesky-entities | {} | 52 | 69 / 52 | 312 / 52 | 43/300 graphemes, 52/3000 utf8-bytes | none |
| exact | rich.boundary.text-300 | bluesky-entities | {} | 300 | 317 / 300 | 562 / 300 | 300/300 graphemes, 300/3000 utf8-bytes | none |
| one-over | rich.boundary.text-301 | bluesky-entities | {} | 301 | 318 / 301 | 744 / 298 | 296/300 graphemes, 298/3000 utf8-bytes | text_truncated from 301 graphemes |
| far-over | rich.boundary.text-12000 | bluesky-entities | {} | 12000 | 12017 / 12000 | 751 / 301 | 299/300 graphemes, 301/3000 utf8-bytes | text_truncated from 12000 graphemes |
| caption | rich.boundary.text-1025 | telegram-html | {"media":"image","mediaCount":1} | 1025 | 1042 / 1025 | 1415 / 1023 | 1021/1024 code-points | text_truncated from 1025 code-points |
| thread | rich.boundary.text-2000 | bluesky-entities | {"overflow":"thread"} | 2000 | 2017 / 2000 | 4557 / 1994 | 286/300 graphemes, 286/3000 utf8-bytes<br>297/300 graphemes, 297/3000 utf8-bytes<br>286/300 graphemes, 286/3000 utf8-bytes<br>297/300 graphemes, 297/3000 utf8-bytes<br>286/300 graphemes, 286/3000 utf8-bytes<br>297/300 graphemes, 297/3000 utf8-bytes<br>245/300 graphemes, 245/3000 utf8-bytes | text_threaded |

Each method starts in fresh Node processes. The first process continues after its first call. Each warmed series excludes 5 warm-up calls and a forced GC, then samples 3 to 100 calls with a 500 ms budget.

Cells show median / p95 in ms (n observations). Typed calls include decoding. Decode times JSON.parse alone on the string returned by the raw method. JSON includes individual samples and first-call RSS.

| Case | Method | Import + load | First call | Warmed call | Decode |
| --- | --- | ---: | ---: | ---: | ---: |
| normal | serializeJSON | 4.29 / 4.42 (max) (n=5) | 3.79 / 3.89 (max) (n=5) | 0.02 / 0.04 (n=100) | 0.000250 / 0.001000 (n=100) |
| normal | serialize | 4.21 / 4.24 (max) (n=5) | 3.77 / 3.84 (max) (n=5) | 0.02 / 0.04 (n=100) | - |
| normal | projectJSON | 4.33 / 4.47 (max) (n=5) | 6.23 / 6.29 (max) (n=5) | 0.02 / 0.04 (n=100) | 0.001250 / 0.002916 (n=100) |
| normal | project | 4.27 / 4.66 (max) (n=5) | 6.18 / 6.26 (max) (n=5) | 0.02 / 0.05 (n=100) | - |
| exact | serializeJSON | 4.30 / 4.52 (max) (n=5) | 3.73 / 3.82 (max) (n=5) | 0.05 / 0.06 (n=100) | 0.000375 / 0.001041 (n=100) |
| exact | serialize | 4.33 / 4.36 (max) (n=5) | 3.77 / 3.81 (max) (n=5) | 0.05 / 0.07 (n=100) | - |
| exact | projectJSON | 4.24 / 4.45 (max) (n=5) | 6.11 / 6.26 (max) (n=5) | 0.03 / 0.06 (n=100) | 0.001209 / 0.002417 (n=100) |
| exact | project | 4.36 / 4.67 (max) (n=5) | 6.11 / 6.30 (max) (n=5) | 0.04 / 0.05 (n=100) | - |
| one-over | serializeJSON | 4.44 / 4.48 (max) (n=5) | 3.78 / 3.80 (max) (n=5) | 0.05 / 0.06 (n=100) | 0.000375 / 0.001000 (n=100) |
| one-over | serialize | 4.19 / 4.32 (max) (n=5) | 3.79 / 3.83 (max) (n=5) | 0.05 / 0.07 (n=100) | - |
| one-over | projectJSON | 4.17 / 4.40 (max) (n=5) | 6.92 / 7.05 (max) (n=5) | 0.05 / 0.08 (n=100) | 0.002083 / 0.003459 (n=100) |
| one-over | project | 4.25 / 4.34 (max) (n=5) | 6.96 / 7.06 (max) (n=5) | 0.06 / 0.10 (n=100) | - |
| far-over | serializeJSON | 4.55 / 4.62 (max) (n=5) | 5.21 / 5.33 (max) (n=5) | 0.52 / 0.63 (n=100) | 0.004667 / 0.007416 (n=100) |
| far-over | serialize | 4.47 / 4.66 (max) (n=5) | 5.31 / 5.41 (max) (n=5) | 0.52 / 0.63 (n=100) | - |
| far-over | projectJSON | 4.33 / 4.60 (max) (n=5) | 8.20 / 8.41 (max) (n=5) | 0.35 / 0.54 (n=100) | 0.002041 / 0.003666 (n=100) |
| far-over | project | 4.38 / 4.67 (max) (n=5) | 8.19 / 8.27 (max) (n=5) | 0.35 / 0.54 (n=100) | - |
| caption | serializeJSON | 4.21 / 4.39 (max) (n=5) | 3.76 / 3.89 (max) (n=5) | 0.09 / 0.14 (n=100) | 0.000666 / 0.001125 (n=100) |
| caption | serialize | 4.25 / 4.34 (max) (n=5) | 3.87 / 3.94 (max) (n=5) | 0.09 / 0.14 (n=100) | - |
| caption | projectJSON | 4.28 / 4.46 (max) (n=5) | 6.88 / 6.94 (max) (n=5) | 0.07 / 0.10 (n=100) | 0.002250 / 0.003125 (n=100) |
| caption | project | 4.23 / 4.61 (max) (n=5) | 6.84 / 6.95 (max) (n=5) | 0.07 / 0.11 (n=100) | - |
| thread | serializeJSON | 4.41 / 4.48 (max) (n=5) | 3.90 / 3.91 (max) (n=5) | 0.12 / 0.22 (n=100) | 0.001000 / 0.001458 (n=100) |
| thread | serialize | 4.38 / 4.49 (max) (n=5) | 3.92 / 4.23 (max) (n=5) | 0.12 / 0.24 (n=100) | - |
| thread | projectJSON | 4.33 / 4.57 (max) (n=5) | 7.59 / 7.68 (max) (n=5) | 0.21 / 0.32 (n=100) | 0.008459 / 0.01 (n=100) |
| thread | project | 4.37 / 4.62 (max) (n=5) | 7.53 / 7.87 (max) (n=5) | 0.21 / 0.31 (n=100) | - |

| Case | UTF-16 units | Outcome | Observation | n | Parse median, ms | p95, ms | Peak RSS +MiB |
| --- | ---: | --- | --- | ---: | ---: | ---: | ---: |
| typical ×91 | 112952 | accepted | One JS pass over all documents | 100 | 3.24 (0.04 per document) | 3.72 | 10.9 |
| long-4k | 3857 | accepted | One JS parse call | 100 | 1.07 | 1.24 | 9.4 |
| long-32k | 32509 | accepted | One JS parse call | 59 | 8.43 | 8.95 | 19.5 |
| long-128k | 130587 | accepted | One JS parse call | 15 | 32.9 | 36.4 (max) | 39.5 |
| prose-128k | 131057 | accepted | One JS parse call | 100 | 3.39 | 3.49 | 9.5 |
| prose-256k | 262114 | accepted | One JS parse call | 65 | 7.76 | 7.97 | 15.1 |
| units | 262144 | accepted | One JS parse call | 100 | 2.55 | 2.67 | 9.0 |
| inline-depth | 67000 | accepted | One JS parse call | 21 | 23.9 | 24.5 | 32.6 |
| lines-text | 32766 | accepted | One JS parse call | 25 | 20.5 | 20.7 | 19.1 |
| lines-blank | 24573 | accepted | One JS parse call | 24 | 20.9 | 21.5 | 26.7 |
| lines-heading | 65532 | accepted | One JS parse call | 15 | 34.8 | 38.6 (max) | 45.4 |
| hard-breaks | 4093 | accepted | One JS parse call | 100 | 2.17 | 2.21 | 10.9 |
| emphasis-delimiters | 129086 | accepted | One JS parse call | 49 | 10.2 | 10.4 | 10.9 |
| label-starts | 120020 | accepted | One JS parse call | 46 | 11.1 | 11.2 | 13.2 |
| escapes | 12285 | accepted | One JS parse call | 89 | 5.62 | 6.00 | 17.4 |
| list-items | 32764 | accepted | One JS parse call | 15 | 34.7 | 37.6 (max) | 36.6 |
| container-depth | 128000 | accepted | One JS parse call | 17 | 29.5 | 35.6 (max) | 52.5 |
| table-cells | 27024 | accepted | One JS parse call | 39 | 12.9 | 13.5 | 28.9 |
| paired-highlight | 6138 | accepted | One JS parse call | 100 | 2.40 | 2.46 | 16.0 |
| paired-spoiler | 6138 | accepted | One JS parse call | 100 | 2.40 | 2.45 | 15.4 |
| math-literals | 6138 | accepted | One JS parse call | 100 | 1.04 | 1.10 | 12.4 |
| label-ends | 512 | accepted | One JS parse call | 100 | 0.01 | 0.01 | 1.2 |
| escaped-code-ticks | 16384 | accepted | One JS parse call | 76 | 6.59 | 6.81 | 18.0 |
| quote-paragraphs | 40955 | accepted | One JS parse call | 17 | 30.2 | 33.3 (max) | 35.4 |
| setext-headings | 32764 | accepted | One JS parse call | 17 | 30.2 | 30.9 (max) | 28.8 |
| nested-list-items | 40960 | accepted | One JS parse call | 13 | 39.4 | 40.5 (max) | 38.4 |
| html-block-opens | 40955 | accepted | One JS parse call | 37 | 13.8 | 14.1 | 20.5 |
| media-directive-line | 262140 | accepted | One JS parse call | 20 | 24.9 | 28.3 (max) | 42.0 |
| time-label-opens | 262144 | accepted | One JS parse call | 19 | 27.4 | 28.7 (max) | 25.9 |
| definition-references | 260933 | accepted | One JS parse call | 5 | 102 | 106 (max) | 63.7 |
| footnote-references | 261305 | accepted | One JS parse call | 6 | 91.1 | 92.4 (max) | 64.3 |
| label-normalization | 262110 | accepted | One JS parse call | 100 | 2.77 | 2.87 | 9.3 |
| html-comment-opens | 65538 | accepted | One JS parse call | 66 | 7.63 | 7.85 | 12.4 |
| html-instruction-opens | 65535 | accepted | One JS parse call | 71 | 7.11 | 7.33 | 9.9 |
| html-comment-tags | 65540 | accepted | One JS parse call | 79 | 6.37 | 6.61 | 10.1 |
| code-tick-ramp | 125750 | accepted | One JS parse call | 75 | 6.74 | 6.89 | 7.7 |
| http-run | 131072 | accepted | One JS parse call | 100 | 4.73 | 4.89 | 11.8 |
| scheme-separator-run | 98304 | accepted | One JS parse call | 87 | 5.75 | 5.94 | 10.9 |
| www-run | 131072 | accepted | One JS parse call | 100 | 4.68 | 4.83 | 4.9 |
| autolink-trail-path | 262012 | accepted | One JS parse call | 33 | 15.2 | 15.5 | 6.4 |
| autolink-trail-domain | 262006 | accepted | One JS parse call | 33 | 15.2 | 15.4 | 6.6 |
| rich-captions | 261401 | accepted | One JS parse call | 23 | 22.1 | 22.9 | 30.3 |
| bluesky-parens | 262015 | accepted | One JS parse call | 100 | 2.45 | 2.53 | 8.9 |
| entity-cap | 261452 | accepted | One JS parse call | 3 | 188 | 206 (max) | 119.1 |
| bluesky-tags | 262000 | accepted | One JS parse call | 31 | 16.2 | 16.8 | 27.9 |
| bluesky-mentions | 261993 | accepted | One JS parse call | 36 | 14.2 | 14.5 | 27.0 |
| reject-lines | 131072 | MARKDOWN_TOO_COMPLEX | One JS parse call | 100 | 0.55 | 0.57 | 4.7 |
| reject-empty-items | 87380 | MARKDOWN_TOO_COMPLEX | One JS parse call | 100 | 0.37 | 0.39 | 4.4 |
| reject-delimiters | 120000 | MARKDOWN_TOO_COMPLEX | One JS parse call | 100 | 0.82 | 0.85 | 5.2 |
| reject-label-ends | 514 | MARKDOWN_TOO_COMPLEX | One JS parse call | 100 | 0.009667 | 0.01 | 0.7 |
| reject-units | 262146 | MARKDOWN_TOO_COMPLEX | One JS parse call | 100 | 0.003209 | 0.004958 | 0.4 |
| reject-inline-depth | 69 | MARKDOWN_TOO_COMPLEX | One JS parse call | 100 | 0.01 | 0.02 | 0.8 |
