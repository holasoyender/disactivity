use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
#[cfg(target_os = "macos")]
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::Mutex;
use tauri::Manager;

const DISCORD_GAMES_API_URL: &str = "https://discord.com/api/v9/games/detectable";
const DISCORD_NON_GAMES_API_URL: &str = "https://discord.com/api/v9/applications/non-games/detectable";

// v2 invalidates the old cache, which filtered Steam-only catalog entries out.
// macOS uses a separate cache because its catalog is filtered to games with
// Discord's darwin (.app) executable rules.
#[cfg(target_os = "macos")]
const CACHE_FILE_NAME: &str = "disactivity_games_cache_v5_macos.json";
#[cfg(not(target_os = "macos"))]
const CACHE_FILE_NAME: &str = "disactivity_games_cache_v2.json";
const FAVORITES_FILE_NAME: &str = "disactivity_favorites.json";
const CACHE_EXPIRY_DAYS: i64 = 2;

// Embedded slave executable bytes (built in release mode)
#[cfg(target_os = "windows")]
const SLAVE_EXE: &[u8] = include_bytes!("../slave/target/release/slave.exe");
#[cfg(target_os = "macos")]
const SLAVE_EXE: &[u8] = include_bytes!("../slave/target/release/slave");

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
compile_error!("Disactivity currently supports Windows and macOS only");

/// Tracks a running game process
struct RunningGame {
    process: Child,
    temp_dir: PathBuf,
}

struct SteamCleanup {
    paths: Vec<PathBuf>,
    index: Option<(PathBuf, u32)>,
    empty_game_dir: Option<PathBuf>,
}

/// State to track all running game processes
struct AppState {
    running_games: Mutex<HashMap<String, RunningGame>>,
    steam_installs: Mutex<HashMap<String, SteamCleanup>>,
}

