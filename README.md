# Spotlit

[![CI](https://img.shields.io/github/actions/workflow/status/oksyd/spotlit/ci.yml?branch=main&event=push&label=CI)](https://github.com/oksyd/spotlit/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/oksyd/spotlit?display_name=tag&sort=semver&label=release)](https://github.com/oksyd/spotlit/releases/latest)
[![Rust](https://img.shields.io/badge/Rust-1.100.1%2B-000000?logo=rust&logoColor=white)](Cargo.toml)
[![Platforms](https://img.shields.io/badge/platform-Windows%2011%20%7C%20Ubuntu%2026.04-0078D4)](#install)

Spotlit collects and rotates wallpapers on Windows 11 and GNOME-based Linux desktops.

## Features

- Wallpaper previews, favorites, import, export, and search by source or keyword.
- Bing (US), Wikimedia Commons, NASA Earth Observatory, NASA Astronomy Picture of the Day, and Windows Spotlight on Windows.
- Choose sources independently for sync, rotation, and proxy use under **Settings > Sources & Downloads**. Favorites rotate independently.
- Manual lock screen application, daily selection, desktop following, and shuffled rotation.
- NASA sync selects the most recent matching landscape image within the configured lookback period.
- On-demand 7, 30, or 100-day history for enabled online sources. Older Bing dates use the [Bing Wallpaper Archive](https://github.com/npanuhin/Bing-Wallpaper-Archive) index; images come from Bing.
- GNOME extension for independent lock screen wallpapers, blur, and display settings.
- System tray, background operation, and verified updates in packaged builds.
- English, Simplified Chinese, and German interfaces, with light and dark themes.

## Install

Download the latest version from [GitHub Releases](https://github.com/oksyd/spotlit/releases/latest).

- **Windows 11:** Extract the Windows ZIP and run `spotlit.exe`.
- **Ubuntu 26.04 (GNOME 50):** Install the `.deb` package. For lock screen support, install and enable the GNOME extension under **Settings > Wallpaper & Lock Screen**.

Automatic wallpaper application is disabled by default.
