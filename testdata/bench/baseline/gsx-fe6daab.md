gsx native fe6daabae7814e6040992b36bc148d10bfd5690e, 2026-12-13

macos 27.2.0 aarch64, CPU Apple M1 Pro, available parallelism 10

Profile bench, rustc 1.100.1 (20ddd0171 2026-11-25), cargo 1.100.1 (3acc79c0c 2026-11-05), Criterion 0.8.2

| File | SHA-256 |
| --- | --- |
| cases.json | 9e4a7c97be8fa1738d33a3c3826ac2874a5ee53be594c1646cffc9e0ad793580 |
| typical.jsonl | 6365bc88bdafebb5781af0e18c2efa9467bc753b39f5fd9d1abc294cdd9c89d1 |
| parse | e2c8db2352f52067d3cf0151de77e154334bf36368379c746e371d296451f8fb |

Each series uses the zero-based p95 index floor(0.95 × n). With up to 20 observations this selects the maximum (max). A lower index can tie the maximum before rounding (tied max). Use longer series to assess tail latency.

Peak live requested bytes above the start of each operation. Successful allocations and reallocations count as one call each. Reallocations change the live total by their size difference.

| Case | UTF-16 units | Outcome | Observation | n | Parse median, ms | p95, ms | Peak heap +MiB |
| --- | ---: | --- | --- | ---: | ---: | ---: | ---: |
| typical ×91 | 112952 | accepted | Criterion batch mean per full pass over all documents | 100 | 1.34 (0.01 per document) | 1.38 | 0.1 |
| long-4k | 3857 | accepted | Criterion batch mean per parse | 100 | 0.34 | 0.35 | 0.3 |
| long-32k | 32509 | accepted | Criterion batch mean per parse | 100 | 2.86 | 2.88 | 2.3 |
| long-128k | 130587 | accepted | Criterion batch mean per parse | 100 | 12.0 | 12.4 | 9.2 |
| prose-128k | 131057 | accepted | Criterion batch mean per parse | 100 | 1.80 | 1.81 | 0.9 |
| prose-256k | 262114 | accepted | Criterion batch mean per parse | 100 | 4.01 | 4.07 | 1.9 |
| units | 262144 | accepted | Criterion batch mean per parse | 100 | 1.63 | 1.65 | 0.8 |
| inline-depth | 67000 | accepted | Criterion batch mean per parse | 100 | 8.20 | 8.40 | 11.1 |
| lines-text | 32766 | accepted | Criterion batch mean per parse | 100 | 7.18 | 7.21 | 9.6 |
| lines-blank | 24573 | accepted | Criterion batch mean per parse | 100 | 6.51 | 6.54 | 7.8 |
| lines-heading | 65532 | accepted | Criterion batch mean per parse | 100 | 11.2 | 11.4 | 20.9 |
| hard-breaks | 4093 | accepted | Criterion batch mean per parse | 100 | 0.64 | 0.64 | 0.8 |
| emphasis-delimiters | 129086 | accepted | Criterion batch mean per parse | 100 | 4.79 | 4.87 | 0.4 |
| label-starts | 120020 | accepted | Criterion batch mean per parse | 100 | 4.84 | 4.86 | 2.2 |
| escapes | 12285 | accepted | Criterion batch mean per parse | 100 | 1.30 | 1.31 | 2.1 |
| list-items | 32764 | accepted | Criterion batch mean per parse | 100 | 10.0 | 10.1 | 10.8 |
| container-depth | 128000 | accepted | Criterion batch mean per parse | 100 | 10.5 | 10.7 | 28.4 |
| table-cells | 27024 | accepted | Criterion batch mean per parse | 100 | 4.11 | 4.14 | 7.2 |
| paired-highlight | 6138 | accepted | Criterion batch mean per parse | 100 | 0.75 | 0.76 | 1.2 |
| paired-spoiler | 6138 | accepted | Criterion batch mean per parse | 100 | 0.75 | 0.76 | 1.2 |
| math-literals | 6138 | accepted | Criterion batch mean per parse | 100 | 0.30 | 0.31 | 0.5 |
| label-ends | 512 | accepted | Criterion batch mean per parse | 100 | 0.005000 | 0.005000 | 0.0 |
| escaped-code-ticks | 16384 | accepted | Criterion batch mean per parse | 100 | 1.65 | 1.66 | 2.1 |
| quote-paragraphs | 40955 | accepted | Criterion batch mean per parse | 100 | 8.99 | 9.10 | 13.2 |
| setext-headings | 32764 | accepted | Criterion batch mean per parse | 100 | 9.55 | 9.59 | 11.8 |
| nested-list-items | 40960 | accepted | Criterion batch mean per parse | 100 | 11.5 | 11.6 | 12.5 |
| html-block-opens | 40955 | accepted | Criterion batch mean per parse | 100 | 4.38 | 4.40 | 8.9 |
| media-directive-line | 262140 | accepted | Criterion batch mean per parse | 100 | 4.53 | 4.59 | 7.3 |
| time-label-opens | 262144 | accepted | Criterion batch mean per parse | 100 | 9.39 | 9.51 | 5.8 |
| definition-references | 260933 | accepted | Criterion batch mean per parse | 100 | 41.0 | 41.5 | 45.4 |
| footnote-references | 261305 | accepted | Criterion batch mean per parse | 100 | 36.6 | 36.9 | 35.7 |
| label-normalization | 262110 | accepted | Criterion batch mean per parse | 100 | 1.73 | 1.75 | 0.8 |
| html-comment-opens | 65538 | accepted | Criterion batch mean per parse | 10 | 2.60 | 2.60 (max) | 4.1 |
| html-instruction-opens | 65535 | accepted | Criterion batch mean per parse | 10 | 2.36 | 2.37 (max) | 2.1 |
| html-comment-tags | 65540 | accepted | Criterion batch mean per parse | 10 | 2.18 | 2.21 (max) | 2.1 |
| code-tick-ramp | 125750 | accepted | Criterion batch mean per parse | 10 | 2.52 | 2.54 (max) | 0.4 |
| http-run | 131072 | accepted | Criterion batch mean per parse | 10 | 2.02 | 2.05 (max) | 2.1 |
| scheme-separator-run | 98304 | accepted | Criterion batch mean per parse | 10 | 2.28 | 2.34 (max) | 2.1 |
| www-run | 131072 | accepted | Criterion batch mean per parse | 10 | 2.07 | 2.10 (max) | 0.3 |
| autolink-trail-path | 262012 | accepted | Criterion batch mean per parse | 10 | 5.63 | 5.68 (max) | 0.5 |
| autolink-trail-domain | 262006 | accepted | Criterion batch mean per parse | 10 | 5.64 | 5.66 (max) | 0.5 |
| rich-captions | 261401 | accepted | Criterion batch mean per parse | 10 | 6.09 | 6.14 (max) | 7.4 |
| bluesky-parens | 262015 | accepted | Criterion batch mean per parse | 10 | 1.62 | 1.62 (max) | 0.8 |
| entity-cap | 261452 | accepted | Criterion batch mean per parse | 10 | 70.2 | 70.6 (max) | 67.2 |
| bluesky-tags | 262000 | accepted | Criterion batch mean per parse | 10 | 7.08 | 7.13 (max) | 14.1 |
| bluesky-mentions | 261993 | accepted | Criterion batch mean per parse | 10 | 6.42 | 6.46 (max) | 13.4 |
| reject-lines | 131072 | MARKDOWN_TOO_COMPLEX | Criterion batch mean per parse | 100 | 0.31 | 0.31 | 0.6 |
| reject-empty-items | 87380 | MARKDOWN_TOO_COMPLEX | Criterion batch mean per parse | 100 | 0.21 | 0.21 | 0.3 |
| reject-delimiters | 120000 | MARKDOWN_TOO_COMPLEX | Criterion batch mean per parse | 100 | 0.59 | 0.60 | 0.5 |
| reject-label-ends | 514 | MARKDOWN_TOO_COMPLEX | Criterion batch mean per parse | 100 | 0.004000 | 0.004000 | 0.0 |
| reject-units | 262146 | MARKDOWN_TOO_COMPLEX | Criterion batch mean per parse | 100 | 0.20 | 0.21 | 0.0 |
| reject-inline-depth | 69 | MARKDOWN_TOO_COMPLEX | Criterion batch mean per parse | 100 | 0.005000 | 0.005000 | 0.0 |