static STEAM_INDEX_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Executable {
    pub name: String,
    #[serde(default)]
    pub os: Option<String>,
    #[serde(default)]
    pub arguments: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Game {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub icon_hash: Option<String>,
    #[serde(default)]
    pub executables: Option<Vec<Executable>>,
    pub aliases: Vec<String>,
    #[serde(default)]
    pub third_party_skus: Vec<GameSku>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct GameSku {
    pub id: Option<String>,
    pub sku: Option<String>,
    pub distributor: String,
}

impl Game {
    fn steam_app_id(&self) -> Option<u32> {
        self.third_party_skus.iter().find(|sku| sku.distributor == "steam")
            .and_then(|sku| sku.id.as_ref().or(sku.sku.as_ref()))
            .and_then(|id| id.parse().ok())
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct CacheData {
    timestamp: DateTime<Utc>,
    games: Vec<Game>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct FetchGamesResponse {
    pub games: Vec<Game>,
    pub from_cache: bool,
    pub platform: String,
}

#[derive(Debug, Serialize)]
struct StartGameResponse {
    path: String,
    needs_discord_restart: bool,
}

fn get_cache_path() -> Option<PathBuf> {
    dirs::cache_dir().map(|p| p.join(CACHE_FILE_NAME))
}

fn read_cache() -> Option<CacheData> {
    let cache_path = get_cache_path()?;
    let content = fs::read_to_string(&cache_path).ok()?;
    serde_json::from_str(&content).ok()
}

fn write_cache(games: &[Game]) -> Result<(), String> {
    let cache_path = get_cache_path().ok_or("Could not determine cache directory")?;
    let cache_data = CacheData {
        timestamp: Utc::now(),
        games: games.to_vec(),
    };
    let content = serde_json::to_string(&cache_data).map_err(|e| e.to_string())?;
    fs::write(&cache_path, content).map_err(|e| e.to_string())?;
    Ok(())
}

fn is_cache_valid(cache: &CacheData) -> bool {
    let now = Utc::now();
    let cache_age = now.signed_duration_since(cache.timestamp);
    cache_age.num_days() < CACHE_EXPIRY_DAYS
}

// Favorites functions
fn get_favorites_path() -> Option<PathBuf> {
    dirs::config_dir().map(|p| p.join("disactivity").join(FAVORITES_FILE_NAME))
}

fn read_favorites() -> HashSet<String> {
    let Some(path) = get_favorites_path() else {
        return HashSet::new();
    };

    let Ok(content) = fs::read_to_string(&path) else {
        return HashSet::new();
    };

    serde_json::from_str(&content).unwrap_or_default()
}

fn write_favorites(favorites: &HashSet<String>) -> Result<(), String> {
    let path = get_favorites_path().ok_or("Could not determine config directory")?;

    // Ensure parent directory exists
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }

    let content = serde_json::to_string(favorites).map_err(|e| e.to_string())?;
    fs::write(&path, content).map_err(|e| e.to_string())?;
    Ok(())
}

async fn fetch_from_api() -> Result<Vec<Game>, String> {
    let client = reqwest::Client::new();
    let response_games = client
        .get(DISCORD_GAMES_API_URL)
        .header("User-Agent", "Disactivity/0.1.0")
        .send()
        .await
        .map_err(|e| format!("Failed to fetch games: {}", e))?;

    if !response_games.status().is_success() {
        return Err(format!("API returned status: {}", response_games.status()));
    }

    let response_non_games = client
        .get(DISCORD_NON_GAMES_API_URL)
        .header("User-Agent", "Disactivity/0.1.0")
        .send()
        .await
        .map_err(|e| format!("Failed to fetch games: {}", e))?;

    let mut games: Vec<Game> = response_games
        .json()
        .await
        .map_err(|e| format!("Failed to parse response: {}", e))?;

    if response_non_games.status().is_success() {
        let non_games: Vec<Game> = response_non_games
            .json()
            .await
            .map_err(|e| format!("Failed to parse response: {}", e))?;
        games.extend(non_games);
    }

    Ok(games.into_iter().filter(is_game_supported).collect())
}

/// Whether the game can be simulated on the current platform.
fn is_game_supported(game: &Game) -> bool {
    #[cfg(target_os = "macos")]
    {
        // On macOS a game works either through a concrete darwin .app rule
        // (regular Run) or through the Steam library mode when it has a Steam SKU.
        let executables = game.executables.as_deref().unwrap_or(&[]);
        select_best_executable(executables).is_some() || game.steam_app_id().is_some()
    }
    #[cfg(not(target_os = "macos"))]
    {
        game.executables.as_ref().map_or(false, |execs| !execs.is_empty()) || game.steam_app_id().is_some()
    }
}

#[tauri::command]
async fn fetch_games(force_refresh: bool) -> Result<FetchGamesResponse, String> {
    // Check cache first if not forcing refresh
    if !force_refresh {
        if let Some(cache) = read_cache() {
            if is_cache_valid(&cache) {
                return Ok(FetchGamesResponse {
                    games: cache.games,
                    from_cache: true,
                    platform: std::env::consts::OS.to_string(),
                });
            }
        }
    }

    // Fetch from API
    let games = fetch_from_api().await?;

    // Write to cache
    if let Err(e) = write_cache(&games) {
        eprintln!("Warning: Failed to write cache: {}", e);
    }

    Ok(FetchGamesResponse {
        games,
        from_cache: false,
        platform: std::env::consts::OS.to_string(),
    })
}

#[tauri::command]
fn get_cache_info() -> Option<String> {
    let cache = read_cache()?;
    Some(cache.timestamp.to_rfc3339())
}

/// Select the best executable for win32 platform
/// Filters by os == "win32", excludes paths starting with ">", and picks shortest path
#[cfg(target_os = "windows")]
fn select_best_executable(executables: &[Executable]) -> Option<String> {
    executables
        .iter()
        .filter(|exe| {
            // Must be win32
            exe.os.as_deref() == Some("win32")
            // Must not start with ">" (which indicates "starts with" pattern)
            && !exe.name.starts_with('>')
        })
        .min_by_key(|exe| {
            // Pick the one with fewest path separators, then shortest length
            let separators = exe.name.matches('/').count() + exe.name.matches('\\').count();
            (separators, exe.name.len())
        })
        .map(|exe| exe.name.clone())
}

/// Parsed representation of a Discord darwin `.app` executable rule.
/// Examples: "factorio.app", "_retail_/world of warcraft.app",
/// "move or die/love/osx32/love.app/contents/macos/love".
#[cfg(target_os = "macos")]
struct MacBundleSpec {
    bundle_parts: Vec<String>,
    executable_name: String,
}

#[cfg(target_os = "macos")]
fn parse_mac_executable(name: &str) -> Option<MacBundleSpec> {
    let normalized = name.trim().replace('\\', "/");
    let trimmed = normalized.trim_start_matches("./");
    // `>prefix` rules (e.g. >hl2_osx, >java) are not matched by Discord's
    // regular macOS application detection; those games can only be simulated
    // through the Steam library path when they have a Steam SKU.
    if trimmed.is_empty() || trimmed.starts_with('>') {
        return None;
    }

    let lower = trimmed.to_ascii_lowercase();
    let (bundle_rel, inner_exe) = if lower.ends_with(".app") {
        (trimmed, None)
    } else if let Some(idx) = lower.find(".app/") {
        let end = idx + 4;
        (&trimmed[..end], Some(&trimmed[end + 1..]))
    } else {
        return None;
    };

    let mut bundle_parts = Vec::new();
    for part in bundle_rel.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return None;
        }
        bundle_parts.push(part.to_string());
    }
    if bundle_parts.is_empty() {
        return None;
    }

    let bundle_name = bundle_parts.last()?;
    // Strip the ".app" suffix (case-insensitive) to get a default executable name.
    let stem = &bundle_name[..bundle_name.len().saturating_sub(4)];
    let default_exe = if stem.is_empty() { "app" } else { stem };

    let executable_name = match inner_exe {
        Some(inner) => {
            let mut parts = inner.split('/').filter(|p| !p.is_empty());
            let mut last = None;
            for part in parts.by_ref() {
                if part == "." {
                    continue;
                }
                if part == ".." {
                    return None;
                }
                last = Some(part);
            }
            last.unwrap_or(default_exe).to_string()
        }
        None => default_exe.to_string(),
    };

    if executable_name.contains('\0') {
        return None;
    }

    Some(MacBundleSpec {
        bundle_parts,
        executable_name,
    })
}

/// Select the best concrete macOS `.app` executable rule for the darwin platform.
#[cfg(target_os = "macos")]
fn select_best_executable(executables: &[Executable]) -> Option<String> {
    executables
        .iter()
        .filter(|exe| {
            exe.os.as_deref() == Some("darwin")
                && parse_mac_executable(&exe.name).is_some()
        })
        .min_by_key(|exe| {
            let separators = exe.name.matches('/').count() + exe.name.matches('\\').count();
            (separators, exe.name.len())
        })
        .map(|exe| exe.name.clone())
}

/// Resolve which executable rule to run for the current platform.
#[cfg(target_os = "windows")]
fn resolve_executable(selected: Option<String>, executables: &[Executable]) -> Result<String, String> {
    selected
        .or_else(|| select_best_executable(executables))
        .ok_or_else(|| "This game needs Steam library mode or has no suitable Windows executable".to_string())
}

#[cfg(target_os = "macos")]
fn resolve_executable(selected: Option<String>, executables: &[Executable]) -> Result<String, String> {
    match selected {
        Some(name) => {
            if parse_mac_executable(&name).is_some() {
                Ok(name)
            } else {
                Err("Selected executable is not a valid macOS (.app) entry from Discord's catalog".to_string())
            }
        }
        None => select_best_executable(executables)
            .ok_or_else(|| "This game has no macOS (.app) executable rule in Discord's catalog".to_string()),
    }
}

#[cfg(target_os = "macos")]
fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(target_os = "macos")]
fn slugify(value: &str) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if (ch == '-' || ch == '_' || ch == '.' || ch.is_whitespace()) && !out.ends_with('-') {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "app".to_string()
    } else {
        trimmed
    }
}

