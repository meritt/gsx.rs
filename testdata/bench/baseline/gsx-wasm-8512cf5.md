gsx Wasm 8512cf5, Node.js v26.13.1, Apple M1 Pro, 2026-12-01

gsx.wasm: 930145 bytes, 374610 in gzip -9.

Cold start: import 3.82 ms, first parse 4.89 ms.

| Case | UTF-16 units | Outcome | Parse median, ms | p95, ms | Peak RSS +MiB |
| --- | ---: | --- | ---: | ---: | ---: |
| typical ×91 | 112952 | accepted | 3.79 (0.04 per document) | 4.24 | 11.9 |
| long-4k | 3857 | accepted | 1.21 | 1.42 | 9.3 |
| long-32k | 32509 | accepted | 9.31 | 9.88 | 19.3 |
| long-128k | 130587 | accepted | 35.9 | 40.4 | 40.7 |
| prose-128k | 131057 | accepted | 3.77 | 3.90 | 11.1 |
| prose-256k | 262114 | accepted | 8.49 | 8.81 | 14.8 |
| units | 262144 | accepted | 3.38 | 3.52 | 11.3 |
| inline-depth | 67000 | accepted | 27.9 | 31.5 | 38.5 |
| lines-text | 32766 | accepted | 20.8 | 21.1 | 20.4 |
| lines-blank | 24573 | accepted | 25.7 | 27.4 | 23.3 |
| lines-heading | 65532 | accepted | 45.2 | 48.8 | 45.8 |
| hard-breaks | 4093 | accepted | 2.25 | 2.41 | 11.0 |
| emphasis-delimiters | 129086 | accepted | 11.1 | 11.4 | 11.7 |
| label-starts | 120020 | accepted | 11.5 | 11.8 | 13.5 |
| escapes | 12285 | accepted | 5.76 | 6.01 | 17.6 |
| list-items | 32764 | accepted | 41.1 | 43.6 | 39.8 |
| container-depth | 128000 | accepted | 30.7 | 34.7 | 54.8 |
| table-cells | 27024 | accepted | 16.5 | 16.9 | 25.2 |
| paired-highlight | 6138 | accepted | 2.55 | 2.70 | 16.3 |
| paired-spoiler | 6138 | accepted | 2.60 | 2.72 | 14.1 |
| math-literals | 6138 | accepted | 1.04 | 1.12 | 11.2 |
| label-ends | 512 | accepted | 0.01 | 0.02 | 1.0 |
| escaped-code-ticks | 16384 | accepted | 6.80 | 7.13 | 17.1 |
| quote-paragraphs | 40955 | accepted | 35.4 | 38.9 | 33.7 |
| setext-headings | 32764 | accepted | 34.5 | 35.0 | 29.9 |
| nested-list-items | 40960 | accepted | 46.2 | 49.1 | 41.9 |
| html-block-opens | 40955 | accepted | 14.0 | 14.3 | 17.6 |
| media-directive-line | 262140 | accepted | 25.4 | 29.6 | 44.8 |
| time-label-opens | 262144 | accepted | 28.1 | 28.7 | 23.8 |
| definition-references | 260933 | accepted | 106 | 107 | 63.2 |
| footnote-references | 261305 | accepted | 100 | 100 | 65.5 |
| label-normalization | 262110 | accepted | 3.59 | 3.71 | 12.3 |
| html-comment-opens | 65538 | accepted | 7.90 | 8.07 | 13.7 |
| html-instruction-opens | 65535 | accepted | 7.15 | 7.31 | 11.3 |
| html-comment-tags | 65540 | accepted | 6.69 | 6.86 | 11.2 |
| code-tick-ramp | 125750 | accepted | 7.13 | 7.35 | 8.5 |
| http-run | 131072 | accepted | 5.19 | 5.31 | 12.1 |
| scheme-separator-run | 98304 | accepted | 6.15 | 6.30 | 12.7 |
| www-run | 131072 | accepted | 4.71 | 4.82 | 5.2 |
| autolink-trail-path | 262012 | accepted | 15.4 | 15.6 | 6.9 |
| autolink-trail-domain | 262006 | accepted | 15.4 | 16.0 | 6.9 |
| rich-captions | 261401 | accepted | 22.8 | 24.0 | 33.4 |
| bluesky-parens | 262015 | accepted | 3.34 | 3.42 | 10.7 |
| entity-cap | 261452 | accepted | 208 | 225 | 151.8 |
| bluesky-tags | 262000 | accepted | 17.0 | 17.5 | 28.9 |
| bluesky-mentions | 261993 | accepted | 15.2 | 15.7 | 27.6 |
| reject-lines | 131072 | MARKDOWN_TOO_COMPLEX | 0.56 | 0.58 | 4.8 |
| reject-empty-items | 87380 | MARKDOWN_TOO_COMPLEX | 0.37 | 0.43 | 4.5 |
| reject-delimiters | 120000 | MARKDOWN_TOO_COMPLEX | 0.83 | 0.92 | 5.3 |
| reject-label-ends | 514 | MARKDOWN_TOO_COMPLEX | 0.01 | 0.01 | 0.7 |
| reject-units | 262146 | MARKDOWN_TOO_COMPLEX | 0.01 | 0.01 | 1.0 |
| reject-inline-depth | 69 | MARKDOWN_TOO_COMPLEX | 0.01 | 0.01 | 0.7 |
