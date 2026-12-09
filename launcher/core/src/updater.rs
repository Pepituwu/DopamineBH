use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const DEFAULT_GITHUB_REPO: &str = "Dopamine-Apostols/Dopamine";
pub const CRATE_VERSION: &str = env!("CARGO_PKG_VERSION");

const ALLOWED_HTTPS_HOSTS: &[&str] = &[
    "api.github.com",
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
    "codeload.github.com",
    "raw.githubusercontent.com",
    "sh.rustup.rs",
    "win.rustup.rs",
    "static.rust-lang.org",
];

#[derive(Debug, Clone, Deserialize)]
pub struct ReleaseAsset {
    pub name: String,
    pub browser_download_url: String,
    #[serde(default)]
    pub size: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GitHubRelease {
    pub tag_name: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub published_at: String,
    #[serde(default)]
    pub html_url: String,
    #[serde(default)]
    pub assets: Vec<ReleaseAsset>,
}

#[derive(Debug, Clone)]
pub struct UpdateCheckResult {
    pub repo: String,
    pub installed_version: String,
    pub latest_tag: String,
    pub release_name: String,
    pub published_at: String,
    pub notes: String,
    pub html_url: String,
    pub expected_asset_name: String,
    pub updater_asset: Option<ReleaseAsset>,
    pub checksums_asset: Option<ReleaseAsset>,
    pub skipped_installers: Vec<String>,
    pub update_available: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InstalledVersionStamp {
    pub tag: String,
    #[serde(default)]
    pub commit: String,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub source: String,
}

pub fn update_repo() -> String {
    std::env::var("DOPAMINE_UPDATE_REPO")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_GITHUB_REPO.to_string())
}

pub fn updater_asset_name_for(os: &str, arch: &str) -> String {
    match os {
        "windows" => "DopamineBH-Updater-windows-x64.exe".to_string(),
        "macos" => {
            let tag = if arch == "aarch64" || arch == "arm64" {
                "arm64"
            } else {
                "x86_64"
            };
            format!("DopamineBH-Updater-macos-{tag}")
        }
        _ => {
            let tag = if arch == "aarch64" || arch == "arm64" {
                "arm64"
            } else {
                "x86_64"
            };
            format!("DopamineBH-Updater-linux-{tag}")
        }
    }
}

pub fn current_updater_asset_name() -> String {
    let os = if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    };
    updater_asset_name_for(os, std::env::consts::ARCH)
}

pub fn is_installer_asset_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with("dopaminebh-setup-")
        || lower.contains("-setup-")
        || lower.ends_with(".dmg")
        || lower.ends_with(".msi")
}

/// Strictly selects only the matching OS updater binary (and optional SHA256SUMS.txt),
/// explicitly ignoring the 3 full Setup installer artifacts.
pub fn select_updater_assets(
    release: &GitHubRelease,
    expected_asset_name: &str,
) -> (Option<ReleaseAsset>, Option<ReleaseAsset>, Vec<String>) {
    let mut updater = None;
    let mut checksums = None;
    let mut skipped_installers = Vec::new();

    for asset in &release.assets {
        if is_installer_asset_name(&asset.name) {
            skipped_installers.push(asset.name.clone());
            continue;
        }
        if asset.name == expected_asset_name && asset.name.starts_with("DopamineBH-Updater-") {
            updater = Some(asset.clone());
        } else if asset.name == "SHA256SUMS.txt" {
            checksums = Some(asset.clone());
        }
    }

    (updater, checksums, skipped_installers)
}

pub fn validate_https_url(url: &str) -> Result<(), String> {
    let rest = url
        .strip_prefix("https://")
        .ok_or_else(|| format!("Refusing non-HTTPS URL: {url}"))?;
    let host = rest
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if ALLOWED_HTTPS_HOSTS.iter().any(|allowed| *allowed == host) {
        Ok(())
    } else {
        Err(format!("Refusing download from untrusted host: {host}"))
    }
}