/// Split a Discord `arguments` rule string into process arguments.
#[cfg(target_os = "macos")]
fn split_command_line_arguments(input: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    for ch in input.chars() {
        match quote {
            Some(q) if ch == q => quote = None,
            Some(_) => current.push(ch),
            None if ch == '"' || ch == '\'' => quote = Some(ch),
            None if ch.is_whitespace() => {
                if !current.is_empty() {
                    args.push(std::mem::take(&mut current));
                }
            }
            None => current.push(ch),
        }
    }
    if !current.is_empty() {
        args.push(current);
    }
    args
}

/// Arguments attached to the chosen executable rule (some games rely on
/// command-line arguments to be identified by Discord).
#[cfg(target_os = "macos")]
fn arguments_for_executable(executables: &[Executable], exe_name: &str) -> Vec<String> {
    executables
        .iter()
        .find(|exe| exe.os.as_deref() == Some("darwin") && exe.name.eq_ignore_ascii_case(exe_name))
        .and_then(|exe| exe.arguments.as_deref())
        .map(split_command_line_arguments)
        .unwrap_or_default()
}

/// Turn a game name into a safe `.app` bundle/executable file name.
#[cfg(target_os = "macos")]
fn sanitize_mac_bundle_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|ch| match ch {
            '/' | '\\' | ':' => '-',
            ch if ch.is_control() => ' ',
            _ => ch,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.').trim();
    if trimmed.is_empty() {
        "Disactivity".to_string()
    } else {
        trimmed.chars().take(80).collect()
    }
}

