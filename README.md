# Microcer Downloader

![Microcer Downloader](assets/microcer_horizontal.png)

Desktop app for Windows 10 and 11 that downloads videos and music. Built in Rust with a native Slint interface: no Electron, no embedded browser. The app interface is in Spanish.

> Work in progress.

## Features

- Paste a link to see its thumbnail, title, duration and approximate size
- Video as MP4, MKV or WebM, up to 4K
- Music as MP3, M4A, Opus, WAV or FLAC, with cover art
- Subtitles inside the video or as a separate `.srt` file
- Download only part of a video or song
- Download whole playlists or only the videos you pick, each playlist in its own folder
- Download queue with 1 to 4 simultaneous downloads
- Pause, resume and pick up where you left off, even after closing the app
- Automatic retries with growing delays when the connection drops
- Optional speed limit
- Offers to search the video link you just copied; nothing is searched until you accept
- Windows notification when the queue finishes
- Optional cookies, from Firefox or a file, for videos that need your account (off by default)
- Light and dark themes, or the same as Windows
- Clear error messages with a suggested fix and technical details
- Download history and settings
- Automatic yt-dlp updates

On first launch the app downloads yt-dlp, ffmpeg and Deno (about 100 MB) and verifies them with SHA-256.

## Build

You need [Rust](https://rustup.rs) and the Visual Studio C++ tools with the Windows SDK.

```
cargo run
cargo build --release
```

The final executable is `target/release/MicrocerDownloader.exe`. It needs no other files.

## Installer and portable version

You need [Inno Setup 6](https://jrsoftware.org/isinfo.php) for the installer.

```
powershell -ExecutionPolicy Bypass -File instalador\empaquetar.ps1
```

This creates two files in `dist/`:

- `MicrocerDownloader-<version>-instalador.exe` installs the app for the current user, without administrator rights, and adds shortcuts and an uninstaller. When uninstalling, you choose whether to delete your settings and history. Your videos and music are never touched.
- `MicrocerDownloader-<version>-portable.zip` needs no installation. Unzip it in any folder you can write to: the app keeps its settings, history and components in `datos`, next to the executable.

The files are not signed yet, so Windows may show an "unknown publisher" warning.

## Test

```
cargo test
cargo test --test real -- --ignored
```

The second command uses the real tools and needs an internet connection.

## Responsible use

Only download content you own, that is freely licensed or that you have permission to use, and respect the terms of each site.

## Credits

Made with [Slint](https://slint.dev), [yt-dlp](https://github.com/yt-dlp/yt-dlp), [ffmpeg](https://ffmpeg.org) and [Deno](https://deno.com).
