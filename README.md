# Debian Deserves Better

A minimalist, fast frontend for [Debian](https://www.debian.org/). Same content, same servers, new face.

![The home page: the white Debian swirl on deep red with a download button](docs/home.png)

- **Every page of debian.org**, live and in all its languages, in a clean and readable design.
- **Package search while you type**, across stable, testing and unstable.
- **One-click download** of the current release, straight from Debian, with its checksum.
- Works on phones, in dark mode and without JavaScript. No trackers.

## Run it

You need [Rust](https://rustup.rs/) 1.91 or newer and a C compiler.

```
cargo run --release
```

Then open <http://127.0.0.1:8080>. The first start downloads the package lists (about 35 MB);
search works once they are there.

| Variable | Meaning | Default |
|---|---|---|
| `ADDRESS` | Address to listen on | `127.0.0.1:8080` |
| `CACHE_DIR` | Where the package lists are kept | `~/.cache/debian-deserves-better` |

## How it works

One small Rust server reads Debian's own pages, package indexes and feeds, keeps them in memory
and renders them again. It has no database and no content of its own.

## Legal

This is an unofficial project, not affiliated with the Debian Project. Debian is a registered
[trademark](https://www.debian.org/trademark) of Software in the Public Interest, Inc.

The code is [GPL-3.0-or-later](LICENSE). The [Debian swirl](https://www.debian.org/logos/) is
© 1999 Software in the Public Interest, Inc., under LGPL-3.0-or-later or CC BY-SA 3.0; only its
color changes here. The font is Hanken Grotesk under the [OFL](static/OFL.txt). Page content
belongs to its authors under [Debian's website license](https://www.debian.org/license).
