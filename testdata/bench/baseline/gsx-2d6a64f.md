gsx 2d6a64f, native, rustc 1.100.1 (20ddd0171 2026-11-25), Apple M1 Pro, 2026-12-01

Peak live requested bytes above the start of each operation. Successful allocations and reallocations count as one call each. Reallocations change the live total by their size difference.

| Case | UTF-16 units | Outcome | Parse median, ms | p95, ms | Peak heap +MiB |
| --- | ---: | --- | ---: | ---: | ---: |
| typical ×91 | 112952 | accepted | 1.38 (0.02 per document) | 1.45 | 0.1 |
| long-4k | 3857 | accepted | 0.35 | 0.36 | 0.3 |
| long-32k | 32509 | accepted | 2.90 | 3.07 | 2.3 |
| long-128k | 130587 | accepted | 12.1 | 12.9 | 9.2 |
| prose-128k | 131057 | accepted | 1.85 | 1.89 | 0.9 |
| prose-256k | 262114 | accepted | 4.15 | 4.21 | 1.9 |
| units | 262144 | accepted | 1.69 | 1.72 | 0.8 |
| inline-depth | 67000 | accepted | 9.41 | 10.1 | 11.1 |
| lines-text | 32766 | accepted | 7.49 | 7.61 | 9.6 |
| lines-blank | 24573 | accepted | 6.71 | 7.02 | 7.8 |
| lines-heading | 65532 | accepted | 11.7 | 12.3 | 20.9 |
| hard-breaks | 4093 | accepted | 0.66 | 0.68 | 0.8 |
| emphasis-delimiters | 129086 | accepted | 4.65 | 4.82 | 0.4 |
| label-starts | 120020 | accepted | 4.89 | 5.03 | 2.2 |
| escapes | 12285 | accepted | 1.35 | 1.39 | 2.1 |
| list-items | 32764 | accepted | 10.7 | 11.7 | 10.8 |
| container-depth | 128000 | accepted | 11.3 | 12.4 | 28.4 |
| table-cells | 27024 | accepted | 4.45 | 4.78 | 7.2 |
| paired-highlight | 6138 | accepted | 0.78 | 0.80 | 1.2 |
| paired-spoiler | 6138 | accepted | 0.77 | 0.82 | 1.2 |
| math-literals | 6138 | accepted | 0.32 | 0.33 | 0.5 |
| label-ends | 512 | accepted | 0.01 | 0.01 | 0.0 |
| escaped-code-ticks | 16384 | accepted | 1.72 | 1.95 | 2.1 |
| quote-paragraphs | 40955 | accepted | 9.27 | 9.63 | 13.2 |
| setext-headings | 32764 | accepted | 9.61 | 9.95 | 11.8 |
| nested-list-items | 40960 | accepted | 11.9 | 12.3 | 12.5 |
| html-block-opens | 40955 | accepted | 4.55 | 4.74 | 8.9 |
| media-directive-line | 262140 | accepted | 4.58 | 4.71 | 7.3 |
| time-label-opens | 262144 | accepted | 9.76 | 10.0 | 5.8 |
| definition-references | 260933 | accepted | 44.6 | 46.2 | 45.4 |
| footnote-references | 261305 | accepted | 41.9 | 43.5 | 35.7 |
| label-normalization | 262110 | accepted | 1.80 | 1.84 | 0.8 |
| html-comment-opens | 65538 | accepted | 2.71 | 2.77 | 4.1 |
| html-instruction-opens | 65535 | accepted | 2.48 | 2.51 | 2.1 |
| html-comment-tags | 65540 | accepted | 2.25 | 2.29 | 2.1 |
| code-tick-ramp | 125750 | accepted | 2.62 | 2.66 | 0.4 |
| http-run | 131072 | accepted | 2.09 | 2.10 | 2.1 |
| scheme-separator-run | 98304 | accepted | 2.36 | 2.37 | 2.1 |
| www-run | 131072 | accepted | 2.18 | 2.23 | 0.3 |
| autolink-trail-path | 262012 | accepted | 5.89 | 6.04 | 0.5 |
| autolink-trail-domain | 262006 | accepted | 5.89 | 6.37 | 0.5 |
| rich-captions | 261401 | accepted | 6.43 | 10.3 | 7.4 |
| bluesky-parens | 262015 | accepted | 1.68 | 1.69 | 0.8 |
| entity-cap | 261452 | accepted | 88.6 | 89.4 | 67.2 |
| bluesky-tags | 262000 | accepted | 7.32 | 7.95 | 14.1 |
| bluesky-mentions | 261993 | accepted | 6.55 | 6.62 | 13.4 |
| reject-lines | 131072 | MARKDOWN_TOO_COMPLEX | 0.31 | 0.32 | 0.6 |
| reject-empty-items | 87380 | MARKDOWN_TOO_COMPLEX | 0.22 | 0.22 | 0.3 |
| reject-delimiters | 120000 | MARKDOWN_TOO_COMPLEX | 0.61 | 0.63 | 0.5 |
| reject-label-ends | 514 | MARKDOWN_TOO_COMPLEX | 0.00 | 0.00 | 0.0 |
| reject-units | 262146 | MARKDOWN_TOO_COMPLEX | 0.21 | 0.23 | 0.0 |
| reject-inline-depth | 69 | MARKDOWN_TOO_COMPLEX | 0.01 | 0.01 | 0.0 |

