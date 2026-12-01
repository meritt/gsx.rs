gsx Wasm 2d6a64f, Node.js v26.13.1, Apple M1 Pro, 2026-12-01

gsx.wasm: 930063 bytes, 375197 in gzip -9.

Cold start: import 4.10 ms, first parse 5.08 ms.

| Case | UTF-16 units | Outcome | Parse median, ms | p95, ms | Peak RSS +MiB |
| --- | ---: | --- | ---: | ---: | ---: |
| typical ×91 | 112952 | accepted | 3.21 (0.04 per document) | 4.07 | 10.2 |
| long-4k | 3857 | accepted | 1.08 | 1.23 | 11.2 |
| long-32k | 32509 | accepted | 8.39 | 8.97 | 19.5 |
| long-128k | 130587 | accepted | 33.1 | 36.7 | 40.2 |
| prose-128k | 131057 | accepted | 3.34 | 3.49 | 10.1 |
| prose-256k | 262114 | accepted | 7.64 | 7.78 | 13.9 |
| units | 262144 | accepted | 2.50 | 2.58 | 8.9 |
| inline-depth | 67000 | accepted | 23.7 | 26.2 | 33.0 |
| lines-text | 32766 | accepted | 19.8 | 19.9 | 20.5 |
| lines-blank | 24573 | accepted | 20.7 | 21.3 | 26.2 |
| lines-heading | 65532 | accepted | 34.3 | 38.2 | 46.6 |
| hard-breaks | 4093 | accepted | 2.14 | 2.24 | 11.5 |
| emphasis-delimiters | 129086 | accepted | 10.0 | 10.4 | 11.2 |
| label-starts | 120020 | accepted | 10.9 | 11.0 | 13.5 |
| escapes | 12285 | accepted | 5.67 | 5.99 | 17.6 |
| list-items | 32764 | accepted | 34.5 | 35.1 | 39.7 |
| container-depth | 128000 | accepted | 30.1 | 34.1 | 53.5 |
| table-cells | 27024 | accepted | 12.9 | 13.5 | 27.1 |
| paired-highlight | 6138 | accepted | 2.41 | 2.53 | 14.7 |
| paired-spoiler | 6138 | accepted | 2.41 | 2.54 | 15.3 |
| math-literals | 6138 | accepted | 1.04 | 1.09 | 11.7 |
| label-ends | 512 | accepted | 0.01 | 0.01 | 1.1 |
| escaped-code-ticks | 16384 | accepted | 6.57 | 6.99 | 18.2 |
| quote-paragraphs | 40955 | accepted | 30.1 | 33.1 | 41.0 |
| setext-headings | 32764 | accepted | 30.3 | 31.8 | 27.0 |
| nested-list-items | 40960 | accepted | 40.0 | 42.6 | 40.7 |
| html-block-opens | 40955 | accepted | 13.9 | 14.1 | 20.6 |
| media-directive-line | 262140 | accepted | 25.0 | 28.7 | 46.6 |
| time-label-opens | 262144 | accepted | 27.1 | 28.0 | 24.4 |
| definition-references | 260933 | accepted | 106 | 109 | 66.2 |
| footnote-references | 261305 | accepted | 90.8 | 91.8 | 69.0 |
| label-normalization | 262110 | accepted | 2.76 | 2.84 | 10.1 |
| html-comment-opens | 65538 | accepted | 7.56 | 7.94 | 13.1 |
| html-instruction-opens | 65535 | accepted | 6.92 | 7.10 | 9.9 |
| html-comment-tags | 65540 | accepted | 6.36 | 6.53 | 10.0 |
| code-tick-ramp | 125750 | accepted | 6.87 | 7.00 | 7.7 |
| http-run | 131072 | accepted | 4.71 | 4.85 | 11.1 |
| scheme-separator-run | 98304 | accepted | 5.80 | 5.99 | 10.7 |
| www-run | 131072 | accepted | 4.68 | 4.89 | 5.1 |
| autolink-trail-path | 262012 | accepted | 15.1 | 15.6 | 6.7 |
| autolink-trail-domain | 262006 | accepted | 15.1 | 15.3 | 6.7 |
| rich-captions | 261401 | accepted | 22.0 | 22.7 | 31.0 |
| bluesky-parens | 262015 | accepted | 2.41 | 2.56 | 9.0 |
| entity-cap | 261452 | accepted | 197 | 218 | 121.2 |
| bluesky-tags | 262000 | accepted | 16.1 | 16.5 | 28.3 |
| bluesky-mentions | 261993 | accepted | 14.3 | 14.7 | 27.8 |
| reject-lines | 131072 | MARKDOWN_TOO_COMPLEX | 0.55 | 0.61 | 4.7 |
| reject-empty-items | 87380 | MARKDOWN_TOO_COMPLEX | 0.37 | 0.42 | 4.4 |
| reject-delimiters | 120000 | MARKDOWN_TOO_COMPLEX | 0.82 | 0.90 | 4.6 |
| reject-label-ends | 514 | MARKDOWN_TOO_COMPLEX | 0.01 | 0.01 | 0.7 |
| reject-units | 262146 | MARKDOWN_TOO_COMPLEX | 0.01 | 0.01 | 1.0 |
| reject-inline-depth | 69 | MARKDOWN_TOO_COMPLEX | 0.01 | 0.01 | 0.8 |