pub fn parse_version_tuple(raw: &str) -> Option<(u32, u32, u32)> {
    let cleaned = raw.trim().trim_start_matches(['v', 'V']);
    let core = cleaned.split(['-', '+', ' ']).next()?;
    let mut parts = core.split('.');
    let major: u32 = parts.next()?.parse().ok()?;
    let minor: u32 = parts.next().unwrap_or("0").parse().ok()?;
    let patch: u32 = parts.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer_version(installed: &str, latest: &str) -> bool {
    match (parse_version_tuple(installed), parse_version_tuple(latest)) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => {
            let a = installed.trim().trim_start_matches(['v', 'V']);
            let b = latest.trim().trim_start_matches(['v', 'V']);
            !b.is_empty() && a != b
        }
    }
}

pub fn version_stamp_path(root: &Path) -> PathBuf {
    root.join("build").join("dopamine-version.json")
}

pub fn read_version_stamp(root: &Path) -> Option<InstalledVersionStamp> {
    let text = fs::read_to_string(version_stamp_path(root)).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn write_version_stamp(root: &Path, stamp: &InstalledVersionStamp) -> Result<(), String> {
    let p = version_stamp_path(root);
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
    }
    let json = serde_json::to_string_pretty(stamp).map_err(|e| e.to_string())?;
    fs::write(&p, format!("{json}\n")).map_err(|e| format!("write {}: {e}", p.display()))
}

