# Contributing

Thanks for helping. English and German are both fine. *(Deutsch geht genauso.)*

## Reporting bugs

Use the template. What helps most: what you did, what happened, which version and which server. **No real mails, names, addresses or passwords**, not in screenshots either. `--demo` lets you take screenshots with made-up data.

## Contributing code

1. Open an issue first for anything bigger than a small fix, so you don't build something that doesn't fit.
2. One topic per pull request. Small ones get merged faster.
3. New logic needs a test. A fix needs a test that failed before.
4. Run `cargo fmt` and `python werkzeug/pruefen.py`. It must end with "Fehler: 0". If you can't run it, say what you did check.
5. Add dependencies only for a good reason, then run `python werkzeug/lizenzen.py`.

By opening a pull request you license your contribution under the [GPL-3.0](LICENSE) and confirm that you are allowed to do so.

## Written with AI

That's allowed. Parts of DeskPulse were made that way. The same rules apply as for everything else:

- Say in the pull request that you used AI, and which tool.
- Read and understand every line before you send it. You answer the questions about it.
- Only claim tests that really ran.
- Mass-produced or unchecked contributions are closed without much discussion.

Notes for agents are in [AGENTS.md](AGENTS.md).

## Finding your way around

| Folder | What is in it |
| --- | --- |
| `kern/` | Data and logic. Knows neither network nor UI |
| `konto/` | Servers: EWS, JMAP, CalDAV, Zammad, Proxmox. No UI |
| `app/` | The UI, built with GPUI |
| `design/tokens.json` | Colors, spacing and fonts. Nothing is hard-coded elsewhere |
| `werkzeug/` | Tools for testing, measuring and building |

- Names and comments in the code are German. New code should match its surroundings, but English comments are fine.
- Texts in the app are short and friendly, in German and English. Write the German text in the code as `t!("Text")` or `tf!("{} von {}", a, b)` and add a line with its translation to `kern/src/en.txt`. A test fails if one is missing. If your German is shaky, say so in the pull request and we fix it.
- Everything that leaves the app goes through `app/src/draussen.rs`.
- The app must never look as if something worked before the server has confirmed it.

The detailed notes in [docs/entwickeln.md](docs/entwickeln.md) are in German.
