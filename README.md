# Spotlit

[![CI](https://img.shields.io/github/actions/workflow/status/oksyd/spotlit/ci.yml?branch=main&event=push&label=CI)](https://github.com/oksyd/spotlit/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/oksyd/spotlit?display_name=tag&sort=semver&label=release)](https://github.com/oksyd/spotlit/releases/latest)
[![Rust](https://img.shields.io/badge/Rust-1.100.1%2B-000000?logo=rust&logoColor=white)](Cargo.toml)
[![Platforms](https://img.shields.io/badge/platform-Windows%2011%20%7C%20Ubuntu%2026.04-0078D4)](#install)

Spotlit is an open-source lock screen wallpaper manager for **Windows 11** and **Linux with GNOME**. Collect 4K wallpapers from Bing, Wikimedia Commons, and NASA, then rotate your favorites without changing your desktop.

[Download the latest release](https://github.com/oksyd/spotlit/releases/latest) · [Installation](#install)

![Spotlit previewing an alpine landscape beside the wallpaper library](.github/assets/spotlit.png)

## Install

| Platform | Installation |
| --- | --- |
| Windows 11 (x64) | Extract the Windows ZIP and run `spotlit.exe`. |
| Ubuntu 26.04 (amd64, GNOME 50) | Install the `.deb` package. In Spotlit, open **Settings > Wallpaper & Lock Screen** to install and enable the GNOME extension. |

Automatic changes are **off by default**. To set a wallpaper once, select a photo and choose **Apply to Lock Screen**.

## Features

- **Lock screen:** Follow your desktop, use a daily photo, or shuffle your library. On GNOME, adjust blur and show photo credits.
- **Sources:** Choose which sources to sync, rotate, or access through a proxy. Both NASA Earth Observatory and Astronomy Picture of the Day are available. On Windows, you can also save Windows Spotlight photos.
- **Downloads:** Match your display resolution or choose 1080p or 4K and above. Look back 7, 30, or 100 days for missing wallpapers.
- **Library:** Search by keyword, filter by source, zoom in, and import or export images.

Spotlit supports light and dark themes and is available in English, Simplified Chinese, and German.

For older Bing wallpapers, Spotlit uses the [Bing Wallpaper Archive](https://github.com/npanuhin/Bing-Wallpaper-Archive) to find image URLs and downloads the images directly from Bing.
