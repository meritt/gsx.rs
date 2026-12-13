# gsx

Write a post once in `gsx/1` markup and get it ready for Telegram, X, Bluesky, Discord, Slack and other platforms. gsx renders what each platform accepts, fits the text to its limits and reports every change.

`Doors open at **19:00**. Get [tickets](https://example.com).` becomes:

| Target | Text |
| --- | --- |
| `telegram-html` | `Doors open at <b>19:00</b>. Get <u><a href="https://example.com/">tickets</a></u>.` |
| `slack-markdown` | `Doors open at **19:00**. Get [tickets](https://example.com/).` |
| `x-plain` | `Doors open at 19:00. Get tickets (https://example.com/).` |

## Installation

```bash
pip install gsx
```

Requires Python 3.10 or later on macOS 11+ or Linux (glibc 2.28+ or musl 1.2+).

## Usage

```python
import gsx

projection = gsx.project("Doors open at **19:00**. Get [tickets](https://example.com).", "telegram-html")

print(projection.fields[0].text)
```

Do not publish a post with an `error` diagnostic or a `blocked` change. gsx sends nothing itself.

[Documentation](https://github.com/meritt/gsx.rs#readme)
