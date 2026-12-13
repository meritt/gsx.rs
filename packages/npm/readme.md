# @meritt/gsx-wasm

Write a post once in `gsx/1` markup and get it ready for Telegram, X, Bluesky, Discord, Slack and other platforms. gsx renders what each platform accepts, fits the text to its limits and reports every change.

`Doors open at **19:00**. Get [tickets](https://example.com).` becomes:

| Target | Text |
| --- | --- |
| `telegram-html` | `Doors open at <b>19:00</b>. Get <u><a href="https://example.com/">tickets</a></u>.` |
| `slack-markdown` | `Doors open at **19:00**. Get [tickets](https://example.com/).` |
| `x-plain` | `Doors open at 19:00. Get tickets (https://example.com/).` |

## Installation

```bash
pnpm add @meritt/gsx-wasm
```

Requires Node.js 26.13 or later, or a browser. When bundling, keep `gsx.wasm` beside `gsx.js`.

## Usage

```js
import { load } from '@meritt/gsx-wasm';

const gsx = await load();
const projection = gsx.project('Doors open at **19:00**. Get [tickets](https://example.com).', 'telegram-html');

console.log(projection.fields[0].text);
```

Do not publish a post with an `error` diagnostic or a `blocked` change. gsx sends nothing itself.

[Documentation](https://github.com/meritt/gsx.rs#readme)
