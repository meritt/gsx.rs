# gsx-core

Write a post once in `gsx/1` markup and get it ready for Telegram, X, Bluesky, Discord, Slack and other platforms. gsx renders what each platform accepts, fits the text to its limits and reports every change.

`Doors open at **19:00**. Get [tickets](https://example.com).` becomes:

| Target | Text |
| --- | --- |
| `telegram-html` | `Doors open at <b>19:00</b>. Get <u><a href="https://example.com/">tickets</a></u>.` |
| `slack-markdown` | `Doors open at **19:00**. Get [tickets](https://example.com/).` |
| `x-plain` | `Doors open at 19:00. Get tickets (https://example.com/).` |

## Installation

```bash
cargo add gsx-core
```

Requires Rust 1.100.1 or later.

## Usage

```rust
use gsx_core::{document, project, targets};

fn main() -> Result<(), document::Error> {
    let post = document::parse("Doors open at **19:00**. Get [tickets](https://example.com).", &[])?;
    let target = targets::target("telegram-html").unwrap();
    let projection = project::project(&post, target, &project::Facts::default());

    println!("{}", projection.fields[0].text);

    Ok(())
}
```

Do not publish a post with an `Error` diagnostic on the document or a `blocked` change. gsx sends nothing itself.

[Documentation](https://github.com/meritt/gsx.rs#readme)