Criterion batch mean per projection. Cells show median / p95 in ms (n observations). * marks results fitted to the limit.

| Target | long-4k | long-32k | long-128k | prose-128k | prose-256k |
| --- | ---: | ---: | ---: | ---: | ---: |
| x-plain | 0.07* / 0.07 (max) (n=20) | 0.38* / 0.39 (max) (n=20) | 1.45* / 1.47 (max) (n=20) | 1.15* / 1.16 (max) (n=20) | 2.31* / 2.36 (max) (n=20) |
| mastodon-plain | 0.11* / 0.11 (max) (n=20) | 0.41* / 0.41 (max) (n=20) | 1.40* / 1.41 (max) (n=20) | 0.30* / 0.31 (max) (n=20) | 0.59* / 0.61 (max) (n=20) |
| linkedin-plain | 0.02 / 0.02 (max) (n=20) | 0.47* / 0.48 (max) (n=20) | 0.98* / 0.99 (max) (n=20) | 0.27* / 0.27 (max) (n=20) | 0.48* / 0.49 (max) (n=20) |
| facebook-plain | 0.02 / 0.02 (max) (n=20) | 0.12 / 0.12 (max) (n=20) | 3.40* / 3.43 (max) (n=20) | 1.07* / 1.07 (max) (n=20) | 1.14* / 1.15 (max) (n=20) |
| instagram-plain | 0.24* / 0.24 (max) (n=20) | 0.39* / 0.39 (max) (n=20) | 0.85* / 0.85 (max) (n=20) | 0.12* / 0.12 (max) (n=20) | 0.20* / 0.21 (max) (n=20) |
| vk-plain | 0.02 / 0.02 (max) (n=20) | 0.12 / 0.12 (max) (n=20) | 0.48 / 0.48 (max) (n=20) | 0.03 / 0.03 (max) (n=20) | 0.05 / 0.05 (max) (n=20) |
| youtube-plain | 0.02 / 0.02 (max) (n=20) | 0.37* / 0.38 (max) (n=20) | 0.83* / 0.86 (max) (n=20) | 0.44* / 0.45 (max) (n=20) | 0.80* / 0.82 (max) (n=20) |
| tiktok-plain | 0.02 / 0.02 (max) (n=20) | 0.12 / 0.13 (max) (n=20) | 0.49 / 0.49 (max) (n=20) | 0.04 / 0.04 (max) (n=20) | 0.07 / 0.07 (max) (n=20) |
| slack-plain | 0.02 / 0.02 (max) (n=20) | 0.14 / 0.14 (max) (n=20) | 0.55 / 0.55 (max) (n=20) | 0.04 / 0.04 (max) (n=20) | 0.09 / 0.09 (max) (n=20) |
| bluesky-entities | 0.09* / 0.09 (max) (n=20) | 0.36* / 0.36 (max) (n=20) | 1.29* / 1.32 (max) (n=20) | 0.90* / 0.90 (max) (n=20) | 1.78* / 1.83 (max) (n=20) |
| threads-entities | 0.16* / 0.16 (max) (n=20) | 0.48* / 0.49 (max) (n=20) | 1.56* / 1.58 (max) (n=20) | 0.97* / 0.97 (max) (n=20) | 1.91* / 1.95 (max) (n=20) |
| telegram-entities | 0.03* / 0.03 (max) (n=20) | 0.15* / 0.15 (max) (n=20) | 0.55* / 0.56 (max) (n=20) | 0.04* / 0.04 (max) (n=20) | 0.07* / 0.08 (max) (n=20) |
| telegram-html | 0.04 / 0.04 (max) (n=20) | 0.86* / 0.88 (max) (n=20) | 1.81* / 1.83 (max) (n=20) | 0.17* / 0.18 (max) (n=20) | 0.26* / 0.27 (max) (n=20) |
| telegram-html-rich | 0.04 / 0.04 (max) (n=20) | 0.36 / 0.36 (max) (n=20) | 5.87* / 5.95 (max) (n=20) | 0.67* / 0.69 (max) (n=20) | 0.75* / 0.81 (max) (n=20) |
| max-html | 0.03 / 0.03 (max) (n=20) | 0.58* / 0.59 (max) (n=20) | 1.28* / 1.28 (max) (n=20) | 0.15* / 0.15 (max) (n=20) | 0.23* / 0.24 (max) (n=20) |
| discord-markdown | 0.25* / 0.26 (max) (n=20) | 0.49* / 0.50 (max) (n=20) | 1.32* / 1.34 (max) (n=20) | 0.28* / 0.29 (max) (n=20) | 0.51* / 0.53 (max) (n=20) |
| slack-markdown | 0.03 / 0.04 (max) (n=20) | 1.53* / 1.56 (max) (n=20) | 2.31* / 2.33 (max) (n=20) | 0.48* / 0.49 (max) (n=20) | 0.72* / 0.74 (max) (n=20) |
| discord-blocks | 0.03 / 0.04 (max) (n=20) | 0.51* / 0.52 (max) (n=20) | 1.67* / 1.72 (max) (n=20) | 0.32* / 0.32 (max) (n=20) | 0.56* / 0.56 (max) (n=20) |
| slack-blocks | 0.04 / 0.04 (max) (n=20) | 1.62* / 1.65 (max) (n=20) | 2.65* / 2.67 (max) (n=20) | 0.48* / 0.49 (max) (n=20) | 0.72* / 0.75 (max) (n=20) |
| tiktok-plain-photo | 0.02 / 0.02 (max) (n=20) | 0.33* / 0.34 (max) (n=20) | 0.78* / 0.80 (max) (n=20) | 0.62* / 0.63 (max) (n=20) | 1.16* / 1.19 (max) (n=20) |
| x-plain-thread | 0.20 / 0.20 (max) (n=20) | 1.71 / 1.76 (max) (n=20) | 6.78 / 6.90 (max) (n=20) | 5.58 / 5.63 (max) (n=20) | 11.5 / 11.6 (max) (n=20) |
| mastodon-plain-thread | 0.17 / 0.17 (max) (n=20) | 1.45 / 1.47 (max) (n=20) | 5.84 / 5.85 (max) (n=20) | 2.41 / 2.44 (max) (n=20) | 4.84 / 4.93 (max) (n=20) |
| bluesky-entities-thread | 0.12 / 0.12 (max) (n=20) | 1.01 / 1.02 (max) (n=20) | 4.05 / 4.08 (max) (n=20) | 4.65 / 4.72 (max) (n=20) | 9.38 / 9.52 (max) (n=20) |
| threads-entities-thread | 0.15 / 0.15 (max) (n=20) | 1.30 / 1.33 (max) (n=20) | 5.22 / 5.32 (max) (n=20) | 4.78 / 4.82 (max) (n=20) | 9.42 / 9.63 (max) (n=20) |
| telegram-html-thread | 0.04 / 0.04 (max) (n=20) | 1.06 / 1.07 (max) (n=20) | 4.28 / 4.36 (max) (n=20) | 0.86 / 0.88 (max) (n=20) | 1.92 / 1.99 (max) (n=20) |
| max-html-thread | 0.03 / 0.03 (max) (n=20) | 0.79 / 0.80 (max) (n=20) | 3.23 / 3.30 (max) (n=20) | 0.79 / 0.80 (max) (n=20) | 1.81 / 1.85 (max) (n=20) |
| discord-markdown-thread | 0.10 / 0.11 (max) (n=20) | 0.88 / 0.88 (max) (n=20) | 3.45 / 3.49 (max) (n=20) | 1.47 / 1.49 (max) (n=20) | 3.13 / 3.17 (max) (n=20) |
| slack-markdown-thread | 0.04 / 0.04 (max) (n=20) | 0.94 / 0.96 (max) (n=20) | 3.77 / 3.82 (max) (n=20) | 1.38 / 1.43 (max) (n=20) | 2.99 / 3.10 (max) (n=20) |