/// Write a fake `.app` bundle containing the macOS slave binary.
#[cfg(target_os = "macos")]
fn write_mac_app_bundle(
    bundle_dir: PathBuf,
    executable_name: &str,
    app_stem: &str,
    game_id: &str,
    display_label: Option<&str>,
) -> Result<PathBuf, String> {
    let contents_dir = bundle_dir.join("Contents");
    let macos_dir = contents_dir.join("MacOS");
    fs::create_dir_all(&macos_dir)
        .map_err(|e| format!("Failed to create app bundle directories: {e}"))?;

    let final_exe_path = macos_dir.join(executable_name);
    fs::write(&final_exe_path, SLAVE_EXE)
        .map_err(|e| format!("Failed to write helper executable: {e}"))?;

    let mut permissions = fs::metadata(&final_exe_path)
        .map_err(|e| format!("Failed to read helper executable permissions: {e}"))?
        .permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&final_exe_path, permissions)
        .map_err(|e| format!("Failed to make helper executable runnable: {e}"))?;

    let safe_stem = if app_stem.is_empty() { "Disactivity" } else { app_stem };
    let display_name = display_label
        .filter(|value| !value.trim().is_empty())
        .unwrap_or(safe_stem);

    let identifier = format!(
        "com.disactivity.{}.{}",
        slugify(game_id),
        slugify(safe_stem)
    );

    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleExecutable</key>
    <string>{exe}</string>
    <key>CFBundleIdentifier</key>
    <string>{identifier}</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>{name}</string>
    <key>CFBundleDisplayName</key>
    <string>{display}</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>1.0</string>
    <key>CFBundleVersion</key>
    <string>1</string>
    <key>LSMinimumSystemVersion</key>
    <string>10.15</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSPrincipalClass</key>
    <string>NSApplication</string>
</dict>
</plist>
"#,
        exe = xml_escape(executable_name),
        identifier = xml_escape(&identifier),
        name = xml_escape(safe_stem),
        display = xml_escape(display_name),
    );

    fs::write(contents_dir.join("Info.plist"), plist)
        .map_err(|e| format!("Failed to write app bundle Info.plist: {e}"))?;

    Ok(final_exe_path)
}

/// Create a fake `.app` bundle matching a Discord darwin `.app` rule.
#[cfg(target_os = "macos")]
fn create_mac_app_bundle(
    base_dir: &std::path::Path,
    exe_path: &str,
    game_id: &str,
    display_label: Option<&str>,
) -> Result<PathBuf, String> {
    let spec = parse_mac_executable(exe_path)
        .ok_or_else(|| format!("Unsupported macOS executable rule: {exe_path}"))?;

    let mut bundle_dir = base_dir.to_path_buf();
    for part in &spec.bundle_parts {
        bundle_dir.push(part);
    }
    let bundle_name = spec.bundle_parts.last().expect("validated bundle parts");
    let app_stem = &bundle_name[..bundle_name.len().saturating_sub(4)];

    write_mac_app_bundle(
        bundle_dir,
        &spec.executable_name,
        app_stem,
        game_id,
        display_label,
    )
}

/// Create a generic `.app` bundle for Steam library mode when the game has no
/// darwin `.app` rule. Discord associates running apps located inside the
/// Steam game folder with the registered Steam app id.
#[cfg(target_os = "macos")]
fn create_generic_mac_app_bundle(
    base_dir: &std::path::Path,
    game_id: &str,
    game_name: &str,
) -> Result<PathBuf, String> {
    let stem = sanitize_mac_bundle_name(game_name);
    let bundle_dir = base_dir.join(format!("{stem}.app"));
    write_mac_app_bundle(bundle_dir, &stem, &stem, game_id, Some(game_name))
}

/// Create the directory structure and place the slave executable
#[cfg(target_os = "windows")]
fn setup_game_executable(game_id: &str, exe_path: &str) -> Result<(PathBuf, PathBuf), String> {
    // Get system temp directory
    let temp_base = std::env::temp_dir().join("disactivity").join(game_id);

    // Parse the executable path and create directory structure
    // exe_path might be something like "path/to/game.exe" or just "game.exe"
    let exe_path_normalized = exe_path.replace('\\', "/");
    let path_parts: Vec<&str> = exe_path_normalized.split('/').collect();

    // Create the full path including directories
    let mut full_dir = temp_base.clone();
    for part in &path_parts[..path_parts.len().saturating_sub(1)] {
        if !part.is_empty() {
            full_dir = full_dir.join(part);
        }
    }

    // Create all directories
    fs::create_dir_all(&full_dir).map_err(|e| format!("Failed to create directories: {}", e))?;

    // Get the executable filename
    let exe_filename = path_parts.last().ok_or("Invalid executable path")?;
    let final_exe_path = full_dir.join(exe_filename);

    // Write the slave executable
    fs::write(&final_exe_path, SLAVE_EXE)
        .map_err(|e| format!("Failed to write executable: {}", e))?;

    Ok((temp_base, final_exe_path))
}

/// Create a fake macOS .app bundle inside the temp directory.
#[cfg(target_os = "macos")]
fn setup_game_executable(game_id: &str, exe_path: &str) -> Result<(PathBuf, PathBuf), String> {
    let temp_base = std::env::temp_dir().join("disactivity").join(game_id);
    match create_mac_app_bundle(&temp_base, exe_path, game_id, None) {
        Ok(final_exe_path) => Ok((temp_base, final_exe_path)),
        Err(error) => {
            let _ = fs::remove_dir_all(&temp_base);
            Err(error)
        }
    }
}

