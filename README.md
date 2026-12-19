<p align="center">
  <img src="public/icon.png" alt="Disactivity Logo" width="128" height="128">
</p>

<h1 align="center">Disactivity</h1>

<p align="center">
  <strong>Discord Activity Simulator</strong><br>
  Simulate game activity on Discord by running fake game processes that Discord can detect.
</p>

<p align="center">
  <a href="https://github.com/holasoyender/disactivity/releases/latest">
    <img src="https://img.shields.io/github/v/release/holasoyender/disactivity?style=flat-square" alt="Latest Release">
  </a>
  <a href="https://github.com/holasoyender/disactivity/blob/master/LICENSE">
    <img src="https://img.shields.io/github/license/holasoyender/disactivity?style=flat-square" alt="License">
  </a>
</p>

---

## 📖 Description

**Disactivity** is a lightweight desktop application that allows you to simulate playing any game on Discord. Simply select a game from the list, click "Run", and Discord will display that you're playing the selected game - without actually having it installed.

The app fetches the complete list of detectable games directly from Discord's API, so you have access to thousands of games to choose from.

<p align="center">
  <img src="public/banner.png" alt="Disactivity Logo">
</p>

## ✨ Features

- 🎮 **Thousands of Games** - Browse and search through Discord's complete detectable games database
- ⭐ **Favorites** - Mark your most-used games for quick access
- 🧩 **Steam library detection** - Run catalog games through Steam App IDs when Discord has no executable rule
- 🔄 **Auto-Updates** - Built-in updater to keep the app up to date (WIP)
- 🌐 **Multi-language** - Available in English and Spanish

## 📥 Download

Download the latest version from the [GitHub Releases](https://github.com/holasoyender/disactivity/releases/latest) page.

> **macOS notes:** On macOS, games work in two ways:
> - **Normal Run:** Discord detects the fake `.app` bundle using its catalog `darwin` executable rules (about 68 entries, e.g. Factorio, Terraria, Hollow Knight: Silksong, World of Warcraft).
> - **Run via Steam library:** any game with a Steam SKU in Discord's catalog can be simulated by registering a fake Steam manifest and launching a fake `.app` bundle inside the Steam game folder. This covers around 20,000 games on macOS, including Windows-only titles. It requires Steam installed at `~/Library/Application Support/Steam`.
>
> Discord's `>prefix` rules (e.g. `>hl2_osx`, `>java`) are not matched by regular macOS detection, so games that only have those rules use Steam library mode (Half-Life 2, Garry's Mod, Team Fortress 2, Left 4 Dead 2); Minecraft, which has no Steam SKU, is not available on macOS.


## 🚀 How It Works

1. **Launch Disactivity** - Open the application
2. **Browse Games** - Scroll through the list or use the search bar to find a specific game
3. **Start Playing** - Click the "Run" button on any game card
4. **Discord Detection** - Discord will automatically detect and display the game activity on your profile
5. **Stop Anytime** - Click "Stop" to end the simulated activity

### Technical Details

For games with executable rules, Disactivity works by:
1. Fetching the list of detectable games from Discord's API
2. When you select a game, it creates a temporary executable with the same name as the game's actual executable
3. Discord's game detection scans for running processes with known executable names
4. Discord recognizes the process and displays the game activity on your profile
5. When stopped, the temporary files are automatically cleaned up

On macOS, Disactivity creates a temporary `.app` bundle matching the game's `darwin` executable rule (for example `factorio.app`, `_retail_/world of warcraft.app`). When a rule carries `arguments` in Discord's catalog, they are passed to the helper process command line. The bundle embeds a small AppKit helper (the slave executable) that registers as a regular application, so the fake app shows up in `NSWorkspace.runningApplications` and Discord detects it as running. The bundle is deleted when you stop the game. Games that only have `>prefix` rules (for example `>hl2_osx`) are not detected through this path.

Games with a Steam SKU in Discord's catalog can be run with **Run via Steam library**. Disactivity creates a temporary Steam app manifest and library index entry for games that are not installed. The process file is removed when stopped; the registration stays available until Disactivity closes so later runs do not require another Discord restart. For an already installed game, it places the temporary process in a reserved `_disactivity` subfolder and leaves the game's manifest and files intact. When a new Steam entry is registered, restart Discord once to reload its Steam library. On macOS, Steam library detection uses the same manifest/files and works for any catalog game with a Steam SKU; if the game has no darwin `.app` rule, a generic `<Game Name>.app` bundle is created inside the Steam game folder. Steam data must exist at `~/Library/Application Support/Steam`.

## 🔧 Building from Source

### Prerequisites

- [Bun](https://bun.sh/)
- [Rust](https://www.rust-lang.org/tools/install) (latest stable)
- On macOS: Xcode Command Line Tools (`xcode-select --install`) for clang and the Cocoa/AppKit frameworks

### Build Steps

1. **Clone the repository**
   ```bash
   git clone https://github.com/holasoyender/disactivity.git
   cd disactivity
   ```

2. **Install dependencies**
   ```bash
   bun install
   ```

3. **Build the slave executable** (required before building the main app)
   ```bash
   cd src-tauri/slave
   cargo build --release
   cd ../..
   ```
   On Windows this produces `src-tauri/slave/target/release/slave.exe`, on macOS `src-tauri/slave/target/release/slave`. The main app embeds the file at compile time.

4. **Run in development mode**
   ```bash
   bun run tauri dev
   ```

5. **Build for production**
   ```bash
   bun run tauri build
   ```

The built application will be available in `src-tauri/target/release/bundle/` (on macOS: `bundle/macos/Disactivity.app` and `bundle/dmg/Disactivity_*.dmg`).

> The updater artifacts require a signing key (`TAURI_SIGNING_PRIVATE_KEY`). For a local build without keys, disable updater artifacts:
> ```bash
> bun run tauri build --config '{"bundle":{"createUpdaterArtifacts":false}}'
> ```

## 📁 Project Structure

```
disactivity/
├── src/                    # Frontend (React + TypeScript)
│   ├── components/         # UI Components
│   ├── i18n/              # Internationalization
│   │   └── locales/       # Translation files
│   └── lib/               # Utilities
├── src-tauri/             # Backend (Rust + Tauri)
│   ├── src/               # Rust source code
│   ├── slave/             # Slave executable (the fake game process)
│   └── icons/             # Application icons
└── public/                # Static assets
```

## 🛡️ Privacy & Safety

- **No data collection** - Disactivity does not collect or send any personal data
- **Open source** - All code is publicly available for review
- **Local only** - The only network requests are to Discord's public API to fetch the games list

## ⚠️ Disclaimer

This application is for entertainment purposes only. Use responsibly and in accordance with Discord's Terms of Service.

## 📄 License

This project is licensed under the MIT License - see the [LICENSE](LICENSE) file for details.

## 🤝 Contributing

Contributions are welcome! Feel free to open issues or submit pull requests.

---

<p align="center">
  Made with ❤️ by <a href="https://github.com/holasoyender">holasoyender</a>
</p>