Projection peak requested MiB / allocation calls.

| Target | long-4k | long-32k | long-128k | prose-128k | prose-256k |
| --- | ---: | ---: | ---: | ---: | ---: |
| x-plain | 0.1 / 233 | 0.4 / 726 | 1.4 / 2344 | 0.5 / 37 | 0.9 / 37 |
| mastodon-plain | 0.1 / 651 | 0.4 / 1872 | 1.7 / 5982 | 0.5 / 34 | 0.9 / 34 |
| linkedin-plain | 0.0 / 102 | 0.5 / 1935 | 1.6 / 3551 | 0.6 / 45 | 1.0 / 45 |
| facebook-plain | 0.0 / 102 | 0.3 / 586 | 4.4 / 11790 | 3.0 / 68 | 3.5 / 68 |
| instagram-plain | 0.1 / 1479 | 0.4 / 1881 | 1.5 / 3499 | 0.5 / 41 | 1.0 / 41 |
| vk-plain | 0.0 / 102 | 0.3 / 586 | 1.0 / 2198 | 0.2 / 7 | 0.5 / 7 |
| youtube-plain | 0.0 / 120 | 0.6 / 1112 | 1.6 / 2524 | 0.9 / 74 | 1.6 / 74 |
| tiktok-plain | 0.0 / 102 | 0.3 / 586 | 1.0 / 2198 | 0.2 / 7 | 0.5 / 7 |
| slack-plain | 0.0 / 102 | 0.3 / 586 | 1.0 / 2198 | 0.2 / 7 | 0.5 / 7 |
| bluesky-entities | 0.1 / 491 | 0.4 / 1146 | 1.6 / 3302 | 0.5 / 43 | 0.9 / 43 |
| threads-entities | 0.1 / 740 | 0.4 / 1242 | 1.5 / 2866 | 0.5 / 34 | 0.9 / 34 |
| telegram-entities | 0.1 / 245 | 0.4 / 732 | 1.5 / 2346 | 0.5 / 30 | 0.9 / 30 |
| telegram-html | 0.0 / 384 | 0.5 / 7643 | 1.4 / 16551 | 0.6 / 52 | 1.1 / 52 |
| telegram-html-rich | 0.0 / 506 | 0.1 / 4051 | 2.8 / 54873 | 1.8 / 66 | 2.3 / 66 |
| max-html | 0.0 / 312 | 0.5 / 5151 | 1.5 / 12105 | 0.6 / 49 | 1.1 / 49 |
| discord-markdown | 0.1 / 3278 | 0.4 / 6113 | 1.3 / 17337 | 0.5 / 46 | 1.0 / 46 |
| slack-markdown | 0.0 / 567 | 0.8 / 19967 | 1.7 / 30896 | 1.0 / 58 | 1.4 / 58 |
| discord-blocks | 0.0 / 482 | 0.5 / 4999 | 1.4 / 17938 | 0.6 / 50 | 1.1 / 50 |
| slack-blocks | 0.0 / 569 | 0.8 / 19969 | 1.7 / 30898 | 1.0 / 60 | 1.4 / 60 |
| tiktok-plain-photo | 0.0 / 114 | 0.6 / 1047 | 1.6 / 2663 | 0.9 / 78 | 1.5 / 78 |
| x-plain-thread | 0.1 / 468 | 0.4 / 3319 | 1.7 / 12951 | 1.2 / 4809 | 2.3 / 9548 |
| mastodon-plain-thread | 0.1 / 823 | 0.6 / 6638 | 2.2 / 26424 | 1.1 / 2438 | 2.2 / 4810 |
| bluesky-entities-thread | 0.1 / 350 | 0.5 / 2141 | 2.0 / 8136 | 1.2 / 5864 | 2.4 / 11655 |
| threads-entities-thread | 0.1 / 298 | 0.5 / 1803 | 1.9 / 6819 | 1.1 / 2438 | 2.2 / 4810 |
| telegram-html-thread | 0.0 / 394 | 0.2 / 12920 | 0.9 / 51691 | 2.8 / 657 | 5.5 / 1240 |
| max-html-thread | 0.0 / 322 | 0.3 / 10477 | 1.0 / 41887 | 2.8 / 590 | 5.5 / 1125 |
| discord-markdown-thread | 0.0 / 1674 | 0.2 / 13732 | 0.8 / 54962 | 2.8 / 990 | 5.6 / 1921 |
| slack-markdown-thread | 0.0 / 576 | 0.2 / 15794 | 0.8 / 63268 | 2.8 / 202 | 5.5 / 363 |

| Case | Observation | n | Serialize median, ms | p95, ms | Peak requested MiB | Allocation calls | Output bytes |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| long-4k | Criterion batch mean per serialization | 100 | 0.65 | 0.66 | 0.3 | 9345 | 5591 |
| long-32k | Criterion batch mean per serialization | 100 | 5.39 | 5.64 | 2.4 | 77726 | 47139 |
| long-128k | Criterion batch mean per serialization | 100 | 21.8 | 22.6 | 9.5 | 311652 | 189361 |
| prose-128k | Criterion batch mean per serialization | 100 | 2.34 | 2.37 | 1.2 | 58 | 240007 |
| prose-256k | Criterion batch mean per serialization | 100 | 5.05 | 5.18 | 2.4 | 59 | 480015 |
