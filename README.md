# Microcer Downloader

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/microcer_horizontal_fondo_oscuro.png">
  <img src="assets/microcer_horizontal.png" alt="Microcer Downloader" width="560">
</picture>

Desktop app for Windows 10 and 11 that downloads videos and music. Built in Rust with a native Slint interface: no Electron, no embedded browser. The app is in Spanish and English.

![Choosing the format and quality of a video](assets/screenshot_download.png)

| Pick the videos of a playlist | Follow the queue |
|---|---|
| ![A playlist with its videos selected](assets/screenshot_playlist.png) | ![Download queue with the dark theme](assets/screenshot_queue.png) |
| **New videos from your channels** | **Find what you downloaded** |
| ![Followed channels and their new videos](assets/screenshot_channels.png) | ![Download history with the dark theme](assets/screenshot_history.png) |

## Install

Get the [latest version](https://github.com/ariancerna/microcer-downloader/releases/latest):

- **Installer** (`-instalador.exe`): installs the app for the current user, without administrator rights, and adds shortcuts and an uninstaller.
- **Portable** (`-portable.zip`): needs no installation. Unzip it in any folder you can write to. The app keeps its settings, history and components in `datos`, next to the executable.

Windows may show an "unknown publisher" warning, because the files do not have a commercial code signing certificate.

On first launch the app downloads yt-dlp, ffmpeg and Deno (about 100 MB) and verifies them with SHA-256.

## Features

**Download**

- Paste a link to see its thumbnail, title, duration and approximate size
- Video as MP4, MKV or WebM, up to 4K, with its chapters and details
- Music as MP3, M4A, Opus, WAV or FLAC, with cover art
- Subtitles as a separate `.srt` file or inside the video
- Choose the audio language when the video is dubbed
- Download only part of a video or song
- Download whole playlists or only the videos you pick, up to 2000 at a time, each playlist in its own folder
- Several links at once: paste them together, open a `.txt` file or drop it on the window
- Optional removal of the sponsored parts of YouTube videos, with the data from [SponsorBlock](https://sponsor.ajay.app) (off by default)
- Optional cookies for videos that need your account (off by default): read from Firefox, or from a `cookies.txt` file exported with an extension in Chrome, Edge and other browsers

**Reliable**

- Download queue with 1 to 4 simultaneous downloads
- Schedule a video, a playlist or the whole queue to start at a chosen time
- Keeps the computer awake while there are downloads and, if you ask, puts it to sleep or shuts it down when they finish, unless some are left unfinished because of the connection or the disk
- Move a waiting download to the front of the queue
- Pause, resume and pick up where you left off, even after closing the app. A paused queue can be discarded at once
- Automatic retries with growing delays when the connection drops. Without internet, downloads wait and continue by themselves when it comes back
- Checks that there is enough disk space before downloading
- Clear error messages with a suggested fix and technical details

**Convenient**

- Profiles that save the format, quality, folder and subtitles, and are applied with one click
- Search the history by title or site, and show only videos or music
- File names with the author before or after the title, the date or the playlist number
- Optional speed limit, shared among all downloads
- Follow YouTube channels: the app tells you about their new videos or downloads them by itself
- Offers to search the video link you just copied; nothing is searched until you accept
- Tells you if you already downloaded a video, even if it is no longer in the history, and can skip the repeated ones in a playlist
- Windows notification when the queue finishes
- Optional icon next to the clock: the app keeps downloading after you close the window (off by default)
- Light and dark themes, or the same as Windows
- Spanish and English, or the same as Windows
- Automatic yt-dlp updates. If a site changed and the stable version fails, the app tries the nightly build

**Light**

| | Microcer Downloader | YT Downloader 1.1.1 (Electron) |
|---|---|---|
| Time to open | 47 ms | 362 ms |
| Private memory when idle | 6 MB | 64 MB |
| Installer | 8 MB, plus 100 MB of components on first launch | 131 MB |

Measured on the same Windows 11 computer, with the median of 7 launches. YT Downloader is the previous version of this project.

While downloading, the app itself stays under 20 MB, even with 2000 videos in the queue. The tools it runs use more: yt-dlp takes about 100 MB, and Deno up to 270 MB for a few seconds when it looks up a YouTube video. They close when the download ends.

## Updates

The app looks for a new version once a day and shows what changed. Nothing is installed without your permission, and you can turn the search off in the settings. Each release is signed, and the app rejects files that were modified. The portable version tells you about new versions and opens the download page.

## Privacy

The app has no accounts, ads or analytics. It connects only to the sites you download from and to GitHub, to get its components and updates. If you turn on the removal of sponsored parts, it also asks [SponsorBlock](https://sponsor.ajay.app), which receives a few characters of a hash instead of the link.

The app remembers what you downloaded to warn you about repeated videos. That record stays on your computer, and clearing the history deletes it too. The error log stays on your computer and does not include links, titles or your user name.

## Build

You need [Rust](https://rustup.rs) and the Visual Studio C++ tools with the Windows SDK.

```
cargo run
cargo build --release
```

The final executable is `target/release/MicrocerDownloader.exe`. It needs no other files.

To create the installer and the portable version in `dist/`, install [Inno Setup 6](https://jrsoftware.org/isinfo.php) and run:

```
powershell -ExecutionPolicy Bypass -File instalador\empaquetar.ps1
```

## Translations

Texts in Rust carry both languages together, with the `tr!` and `trf!` macros. Texts in the Slint files use `@tr` and are translated in `idiomas/en/LC_MESSAGES/microcer-downloader.po`. `cargo test` fails if a translation is missing.

## Release

1. Set the new version in `Cargo.toml`.
2. Describe the changes in `novedades/<version>.txt` and `novedades/<version>.en.txt` (Spanish and English, shown in the app) and `novedades/<version>.md` (for the release page).
3. Merge to `main` and push the tag `v<version>`. GitHub Actions tests, builds, signs and publishes it.

The `MICROCER_CLAVE_FIRMA` secret holds the private key. Its public half is in `src/actualizador.rs`, so changing the key leaves installed copies without updates.

## Test

```
cargo test
cargo test --test real -- --ignored
```

The second command uses the real tools and needs an internet connection. Running it many times in a row can make YouTube block the connection for a while.

## Responsible use

Only download content you own, that is freely licensed or that you have permission to use, and respect the terms of each site.

## License

[MIT](LICENSE) © 2026 Arian Cerna

Made with [Slint](https://slint.dev), under its royalty-free license. The licenses of all the included libraries are in `licencias.txt`, next to the installed app.

[yt-dlp](https://github.com/yt-dlp/yt-dlp), [ffmpeg](https://ffmpeg.org) and [Deno](https://deno.com) are separate programs with their own licenses. They are not part of this repository: the app downloads them from their official releases.

The screenshots show videos by [Blender](https://www.blender.org), such as Big Buck Bunny, © Blender Foundation, licensed under CC BY 3.0.