Projection median, ms; * fitted to the limit.

| Target | long-4k | long-32k | long-128k | prose-128k | prose-256k |
| --- | ---: | ---: | ---: | ---: | ---: |
| x-plain | 0.10* | 0.52* | 2.03* | 1.28* | 2.52* |
| mastodon-plain | 0.17* | 0.65* | 2.34* | 0.94* | 1.84* |
| linkedin-plain | 0.02 | 0.64* | 1.48* | 0.34* | 0.57* |
| facebook-plain | 0.02 | 0.13 | 4.63* | 2.07* | 2.10* |
| instagram-plain | 0.27* | 0.53* | 1.32* | 0.16* | 0.24* |
| vk-plain | 0.02 | 0.13 | 0.51 | 0.03 | 0.05 |
| youtube-plain | 0.02 | 0.58* | 1.35* | 0.96* | 1.79* |
| tiktok-plain | 0.02 | 0.13 | 0.51 | 0.04 | 0.07 |
| slack-plain | 0.02 | 0.15 | 0.58 | 0.21 | 0.44 |
| bluesky-entities | 0.15* | 0.72* | 2.66* | 2.23* | 4.39* |
| threads-entities | 0.23* | 0.72* | 2.48* | 1.59* | 3.11* |
| telegram-entities | 0.05* | 0.25* | 1.02* | 0.05* | 0.08* |
| telegram-html | 0.04 | 1.13* | 2.58* | 0.56* | 0.94* |
| telegram-html-rich | 0.05 | 0.40 | 7.38* | 1.66* | 2.01* |
| max-html | 0.03 | 0.78* | 1.91* | 0.53* | 0.89* |
| discord-markdown | 0.31* | 0.66* | 1.91* | 0.33* | 0.56* |
| slack-markdown | 0.04 | 1.90* | 3.11* | 0.68* | 0.92* |
| discord-blocks | 0.04 | 0.70* | 2.32* | 0.39* | 0.63* |
| slack-blocks | 0.04 | 1.95* | 3.46* | 0.68* | 0.93* |
| tiktok-plain-photo | 0.02 | 0.50* | 1.29* | 0.80* | 1.43* |
| x-plain-thread | 0.22 | 1.82 | 7.34 | 6.12 | 11.9 |
| mastodon-plain-thread | 0.23 | 1.96 | 8.31 | 5.27 | 9.74 |
| bluesky-entities-thread | 0.20 | 1.58 | 6.54 | 7.86 | 15.4 |
| threads-entities-thread | 0.22 | 1.90 | 7.98 | 7.46 | 14.4 |
| telegram-html-thread | 0.05 | 1.18 | 4.95 | 2.09 | 4.37 |
| max-html-thread | 0.04 | 0.88 | 3.64 | 2.10 | 4.29 |
| discord-markdown-thread | 0.12 | 0.93 | 3.77 | 1.55 | 3.30 |
| slack-markdown-thread | 0.04 | 1.01 | 4.06 | 1.46 | 3.06 |

Projection peak requested MiB / allocation calls.

