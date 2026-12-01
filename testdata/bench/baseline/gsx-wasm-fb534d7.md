gsx Wasm fb534d7, Node.js v26.13.0, Apple M1 Pro, 2026-11-29

gsx.wasm: 901116 bytes, 374302 in gzip -9.

Cold start: import 4.04 ms, first parse 5.35 ms.

| Case | UTF-16 units | Outcome | Parse median, ms | p95, ms | Peak RSS +MiB |
| --- | ---: | --- | ---: | ---: | ---: |
| typical ×91 | 112952 | accepted | 3.67 (0.04 per document) | 4.26 | 22.5 |
| long-4k | 3857 | accepted | 1.16 | 1.29 | 16.3 |
| long-32k | 32509 | accepted | 8.98 | 9.54 | 21.3 |
| long-128k | 130587 | accepted | 35.3 | 38.8 | 42.0 |
| prose-128k | 131057 | accepted | 3.65 | 3.82 | 16.4 |
| prose-256k | 262114 | accepted | 8.38 | 8.62 | 15.1 |
| units | 262144 | accepted | 3.33 | 3.46 | 16.3 |
| inline-depth | 67000 | accepted | 26.0 | 30.1 | 40.1 |
| lines-text | 32766 | accepted | 20.1 | 20.4 | 23.1 |
| lines-blank | 24573 | accepted | 24.6 | 25.0 | 25.3 |
| lines-heading | 65532 | accepted | 43.4 | 44.3 | 47.7 |
| hard-breaks | 4093 | accepted | 2.12 | 2.23 | 15.6 |
| emphasis-delimiters | 129086 | accepted | 10.7 | 10.9 | 14.5 |
| label-starts | 120020 | accepted | 11.3 | 11.4 | 15.6 |
| escapes | 12285 | accepted | 5.55 | 5.84 | 26.8 |
| list-items | 32764 | accepted | 38.8 | 42.1 | 51.2 |
| container-depth | 128000 | accepted | 30.4 | 35.7 | 54.3 |
| table-cells | 27024 | accepted | 16.0 | 16.4 | 32.5 |
| paired-highlight | 6138 | accepted | 2.45 | 2.62 | 20.6 |
| paired-spoiler | 6138 | accepted | 2.46 | 2.60 | 21.5 |
| math-literals | 6138 | accepted | 0.99 | 1.05 | 15.6 |
| label-ends | 512 | accepted | 0.01 | 0.01 | 1.1 |
| escaped-code-ticks | 16384 | accepted | 6.63 | 6.83 | 27.0 |
| quote-paragraphs | 40955 | accepted | 34.0 | 36.9 | 38.1 |
| setext-headings | 32764 | accepted | 32.9 | 33.4 | 34.0 |
| nested-list-items | 40960 | accepted | 44.5 | 47.8 | 50.9 |
| html-block-opens | 40955 | accepted | 14.1 | 14.4 | 21.9 |
| media-directive-line | 262140 | accepted | 25.1 | 30.0 | 53.3 |
| time-label-opens | 262144 | accepted | 27.9 | 28.6 | 28.9 |
| definition-references | 260933 | accepted | 102 | 105 | 71.3 |
| footnote-references | 261305 | accepted | 95.5 | 95.8 | 72.8 |
| label-normalization | 262110 | accepted | 3.51 | 3.66 | 14.5 |
| html-comment-opens | 65538 | accepted | 7.72 | 7.99 | 16.9 |
| html-instruction-opens | 65535 | accepted | 6.97 | 7.11 | 14.1 |
| html-comment-tags | 65540 | accepted | 6.49 | 6.64 | 14.1 |
| code-tick-ramp | 125750 | accepted | 7.03 | 7.17 | 11.8 |
| http-run | 131072 | accepted | 4.99 | 5.10 | 16.1 |
| scheme-separator-run | 98304 | accepted | 5.97 | 6.15 | 15.1 |
| www-run | 131072 | accepted | 4.66 | 4.75 | 10.8 |
| autolink-trail-path | 262012 | accepted | 15.2 | 15.3 | 11.9 |
| autolink-trail-domain | 262006 | accepted | 15.1 | 15.3 | 11.8 |
| rich-captions | 261401 | accepted | 22.8 | 24.4 | 37.9 |
| bluesky-parens | 262015 | accepted | 3.24 | 3.40 | 15.2 |
| entity-cap | 261452 | accepted | 204 | 225 | 157.5 |
| bluesky-tags | 262000 | accepted | 17.2 | 17.6 | 32.9 |
| bluesky-mentions | 261993 | accepted | 15.1 | 15.7 | 32.4 |
| reject-lines | 131072 | MARKDOWN_TOO_COMPLEX | 0.57 | 0.60 | 6.3 |
| reject-empty-items | 87380 | MARKDOWN_TOO_COMPLEX | 0.40 | 0.42 | 6.0 |
| reject-delimiters | 120000 | MARKDOWN_TOO_COMPLEX | 0.82 | 0.88 | 8.3 |
| reject-label-ends | 514 | MARKDOWN_TOO_COMPLEX | 0.01 | 0.01 | 0.9 |
| reject-units | 262146 | MARKDOWN_TOO_COMPLEX | 0.01 | 0.01 | 1.4 |
| reject-inline-depth | 69 | MARKDOWN_TOO_COMPLEX | 0.01 | 0.01 | 1.1 |