#[cfg(target_os = "windows")]
fn find_steam_root() -> Result<PathBuf, String> {
    let mut candidates = Vec::new();
    if let Some(p) = std::env::var_os("ProgramFiles(x86)") { candidates.push(PathBuf::from(p).join("Steam")); }
    if let Some(p) = std::env::var_os("ProgramFiles") { candidates.push(PathBuf::from(p).join("Steam")); }
    if let Some(p) = std::env::var_os("LOCALAPPDATA") { candidates.push(PathBuf::from(p).join("Programs/Steam")); }
    if let Ok(output) = Command::new("reg").args(["query", r"HKCU\Software\Valve\Steam", "/v", "SteamPath"]).output() {
        let text = String::from_utf8_lossy(&output.stdout);
        if let Some(path) = text.lines().find(|line| line.contains("SteamPath"))
            .and_then(|line| line.split_whitespace().last()) {
            candidates.push(PathBuf::from(path.replace('/', "\\")));
        }
    }
    candidates.push(PathBuf::from(r"C:\Program Files (x86)\Steam"));
    candidates.into_iter().find(|p| p.join("steamapps").join("libraryfolders.vdf").is_file())
        .ok_or_else(|| "Steam was not found in the standard Windows locations".to_string())
}

#[cfg(target_os = "macos")]
fn find_steam_root() -> Result<PathBuf, String> {
    let mut candidates = Vec::new();
    if let Some(home) = dirs::home_dir() {
        candidates.push(home.join("Library").join("Application Support").join("Steam"));
    }
    candidates.into_iter().find(|p| p.join("steamapps").join("libraryfolders.vdf").is_file())
        .ok_or_else(|| "Steam was not found at ~/Library/Application Support/Steam".to_string())
}

fn add_steam_library_index(path: &PathBuf, app_id: u32) -> Result<bool, String> {
    let _lock = STEAM_INDEX_LOCK.lock().map_err(|e| e.to_string())?;
    let mut content = fs::read_to_string(path).map_err(|e| format!("Could not read Steam library index: {e}"))?;
    let marker = "\"apps\"";
    let key = format!("\"{app_id}\"");
    let Some(apps_at) = content.find(marker) else { return Err("Steam library index has an unsupported format".into()); };
    let open = content[apps_at + marker.len()..].find('{').map(|i| apps_at + marker.len() + i)
        .ok_or("Steam library index has an invalid apps section")?;
    let mut depth = 0i32;
    let mut quoted = false;
    let mut escaped = false;
    let mut close = None;
    for (offset, byte) in content.as_bytes().iter().enumerate().skip(open) {
        if quoted {
            if escaped { escaped = false; }
            else if *byte == b'\\' { escaped = true; }
            else if *byte == b'"' { quoted = false; }
        } else if *byte == b'"' { quoted = true; }
        else if *byte == b'{' { depth += 1; }
        else if *byte == b'}' { depth -= 1; if depth == 0 { close = Some(offset); break; } }
    }
    let close = close.ok_or("Steam library index has unbalanced braces")?;
    let section = &content[open + 1..close];
    if section.lines().any(|line| line.trim_start().starts_with(&key)) { return Ok(false); }
    content.insert_str(close, &format!("\n\t\t\t{key}\t\"0\""));
    fs::write(path, content).map_err(|e| format!("Could not update Steam library index: {e}"))?;
    Ok(true)
}

fn remove_steam_library_index(path: &PathBuf, app_id: u32) {
    let Ok(_lock) = STEAM_INDEX_LOCK.lock() else { return; };
    if let Ok(content) = fs::read_to_string(path) {
        let key = format!("\"{app_id}\"");
        let updated = content.split_inclusive('\n')
            .filter(|line| !line.trim_start().starts_with(&key))
            .fold(String::new(), |mut output, line| { output.push_str(line); output });
        let _ = fs::write(path, updated);
    }
}