#[cfg(windows)]
fn hide_window(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn hide_window(_cmd: &mut Command) {}

fn git_output(root: &Path, args: &[&str]) -> Option<String> {
    if !root.join(".git").exists() {
        return None;
    }
    let mut cmd = Command::new("git");
    hide_window(&mut cmd);
    let out = cmd
        .args(args)
        .current_dir(root)
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

pub fn detect_installed_version(root: &Path) -> (String, String) {
    let is_git = root.join(".git").exists();
    let mode_detail = if is_git {
        let branch = git_output(root, &["rev-parse", "--abbrev-ref", "HEAD"])
            .unwrap_or_else(|| "detached".to_string());
        let sha = git_output(root, &["rev-parse", "--short", "HEAD"])
            .unwrap_or_else(|| "unknown".to_string());
        format!("Git checkout ({branch} @ {sha})")
    } else {
        "Standalone installation".to_string()
    };

    if let Some(stamp) = read_version_stamp(root) {
        if !stamp.tag.trim().is_empty() {
            return (stamp.tag, mode_detail);
        }
    }
    if is_git {
        if let Some(tag) = git_output(root, &["describe", "--tags", "--abbrev=0"]) {
            return (tag, mode_detail);
        }
    }
    (format!("v{CRATE_VERSION}"), mode_detail)
}

pub fn parse_sha256sums(content: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.splitn(2, char::is_whitespace);
        let Some(hash) = parts.next() else { continue };
        let Some(rest) = parts.next() else { continue };
        let hash_clean = hash.trim().to_ascii_lowercase();
        let name = rest.trim().trim_start_matches('*').trim();
        let base = Path::new(name)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(name);
        if hash_clean.len() == 64 && hash_clean.bytes().all(|b| b.is_ascii_hexdigit()) && !base.is_empty() {
            map.insert(base.to_string(), hash_clean);
        }
    }
    map
}

// Minimal FIPS 180-4 SHA-256 so updater binaries can be verified without extra crates.
struct Sha256 {
    state: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_len: u64,
}

impl Sha256 {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];

    fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
                0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
            ],
            buf: [0u8; 64],
            buf_len: 0,
            total_len: 0,
        }
    }

    fn compress(state: &mut [u32; 8], block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(Self::K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        for (s, v) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *s = s.wrapping_add(v);
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_len += data.len() as u64;
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                Self::compress(&mut self.state, &block);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            Self::compress(&mut self.state, &block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    fn finalize_hex(mut self) -> String {
        let bit_len = self.total_len * 8;
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            for b in &mut self.buf[self.buf_len..64] {
                *b = 0;
            }
            let block = self.buf;
            Self::compress(&mut self.state, &block);
            self.buf_len = 0;
        }
        for b in &mut self.buf[self.buf_len..56] {
            *b = 0;
        }
        self.buf[56..64].copy_from_slice(&bit_len.to_be_bytes());
        let block = self.buf;
        Self::compress(&mut self.state, &block);

        let mut out = String::with_capacity(64);
        for word in self.state {
            use std::fmt::Write;
            let _ = write!(&mut out, "{word:08x}");
        }
        out
    }
}

pub fn sha256_bytes(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    h.finalize_hex()
}

pub fn sha256_file(path: &Path) -> Result<String, String> {
    let mut f = File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let mut h = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f
            .read(&mut buf)
            .map_err(|e| format!("read {}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize_hex())
}

fn find_curl() -> Option<String> {
    let names: &[&str] = if cfg!(windows) {
        &["curl.exe", "curl"]
    } else {
        &["curl"]
    };
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            for name in names {
                let p = dir.join(name);
                if p.is_file() {
                    return Some(p.to_string_lossy().to_string());
                }
            }
        }
    }
    if cfg!(windows) {
        let sys = PathBuf::from(r"C:\Windows\System32\curl.exe");
        if sys.is_file() {
            return Some(sys.to_string_lossy().to_string());
        }
    } else {
        for cand in ["/usr/bin/curl", "/usr/local/bin/curl", "/opt/homebrew/bin/curl"] {
            if Path::new(cand).is_file() {
                return Some(cand.to_string());
            }
        }
    }
    None
}

pub fn https_get_text(url: &str, accept: Option<&str>) -> Result<String, String> {
    validate_https_url(url)?;
    if let Some(curl) = find_curl() {
        let mut cmd = Command::new(&curl);
        hide_window(&mut cmd);
        cmd.args([
            "-fsSL",
            "--proto",
            "=https",
            "--tlsv1.2",
            "--connect-timeout",
            "15",
            "--max-time",
            "60",
            "-A",
            "DopamineBH-Updater/1.0",
        ]);
        if let Some(a) = accept {
            cmd.args(["-H", &format!("Accept: {a}")]);
        }
        cmd.arg(url).stdin(Stdio::null());
        let out = cmd.output().map_err(|e| format!("curl failed: {e}"))?;
        if out.status.success() {
            return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
        }
        return Err(format!(
            "HTTP GET {url} failed ({}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }

    #[cfg(windows)]
    {
        let mut cmd = Command::new("powershell");
        hide_window(&mut cmd);
        let script = r#"
$ProgressPreference = 'SilentlyContinue'
$headers = @{ 'User-Agent' = 'DopamineBH-Updater/1.0' }
if ($env:DOPAMINE_HTTP_ACCEPT) { $headers['Accept'] = $env:DOPAMINE_HTTP_ACCEPT }
$resp = Invoke-WebRequest -Uri $env:DOPAMINE_HTTP_URL -Headers $headers -UseBasicParsing -TimeoutSec 60
[Console]::Out.Write($resp.Content)
"#;
        cmd.env("DOPAMINE_HTTP_URL", url)
            .env("DOPAMINE_HTTP_ACCEPT", accept.unwrap_or(""))
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", script])
            .stdin(Stdio::null());
        let out = cmd.output().map_err(|e| format!("powershell failed: {e}"))?;
        if out.status.success() {
            return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
        }
        return Err(format!(
            "HTTP GET {url} failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }

    #[cfg(not(windows))]
    {
        // Fallback to Python stdlib urllib when curl is unavailable on minimal Linux installs.
        let mut cmd = Command::new("python3");
        cmd.env("DOPAMINE_HTTP_URL", url)
            .env("DOPAMINE_HTTP_ACCEPT", accept.unwrap_or(""))
            .args([
                "-c",
                "import os, sys, urllib.request\n\
                 h = {'User-Agent': 'DopamineBH-Updater/1.0'}\n\
                 if os.environ.get('DOPAMINE_HTTP_ACCEPT'): h['Accept'] = os.environ['DOPAMINE_HTTP_ACCEPT']\n\
                 req = urllib.request.Request(os.environ['DOPAMINE_HTTP_URL'], headers=h)\n\
                 with urllib.request.urlopen(req, timeout=60) as r: sys.stdout.buffer.write(r.read())\n",
            ])
            .stdin(Stdio::null());
        let out = cmd
            .output()
            .map_err(|e| format!("neither curl nor python3 available: {e}"))?;
        if out.status.success() {
            return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
        }
        Err(format!(
            "HTTP GET {url} failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

pub fn https_download_file(url: &str, dest: &Path) -> Result<u64, String> {
    validate_https_url(url)?;
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
    }
    let part = dest.with_extension(format!(
        "{}part",
        dest.extension()
            .and_then(|e| e.to_str())
            .map(|e| format!("{e}."))
            .unwrap_or_default()
    ));
    let _ = fs::remove_file(&part);

    if let Some(curl) = find_curl() {
        let mut cmd = Command::new(&curl);
        hide_window(&mut cmd);
        cmd.args([
            "-fsSL",
            "--proto",
            "=https",
            "--tlsv1.2",
            "--connect-timeout",
            "15",
            "--max-time",
            "300",
            "-A",
            "DopamineBH-Updater/1.0",
            "-o",
        ])
        .arg(&part)
        .arg(url)
        .stdin(Stdio::null());
        let out = cmd.output().map_err(|e| format!("curl failed: {e}"))?;
        if !out.status.success() {
            let _ = fs::remove_file(&part);
            return Err(format!(
                "Download {url} failed ({}): {}",
                out.status,
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
    } else {
        #[cfg(windows)]
        {
            let mut cmd = Command::new("powershell");
            hide_window(&mut cmd);
            let script = r#"
$ProgressPreference = 'SilentlyContinue'
Invoke-WebRequest -Uri $env:DOPAMINE_HTTP_URL -Headers @{ 'User-Agent' = 'DopamineBH-Updater/1.0' } -OutFile $env:DOPAMINE_HTTP_OUT -UseBasicParsing -TimeoutSec 300
"#;
            cmd.env("DOPAMINE_HTTP_URL", url)
                .env("DOPAMINE_HTTP_OUT", &part)
                .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", script])
                .stdin(Stdio::null());
            let out = cmd.output().map_err(|e| format!("powershell failed: {e}"))?;
            if !out.status.success() {
                let _ = fs::remove_file(&part);
                return Err(format!(
                    "Download {url} failed: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                ));
            }
        }
        #[cfg(not(windows))]
        {
            let mut cmd = Command::new("python3");
            cmd.env("DOPAMINE_HTTP_URL", url)
                .env("DOPAMINE_HTTP_OUT", &part)
                .args([
                    "-c",
                    "import os, shutil, urllib.request\n\
                     req = urllib.request.Request(os.environ['DOPAMINE_HTTP_URL'], headers={'User-Agent': 'DopamineBH-Updater/1.0'})\n\
                     with urllib.request.urlopen(req, timeout=300) as r, open(os.environ['DOPAMINE_HTTP_OUT'], 'wb') as out: shutil.copyfileobj(r, out, 1<<20)\n",
                ])
                .stdin(Stdio::null());
            let out = cmd
                .output()
                .map_err(|e| format!("neither curl nor python3 available: {e}"))?;
            if !out.status.success() {
                let _ = fs::remove_file(&part);
                return Err(format!(
                    "Download {url} failed: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                ));
            }
        }
    }

    let size = fs::metadata(&part)
        .map_err(|e| format!("stat downloaded file: {e}"))?
        .len();
    if size == 0 {
        let _ = fs::remove_file(&part);
        return Err(format!("Downloaded file from {url} is empty"));
    }
    let _ = fs::remove_file(dest);
    fs::rename(&part, dest).map_err(|e| format!("finalize {}: {e}", dest.display()))?;
    Ok(size)
}

pub fn fetch_latest_release(repo: &str) -> Result<GitHubRelease, String> {
    let url = std::env::var("DOPAMINE_UPDATE_API_URL")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("https://api.github.com/repos/{repo}/releases/latest"));
    let text = https_get_text(&url, Some("application/vnd.github+json"))?;
    serde_json::from_str::<GitHubRelease>(&text)
        .map_err(|e| format!("Failed to parse GitHub release JSON: {e}"))
}

pub fn check_for_updates(root: &Path, expected_asset_name: &str) -> Result<UpdateCheckResult, String> {
    let repo = update_repo();
    let release = fetch_latest_release(&repo)?;
    let (installed_version, _) = detect_installed_version(root);
    let (updater_asset, checksums_asset, skipped_installers) =
        select_updater_assets(&release, expected_asset_name);
    let update_available = is_newer_version(&installed_version, &release.tag_name);

    Ok(UpdateCheckResult {
        repo,
        installed_version,
        latest_tag: release.tag_name,
        release_name: release.name,
        published_at: release.published_at,
        notes: release.body,
        html_url: release.html_url,
        expected_asset_name: expected_asset_name.to_string(),
        updater_asset,
        checksums_asset,
        skipped_installers,
        update_available,
    })
}

pub fn cleanup_stale_old_binary(exe_path: &Path) {
    let old = old_binary_path(exe_path);
    if old.is_file() {
        let _ = fs::remove_file(&old);
    }
}

pub fn old_binary_path(exe_path: &Path) -> PathBuf {
    let mut name = exe_path.as_os_str().to_os_string();
    name.push(".old");
    PathBuf::from(name)
}

#[cfg(unix)]
pub fn set_executable_0755(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
}

#[cfg(not(unix))]
pub fn set_executable_0755(_path: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_release() -> GitHubRelease {
        serde_json::from_str(
            r#"{
              "tag_name": "v0.3.0",
              "name": "DopamineBH Studio v0.3.0",
              "published_at": "2026-11-28T20:00:00Z",
              "html_url": "https://github.com/Dopamine-Apostols/Dopamine/releases/tag/v0.3.0",
              "body": "Added updater support.",
              "assets": [
                {
                  "name": "DopamineBH-Setup-x64.exe",
                  "browser_download_url": "https://github.com/Dopamine-Apostols/Dopamine/releases/download/v0.3.0/DopamineBH-Setup-x64.exe",
                  "size": 15000000
                },
                {
                  "name": "DopamineBH-Setup-linux-x86_64",
                  "browser_download_url": "https://github.com/Dopamine-Apostols/Dopamine/releases/download/v0.3.0/DopamineBH-Setup-linux-x86_64",
                  "size": 16000000
                },
                {
                  "name": "DopamineBH-Setup-macos-arm64.dmg",
                  "browser_download_url": "https://github.com/Dopamine-Apostols/Dopamine/releases/download/v0.3.0/DopamineBH-Setup-macos-arm64.dmg",
                  "size": 14000000
                },
                {
                  "name": "DopamineBH-Updater-windows-x64.exe",
                  "browser_download_url": "https://github.com/Dopamine-Apostols/Dopamine/releases/download/v0.3.0/DopamineBH-Updater-windows-x64.exe",
                  "size": 1200000
                },
                {
                  "name": "DopamineBH-Updater-linux-x86_64",
                  "browser_download_url": "https://github.com/Dopamine-Apostols/Dopamine/releases/download/v0.3.0/DopamineBH-Updater-linux-x86_64",
                  "size": 1300000
                },
                {
                  "name": "DopamineBH-Updater-macos-arm64",
                  "browser_download_url": "https://github.com/Dopamine-Apostols/Dopamine/releases/download/v0.3.0/DopamineBH-Updater-macos-arm64",
                  "size": 1100000
                },
                {
                  "name": "SHA256SUMS.txt",
                  "browser_download_url": "https://github.com/Dopamine-Apostols/Dopamine/releases/download/v0.3.0/SHA256SUMS.txt",
                  "size": 512
                }
              ]
            }"#,
        )
        .expect("parse release json")
    }

    #[test]
    fn selects_only_matching_updater_and_never_installers() {
        let rel = sample_release();
        for (os, arch, expected) in [
            ("linux", "x86_64", "DopamineBH-Updater-linux-x86_64"),
            ("macos", "aarch64", "DopamineBH-Updater-macos-arm64"),
            ("windows", "x86_64", "DopamineBH-Updater-windows-x64.exe"),
        ] {
            let name = updater_asset_name_for(os, arch);
            assert_eq!(name, expected);
            let (up, sums, skipped) = select_updater_assets(&rel, &name);
            let up = up.expect("updater asset found");
            assert_eq!(up.name, expected);
            assert!(!is_installer_asset_name(&up.name));
            assert_eq!(sums.expect("checksums").name, "SHA256SUMS.txt");
            assert_eq!(skipped.len(), 3);
            assert!(skipped.iter().any(|s| s == "DopamineBH-Setup-x64.exe"));
            assert!(skipped.iter().any(|s| s == "DopamineBH-Setup-linux-x86_64"));
            assert!(skipped.iter().any(|s| s == "DopamineBH-Setup-macos-arm64.dmg"));
        }

        // Release with only the 3 installers must return None rather than pulling any installer.
        let mut installers_only = sample_release();
        installers_only.assets.retain(|a| is_installer_asset_name(&a.name));
        let (up, _, skipped) = select_updater_assets(&installers_only, "DopamineBH-Updater-linux-x86_64");
        assert!(up.is_none());
        assert_eq!(skipped.len(), 3);
    }

    #[test]
    fn sha256_matches_nist_vectors_and_parses_sha256sums() {
        assert_eq!(
            sha256_bytes(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_bytes(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_bytes(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );

        let sums = parse_sha256sums(
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  DopamineBH-Updater-linux-x86_64\n\
             e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855 *dist/DopamineBH-Updater-windows-x64.exe\n",
        );
        assert_eq!(
            sums.get("DopamineBH-Updater-linux-x86_64").map(String::as_str),
            Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
        );
        assert_eq!(
            sums.get("DopamineBH-Updater-windows-x64.exe").map(String::as_str),
            Some("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855")
        );
    }

    #[test]
    fn version_comparison_and_url_allowlist() {
        assert!(is_newer_version("v0.2.0", "v0.2.1"));
        assert!(is_newer_version("0.2.1", "v0.3.0"));
        assert!(!is_newer_version("v0.2.1", "v0.2.1"));
        assert!(!is_newer_version("v0.3.0", "v0.2.9"));

        assert!(validate_https_url("https://github.com/Dopamine-Apostols/Dopamine/releases/download/v0.3.0/DopamineBH-Updater-linux-x86_64").is_ok());
        assert!(validate_https_url("https://api.github.com/repos/Dopamine-Apostols/Dopamine/releases/latest").is_ok());
        assert!(validate_https_url("http://github.com/evil").is_err());
        assert!(validate_https_url("https://evil.example.com/payload").is_err());
    }

    #[test]
    fn version_stamp_roundtrip() {
        let dir = std::env::temp_dir().join(format!("dopamine_ver_stamp_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let stamp = InstalledVersionStamp {
            tag: "v0.3.0".to_string(),
            commit: "abc1234".to_string(),
            updated_at: "2026-11-28T21:00:00Z".to_string(),
            source: "tarball".to_string(),
        };
        write_version_stamp(&dir, &stamp).expect("write stamp");
        assert_eq!(read_version_stamp(&dir), Some(stamp));
        let (ver, _) = detect_installed_version(&dir);
        assert_eq!(ver, "v0.3.0");
        let _ = fs::remove_dir_all(&dir);
    }
}
