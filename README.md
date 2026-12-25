# Debian Deserves Better

**The universal operating system. With a website from a very specific year.**

An unofficial, modern redesign of the Debian website (debian.org): a fast, minimalist frontend with
Debian package search, dark mode and direct ISO downloads, written in Rust.

Debian can keep a server running for a decade without a reboot. Its website looks like it has been
running for two without anyone looking at it. So here is another one: same content, same servers,
new face.

It took **20 minutes**. Take your time, though. We know how you feel about
release dates.

| Before | After 20 minutes |
|---|---|
| ![debian.org today: small blue links, a photo carousel and a download button on top of the logo](docs/old.png) | ![The new home page: the white Debian swirl on deep red with one download button](docs/home.png) |

Yes, on the left the download button really does sit on top of the logo.

## What 20 minutes gets you

- **Every page of debian.org**, live and in all its languages, in a clean and readable design.
- **Package search while you type**, across stable, testing and unstable.
- **One-click download** of the current release, straight from Debian, with its checksum.
- Works on phones, in dark mode and without JavaScript. No trackers.

| Search | A package |
|---|---|
| ![Search results for "video editor"](docs/search.png) | ![The page of the package gimp](docs/package.png) |
| **Download** | **Dark mode** |
| ![The download page](docs/download.png) | ![Reasons to use Debian, in dark mode](docs/dark.png) |

<p align="center"><img src="docs/phone.png" width="260" alt="The home page on a phone"><br>It also fits on a phone. They are quite popular now.</p>

## Dear Debian

You maintain about 70,000 packages. You can maintain one stylesheet.

We are sure you can do much better than this. That is the point: please do. Take the code, take
the idea, or take offense and build something nicer out of spite. All three outcomes are fine.

The jokes are about the website. The operating system is excellent, which is what makes the
website so funny.

## Try it on your computer

**1. Install the tools.** On Debian 13 or Ubuntu 24.04 and newer:

```
sudo apt install git build-essential rustup
rustup default stable
```

Debian's own `rustc` is too old for this project (it needs 1.91), hence `rustup`. On other
systems, install git, a C compiler and [Rust](https://rustup.rs/).

**2. Get the code and start it.**

```
git clone https://github.com/grosseisberg/debian-deserves-better.git
cd debian-deserves-better
cargo run --release
```

**3. Open <http://127.0.0.1:8080>.**

The first build takes a minute or so. Pages work right away; package search needs another minute or
two on the first start, while it downloads Debian's package lists (about 35 MB). Press Ctrl+C to stop.

**Port already in use?** Choose another one: `ADDRESS=127.0.0.1:9000 cargo run --release`

**Remove it:** delete the folder and `~/.cache/debian-deserves-better`. Nothing else is installed.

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