fn setup_steam_executable(app_id: u32, game_name: &str, mac_executable: Option<&str>) -> Result<(PathBuf, PathBuf, Vec<PathBuf>, Option<(PathBuf, u32)>, Option<PathBuf>), String> {
    let root = find_steam_root()?;
    let steamapps = root.join("steamapps");
    let manifest = steamapps.join(format!("appmanifest_{app_id}.acf"));
    let (game_dir, cleanup_paths) = if manifest.exists() {
        let contents = fs::read_to_string(&manifest).map_err(|e| format!("Could not read Steam game manifest: {e}"))?;
        let install_dir = contents.lines().find_map(|line| {
            let rest = line.trim().strip_prefix("\"installdir\"")?.trim();
            let value = rest.trim_matches('"');
            (!value.is_empty() && !value.contains('/') && !value.contains('\\') && value != "." && value != "..").then(|| value.to_string())
        }).ok_or("Steam manifest has no safe install directory")?;
        (steamapps.join("common").join(install_dir), Vec::new())
    } else {
        let install_dir = format!("Disactivity_{app_id}");
        let game_dir = steamapps.join("common").join(&install_dir);
        let safe_name: String = game_name.chars().filter(|c| !matches!(c, '"' | '\n' | '\r')).collect();
        let acf = format!("\"AppState\"\n{{\n\t\"appid\"\t\"{app_id}\"\n\t\"universe\"\t\"1\"\n\t\"name\"\t\"{safe_name}\"\n\t\"StateFlags\"\t\"4\"\n\t\"installdir\"\t\"{install_dir}\"\n\t\"AutoUpdateBehavior\"\t\"1\"\n}}\n");
        fs::write(&manifest, acf).map_err(|e| format!("Failed to register Steam game: {e}"))?;
        (game_dir, vec![manifest])
    };
    let library_index = steamapps.join("libraryfolders.vdf");
    let index_added = match add_steam_library_index(&library_index, app_id) {
        Ok(added) => added,
        Err(error) => { for path in &cleanup_paths { let _ = fs::remove_file(path); } return Err(error); }
    };
    let temp_dir = game_dir.join("_disactivity");
    let game_dir_was_missing = !game_dir.exists();
    if let Err(e) = fs::create_dir_all(&temp_dir) {
        if index_added { remove_steam_library_index(&library_index, app_id); }
        for path in &cleanup_paths { let _ = fs::remove_file(path); }
        if game_dir_was_missing { let _ = fs::remove_dir(&game_dir); }
        return Err(format!("Failed to create Steam game directory: {e}"));
    }

    #[cfg(target_os = "windows")]
    let exe_path_result: Result<PathBuf, String> = {
        let _ = mac_executable;
        let exe_path = temp_dir.join("game.exe");
        fs::write(&exe_path, SLAVE_EXE)
            .map(|_| exe_path)
            .map_err(|e| format!("Failed to write Steam activity process: {e}"))
    };

    #[cfg(target_os = "macos")]
    let exe_path_result: Result<PathBuf, String> = match mac_executable {
        Some(exe_rel) => create_mac_app_bundle(&temp_dir, exe_rel, &app_id.to_string(), Some(game_name)),
        None => create_generic_mac_app_bundle(&temp_dir, &app_id.to_string(), game_name),
    };

    let exe_path = match exe_path_result {
        Ok(path) => path,
        Err(e) => {
            let _ = fs::remove_dir_all(&temp_dir);
            if game_dir_was_missing { let _ = fs::remove_dir(&game_dir); }
            if index_added { remove_steam_library_index(&library_index, app_id); }
            for path in &cleanup_paths { let _ = fs::remove_file(path); }
            return Err(e);
        }
    };

    // Existing installs keep their manifest intact. For uninstalled titles only the
    // temporary manifest and isolated folder created above are removed on stop.
    Ok((temp_dir, exe_path, cleanup_paths, if index_added { Some((library_index, app_id)) } else { None }, if game_dir_was_missing { Some(game_dir) } else { None }))
}

/// Clean up a game's temp directory
fn cleanup_game(temp_dir: &PathBuf) -> Result<(), String> {
    if temp_dir.exists() {
        fs::remove_dir_all(temp_dir).map_err(|e| format!("Failed to cleanup: {}", e))?;
    }
    Ok(())
}