| Target | long-4k | long-32k | long-128k | prose-128k | prose-256k |
| --- | ---: | ---: | ---: | ---: | ---: |
| x-plain | 0.1 / 301 | 0.4 / 794 | 1.5 / 2412 | 0.5 / 93 | 0.9 / 93 |
| mastodon-plain | 0.1 / 741 | 0.4 / 1962 | 1.7 / 6072 | 0.5 / 89 | 1.0 / 89 |
| linkedin-plain | 0.0 / 102 | 0.6 / 2269 | 1.8 / 3885 | 0.6 / 112 | 1.1 / 112 |
| facebook-plain | 0.0 / 102 | 0.3 / 586 | 5.3 / 15876 | 5.2 / 430 | 5.6 / 430 |
| instagram-plain | 0.2 / 1659 | 0.5 / 2135 | 1.6 / 3753 | 0.6 / 105 | 1.1 / 105 |
| vk-plain | 0.0 / 102 | 0.3 / 586 | 1.0 / 2198 | 0.2 / 7 | 0.5 / 7 |
| youtube-plain | 0.0 / 122 | 0.8 / 1628 | 1.9 / 3038 | 1.2 / 212 | 2.4 / 213 |
| tiktok-plain | 0.0 / 102 | 0.3 / 586 | 1.0 / 2198 | 0.2 / 7 | 0.5 / 7 |
| slack-plain | 0.0 / 102 | 0.3 / 586 | 1.0 / 2198 | 0.2 / 7 | 0.5 / 7 |
| bluesky-entities | 0.1 / 595 | 0.5 / 1253 | 1.7 / 3411 | 0.5 / 103 | 0.9 / 103 |
| threads-entities | 0.1 / 833 | 0.4 / 1335 | 1.7 / 2959 | 0.5 / 89 | 1.0 / 89 |
| telegram-entities | 0.1 / 317 | 0.4 / 804 | 1.6 / 2418 | 0.5 / 78 | 0.9 / 78 |
| telegram-html | 0.0 / 384 | 0.6 / 8070 | 1.5 / 16978 | 0.7 / 126 | 1.2 / 126 |
| telegram-html-rich | 0.0 / 506 | 0.1 / 4051 | 3.2 / 57971 | 2.9 / 283 | 3.4 / 283 |
| max-html | 0.0 / 312 | 0.6 / 5563 | 1.6 / 12517 | 0.8 / 123 | 1.2 / 123 |
| discord-markdown | 0.1 / 3925 | 0.4 / 7280 | 1.4 / 20284 | 0.6 / 117 | 1.1 / 117 |
| slack-markdown | 0.0 / 630 | 1.1 / 23326 | 2.0 / 35638 | 1.1 / 173 | 1.6 / 173 |
| discord-blocks | 0.0 / 552 | 0.5 / 6178 | 1.5 / 21146 | 0.8 / 127 | 1.2 / 127 |
| slack-blocks | 0.0 / 632 | 1.1 / 23328 | 2.0 / 35640 | 1.1 / 175 | 1.6 / 175 |
| tiktok-plain-photo | 0.0 / 116 | 0.6 / 1467 | 1.8 / 3083 | 1.2 / 217 | 2.4 / 218 |
| x-plain-thread | 0.1 / 470 | 0.4 / 3324 | 1.7 / 12958 | 1.2 / 4809 | 2.3 / 9548 |
| mastodon-plain-thread | 0.1 / 825 | 0.6 / 6643 | 2.2 / 26431 | 1.1 / 2438 | 2.2 / 4810 |
| bluesky-entities-thread | 0.1 / 360 | 0.5 / 2157 | 2.0 / 8156 | 1.2 / 5865 | 2.4 / 11656 |
| threads-entities-thread | 0.1 / 300 | 0.5 / 1808 | 1.9 / 6826 | 1.1 / 2438 | 2.2 / 4810 |
| telegram-html-thread | 0.0 / 394 | 0.2 / 12920 | 0.9 / 51691 | 2.8 / 657 | 5.5 / 1240 |
| max-html-thread | 0.0 / 322 | 0.3 / 10477 | 1.0 / 41887 | 2.8 / 590 | 5.5 / 1125 |
| discord-markdown-thread | 0.0 / 1884 | 0.2 / 15502 | 0.8 / 62072 | 2.8 / 1123 | 5.6 / 2186 |
| slack-markdown-thread | 0.0 / 639 | 0.2 / 17387 | 0.8 / 69667 | 2.8 / 225 | 5.5 / 408 |

| Case | Serialize median, ms | p95, ms | Peak requested MiB | Allocation calls | Output bytes |
| --- | ---: | ---: | ---: | ---: | ---: |
| long-4k | 0.66 | 0.67 | 0.3 | 9345 | 5591 |
| long-32k | 5.44 | 5.80 | 2.4 | 77726 | 47139 |
| long-128k | 23.8 | 45.8 | 9.5 | 311652 | 189361 |
| prose-128k | 4.30 | 4.71 | 1.4 | 99 | 240007 |
| prose-256k | 9.14 | 9.27 | 2.8 | 100 | 480015 |