#[tauri::command]
fn start_game(
    game_id: String,
    executables: Vec<Executable>,
    selected_executable: Option<String>,
    steam_app_id: Option<u32>,
    game_name: Option<String>,
    state: tauri::State<'_, AppState>,
) -> Result<StartGameResponse, String> {
    // Check if game is already running
    {
        let running = state.running_games.lock().map_err(|e| e.to_string())?;
        if running.contains_key(&game_id) {
            return Err("Game is already running".to_string());
        }
    }

    // Use the selected executable if provided, otherwise auto-select the best one
    let (temp_dir, final_exe_path, cleanup_paths, steam_index, empty_game_dir, rule_for_args) = if let Some(app_id) = steam_app_id {
        #[cfg(target_os = "windows")]
        let steam_executable: Option<String> = {
            let _ = (&executables, &selected_executable);
            None
        };
        #[cfg(target_os = "macos")]
        let steam_executable: Option<String> = selected_executable
            .clone()
            .filter(|name| parse_mac_executable(name).is_some())
            .or_else(|| select_best_executable(&executables));
        let rule_for_args = steam_executable.clone();
        let (dir, exe, cleanup, index, parent) = setup_steam_executable(app_id, game_name.as_deref().unwrap_or("Game"), steam_executable.as_deref())?;
        (dir, exe, cleanup, index, parent, rule_for_args)
    } else {
        let exe_path = resolve_executable(selected_executable, &executables)?;
        let rule_for_args = Some(exe_path.clone());
        let (dir, exe) = setup_game_executable(&game_id, &exe_path)?;
        (dir, exe, Vec::new(), None, None, rule_for_args)
    };

    let needs_discord_restart = steam_index.is_some();

    // Start the process
    let mut command = Command::new(&final_exe_path);
    #[cfg(target_os = "macos")]
    if let Some(rule) = rule_for_args.as_deref() {
        let args = arguments_for_executable(&executables, rule);
        if !args.is_empty() {
            command.args(&args);
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = &rule_for_args;
    let process = command
        .spawn()
        .map_err(|e| {
            // Cleanup on failure
            for path in &cleanup_paths { let _ = fs::remove_file(path); }
            if let Some((path, app_id)) = &steam_index { remove_steam_library_index(path, *app_id); }
            if let Some(path) = &empty_game_dir { let _ = fs::remove_dir(path); }
            let _ = cleanup_game(&temp_dir);
            format!("Failed to start process: {}", e)
        })?;

    // Keep Steam registration while this app remains open. Discord scans Steam on
    // startup, so removing it on every Stop would force another Discord restart.
    if !cleanup_paths.is_empty() || steam_index.is_some() || empty_game_dir.is_some() {
        if let Ok(mut installs) = state.steam_installs.lock() {
            installs.entry(game_id.clone()).or_insert(SteamCleanup {
                paths: cleanup_paths,
                index: steam_index,
                empty_game_dir,
            });
        }
    }

    // Store the running game
    let mut running = state.running_games.lock().map_err(|e| e.to_string())?;
    running.insert(
        game_id.clone(),
        RunningGame {
            process,
            temp_dir,
        },
    );

    Ok(StartGameResponse {
        path: final_exe_path.to_string_lossy().to_string(),
        needs_discord_restart,
    })
}

#[tauri::command]
fn stop_game(game_id: String, state: tauri::State<'_, AppState>) -> Result<(), String> {
    let mut running = state.running_games.lock().map_err(|e| e.to_string())?;

    if let Some(mut game) = running.remove(&game_id) {
        // Kill the process
        let _ = game.process.kill();
        let _ = game.process.wait();
        // Cleanup temp directory
        cleanup_game(&game.temp_dir)?;
    }

    Ok(())
}

#[tauri::command]
fn get_running_games(state: tauri::State<'_, AppState>) -> Result<Vec<String>, String> {
    let running = state.running_games.lock().map_err(|e| e.to_string())?;
    Ok(running.keys().cloned().collect())
}

#[tauri::command]
fn get_favorites() -> Vec<String> {
    read_favorites().into_iter().collect()
}

#[tauri::command]
fn add_favorite(game_id: String) -> Result<(), String> {
    let mut favorites = read_favorites();
    favorites.insert(game_id);
    write_favorites(&favorites)
}

#[tauri::command]
fn remove_favorite(game_id: String) -> Result<(), String> {
    let mut favorites = read_favorites();
    favorites.remove(&game_id);
    write_favorites(&favorites)
}

#[tauri::command]
fn toggle_favorite(game_id: String) -> Result<bool, String> {
    let mut favorites = read_favorites();
    let is_favorite = if favorites.contains(&game_id) {
        favorites.remove(&game_id);
        false
    } else {
        favorites.insert(game_id);
        true
    };
    write_favorites(&favorites)?;
    Ok(is_favorite)
}

/// Stop all running games and cleanup
fn cleanup_all_games(state: &AppState) {
    if let Ok(mut running) = state.running_games.lock() {
        for (_, mut game) in running.drain() {
            let _ = game.process.kill();
            let _ = game.process.wait();
            let _ = cleanup_game(&game.temp_dir);
        }
    }

    if let Ok(mut installs) = state.steam_installs.lock() {
        for (_, install) in installs.drain() {
            for path in &install.paths { let _ = fs::remove_file(path); }
            if let Some((path, app_id)) = &install.index { remove_steam_library_index(path, *app_id); }
            if let Some(path) = &install.empty_game_dir { let _ = fs::remove_dir(path); }
        }
    }

    // Also cleanup the base disactivity temp directory if it exists
    let temp_base = std::env::temp_dir().join("disactivity");
    if temp_base.exists() {
        let _ = fs::remove_dir_all(&temp_base);
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .manage(AppState {
            running_games: Mutex::new(HashMap::new()),
            steam_installs: Mutex::new(HashMap::new()),
        })
        .invoke_handler(tauri::generate_handler![
            fetch_games,
            get_cache_info,
            start_game,
            stop_game,
            get_running_games,
            get_favorites,
            add_favorite,
            remove_favorite,
            toggle_favorite
        ])
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { .. } = event {
                // Cleanup all games when window is closed
                if let Some(state) = window.try_state::<AppState>() {
                    cleanup_all_games(state.inner());
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(all(test, target_os = "macos"))]
mod macos_tests {
    use super::*;

    #[test]
    fn parses_supported_darwin_app_rules() {
        let simple = parse_mac_executable("factorio.app").expect("simple .app should parse");
        assert_eq!(simple.bundle_parts, vec!["factorio.app"]);
        assert_eq!(simple.executable_name, "factorio");

        let nested = parse_mac_executable("_retail_/world of warcraft.app").expect("nested .app should parse");
        assert_eq!(nested.bundle_parts, vec!["_retail_", "world of warcraft.app"]);
        assert_eq!(nested.executable_name, "world of warcraft");

        let inner = parse_mac_executable("move or die/love/osx32/love.app/contents/macos/love")
            .expect("inner executable rule should parse");
        assert_eq!(inner.bundle_parts, vec!["move or die", "love", "osx32", "love.app"]);
        assert_eq!(inner.executable_name, "love");

        // Prefix rules and non-.app rules are not used by normal macOS detection.
        assert!(parse_mac_executable(">hl2_osx").is_none());
        assert!(parse_mac_executable(">java").is_none());
        assert!(parse_mac_executable("game.exe").is_none());
        assert!(parse_mac_executable("../evil.app").is_none());
        assert!(parse_mac_executable("dir/../../evil.app").is_none());
    }

    #[test]
    fn selects_only_darwin_app_executables_and_arguments() {
        let executables = vec![
            Executable { name: "game.exe".into(), os: Some("win32".into()), arguments: None },
            Executable { name: ">hl2_osx".into(), os: Some("darwin".into()), arguments: Some("-game hl2".into()) },
            Executable { name: "factorio.app".into(), os: Some("darwin".into()), arguments: Some("-x y".into()) },
        ];
        assert_eq!(select_best_executable(&executables).as_deref(), Some("factorio.app"));
        assert_eq!(arguments_for_executable(&executables, "factorio.app"), vec!["-x", "y"]);

        let only_prefix = vec![
            Executable { name: ">hl2_osx".into(), os: Some("darwin".into()), arguments: None },
        ];
        assert_eq!(select_best_executable(&only_prefix), None);
    }

    #[test]
    fn splits_rule_arguments() {
        assert_eq!(split_command_line_arguments("-game hl2"), vec!["-game", "hl2"]);
        assert_eq!(split_command_line_arguments("  -game   tf  "), vec!["-game", "tf"]);
        assert_eq!(split_command_line_arguments("-name \"My Game\" -x"), vec!["-name", "My Game", "-x"]);
        assert!(split_command_line_arguments("   ").is_empty());
    }

    #[test]
    fn creates_generic_app_bundle_for_steam() {
        let base = std::env::temp_dir().join(format!("disactivity-test-generic-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let exe_path = create_generic_mac_app_bundle(&base, "413150", "Stardew Valley")
            .expect("generic Steam bundle should be created");
        assert_eq!(exe_path, base.join("Stardew Valley.app/Contents/MacOS/Stardew Valley"));
        let plist = fs::read_to_string(base.join("Stardew Valley.app/Contents/Info.plist")).unwrap();
        assert!(plist.contains("<key>CFBundleExecutable</key>"));
        assert!(plist.contains("<string>Stardew Valley</string>"));
        assert!(plist.contains("com.disactivity.413150.stardew-valley"));
        assert!(fs::metadata(&exe_path).unwrap().permissions().mode() & 0o111 != 0);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    #[ignore = "requires a logged-in macOS GUI session"]
    fn launches_created_app_bundle() {
        let base = std::env::temp_dir().join(format!("disactivity-test-{}", std::process::id()));
        let exe_path = create_mac_app_bundle(&base, "_retail_/world of warcraft.app", "356875762940379136", None)
            .expect("bundle should be created");
        assert!(exe_path.ends_with("_retail_/world of warcraft.app/Contents/MacOS/world of warcraft"));
        let plist = fs::read_to_string(exe_path.parent().unwrap().parent().unwrap().join("Info.plist")).unwrap();
        assert!(plist.contains("<key>CFBundleExecutable</key>"));
        assert!(plist.contains("<string>world of warcraft</string>"));
        assert!(plist.contains("com.disactivity.356875762940379136.world-of-warcraft"));

        let mut child = Command::new(&exe_path).spawn().expect("bundle executable should launch");
        std::thread::sleep(std::time::Duration::from_millis(900));
        assert!(child.try_wait().unwrap().is_none(), "helper process exited early");
        let output = Command::new("lsappinfo")
            .args(["info", "-only", "bundleID", &child.id().to_string()])
            .output()
            .expect("lsappinfo should run");
        let info = String::from_utf8_lossy(&output.stdout);
        assert!(
            info.contains("com.disactivity.356875762940379136.world-of-warcraft"),
            "LaunchServices did not register the fake app bundle: {info}"
        );

        let _ = child.kill();
        let _ = child.wait();
        let _ = fs::remove_dir_all(&base);
    }
}
