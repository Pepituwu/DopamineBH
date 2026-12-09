use dopamine_launcher_core::updater::{
    https_download_file, set_executable_0755, write_version_stamp, InstalledVersionStamp,
};
use flate2::read::GzDecoder;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

const ALLOWED_ROOT_FILES: &[&str] = &[
    "dopamine.py",
    "README.md",
    "LICENSE",
    "THIRD_PARTY_LICENSES.md",
    ".gitignore",
];

const ALLOWED_TOP_DIRS: &[&str] = &["docs", "pipeline", "native", "engine", "launcher"];

const FORBIDDEN_EXTENSIONS: &[&str] = &[
    "swf", "swz", "anm", "bnk", "wem", "abc", "hl", "hdll", "dll", "dylib", "so", "a", "o", "obj",
    "lib", "pdb", "dmg", "exe",
];

#[cfg(windows)]
fn hide_window(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn hide_window(_cmd: &mut Command) {}

fn run_git(root: &Path, args: &[&str]) -> Result<String, String> {
    println!("$ git {}", args.join(" "));
    let mut cmd = Command::new("git");
    hide_window(&mut cmd);
    let out = cmd
        .args(args)
        .current_dir(root)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("failed to run git {}: {e}", args.join(" ")))?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    for line in stdout.lines() {
        if !line.trim().is_empty() {
            println!("  {line}");
        }
    }
    if !out.status.success() {
        return Err(format!(
            "git {} failed ({}): {}",
            args.join(" "),
            out.status,
            stderr.trim()
        ));
    }
    Ok(stdout.trim().to_string())
}

fn git_succeeds(root: &Path, args: &[&str]) -> bool {
    let mut cmd = Command::new("git");
    hide_window(&mut cmd);
    cmd.args(args)
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn has_git_binary() -> bool {
    let mut cmd = Command::new("git");
    hide_window(&mut cmd);
    cmd.arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

pub fn pull_modifications(
    root: &Path,
    repo: &str,
    target_tag: &str,
    allow_dirty: bool,
) -> Result<InstalledVersionStamp, String> {
    if root.join(".git").exists() && has_git_binary() {
        pull_via_git(root, repo, target_tag, allow_dirty)
    } else {
        pull_via_release_tarball(root, repo, target_tag)
    }
}

fn pull_via_git(
    root: &Path,
    repo: &str,
    target_tag: &str,
    allow_dirty: bool,
) -> Result<InstalledVersionStamp, String> {
    let dirty = run_git(root, &["status", "--porcelain"])?;
    if !dirty.is_empty() {
        if allow_dirty {
            println!("Warning: git working tree has uncommitted changes; skipping git pull (--allow-dirty).");
            let commit = run_git(root, &["rev-parse", "--short", "HEAD"]).unwrap_or_default();
            let stamp = InstalledVersionStamp {
                tag: target_tag.to_string(),
                commit,
                updated_at: unix_timestamp_string(),
                source: "git-dirty".to_string(),
            };
            write_version_stamp(root, &stamp)?;
            return Ok(stamp);
        }
        return Err(
            "Git working tree has uncommitted local changes. Commit or stash them before updating (or pass --allow-dirty)."
                .to_string(),
        );
    }

    if repo == "Dopamine-Apostols/Dopamine" {
        if let Ok(url) = run_git(root, &["remote", "get-url", "origin"]) {
            if url.contains("Pepituwu/DopamineBH") {
                let new_url = format!("https://github.com/{repo}.git");
                let _ = run_git(root, &["remote", "set-url", "origin", &new_url]);
            }
        }
    }

    run_git(root, &["fetch", "--tags", "--prune", "origin"])?;

    let branch = run_git(root, &["rev-parse", "--abbrev-ref", "HEAD"])
        .unwrap_or_else(|_| "HEAD".to_string());

    if !target_tag.is_empty() && git_succeeds(root, &["rev-parse", "--verify", target_tag]) {
        if branch != "HEAD" {
            if git_succeeds(root, &["merge-base", "--is-ancestor", "HEAD", target_tag]) {
                run_git(root, &["merge", "--ff-only", target_tag])?;
            } else if git_succeeds(root, &["merge-base", "--is-ancestor", target_tag, "HEAD"]) {
                println!("Branch '{branch}' already contains {target_tag}; pulling branch fast-forward if available.");
                if git_succeeds(root, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"])
                {
                    run_git(root, &["pull", "--ff-only"])?;
                }
            } else {
                return Err(format!(
                    "Local branch '{branch}' has diverged from release tag {target_tag}. Reconcile your branch manually before updating."
                ));
            }
        } else {
            run_git(root, &["checkout", target_tag])?;
        }
    } else if branch != "HEAD" {
        run_git(root, &["pull", "--ff-only"])?;
    } else {
        return Err(
            "Repository is in detached HEAD state and no valid target release tag was found."
                .to_string(),
        );
    }

    let commit = run_git(root, &["rev-parse", "--short", "HEAD"]).unwrap_or_default();
    let stamp = InstalledVersionStamp {
        tag: target_tag.to_string(),
        commit,
        updated_at: unix_timestamp_string(),
        source: "git".to_string(),
    };
    write_version_stamp(root, &stamp)?;
    Ok(stamp)
}

fn pull_via_release_tarball(
    root: &Path,
    repo: &str,
    target_tag: &str,
) -> Result<InstalledVersionStamp, String> {
    if target_tag.trim().is_empty() {
        return Err("Target release tag is required for standalone tarball update.".to_string());
    }
    let url = format!("https://github.com/{repo}/archive/refs/tags/{target_tag}.tar.gz");
    let archive_path = root
        .join("build")
        .join("updater")
        .join(format!("source-{target_tag}.tar.gz"));
    println!("Downloading release source archive: {url}");
    let bytes = https_download_file(&url, &archive_path)?;
    println!(
        "Downloaded {:.2} MB source archive; extracting open-source files (preserving build/ and .tools/)...",
        bytes as f64 / (1024.0 * 1024.0)
    );
    let count = extract_source_tar_gz(&archive_path, root)?;
    let _ = fs::remove_file(&archive_path);
    println!("Updated {count} files from release {target_tag}.");

    let stamp = InstalledVersionStamp {
        tag: target_tag.to_string(),
        commit: String::new(),
        updated_at: unix_timestamp_string(),
        source: "tarball".to_string(),
    };
    write_version_stamp(root, &stamp)?;
    Ok(stamp)
}

fn is_allowed_source_rel(rel: &Path) -> Result<bool, String> {
    let mut comps = rel.components();
    let Some(first) = comps.next() else {
        return Ok(false);
    };
    let Component::Normal(first_os) = first else {
        return Err(format!("Unsafe archive path: {}", rel.display()));
    };
    let first_str = first_os.to_string_lossy();
    let has_more = comps.next().is_some();

    let allowed = if !has_more {
        ALLOWED_ROOT_FILES.iter().any(|f| *f == first_str)
    } else {
        ALLOWED_TOP_DIRS.iter().any(|d| *d == first_str)
    };
    if !allowed {
        return Ok(false);
    }

    // Never overwrite Cargo target or Python caches inside allowed trees.
    for c in rel.components() {
        if let Component::Normal(seg) = c {
            let s = seg.to_string_lossy();
            if matches!(s.as_ref(), "__pycache__" | ".git" | "target" | ".DS_Store") {
                return Ok(false);
            }
        }
    }

    if let Some(ext) = rel.extension().and_then(|e| e.to_str()) {
        let lower = ext.to_ascii_lowercase();
        if FORBIDDEN_EXTENSIONS.iter().any(|bad| *bad == lower) {
            return Err(format!(
                "Refusing to extract forbidden binary/asset from source archive: {}",
                rel.display()
            ));
        }
    }

    Ok(true)
}

fn sanitize_stripped_tar_path(raw: &str) -> Result<Option<PathBuf>, String> {
    if raw.contains('\0') {
        return Err("Archive entry contains NUL byte".to_string());
    }
    let normalized = raw.replace('\\', "/");
    if normalized.starts_with('/') {
        return Err(format!("Archive entry has absolute path: {raw}"));
    }
    let mut parts: Vec<&str> = Vec::new();
    for comp in Path::new(&normalized).components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg
                    .to_str()
                    .ok_or_else(|| format!("Non-UTF-8 archive entry: {raw}"))?;
                parts.push(s);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(format!("Archive entry contains path traversal: {raw}"));
            }
        }
    }
    // Strip the single GitHub top-level wrapper directory (e.g. DopamineBH-0.3.0/...).
    if parts.len() <= 1 {
        return Ok(None);
    }
    let mut out = PathBuf::new();
    for seg in &parts[1..] {
        out.push(seg);
    }
    Ok(Some(out))
}

fn parse_tar_octal(field: &[u8]) -> Result<u64, String> {
    if field.first() == Some(&0x80) {
        // GNU base-256 size encoding
        let mut val = 0u64;
        for &b in &field[1..] {
            val = (val << 8) | (b as u64);
        }
        return Ok(val);
    }
    let s = std::str::from_utf8(field)
        .map_err(|_| "Invalid UTF-8 in tar octal field".to_string())?
        .trim_matches(|c: char| c == '\0' || c.is_ascii_whitespace());
    if s.is_empty() {
        return Ok(0);
    }
    u64::from_str_radix(s, 8).map_err(|e| format!("Invalid tar octal '{s}': {e}"))
}

fn parse_cstr(field: &[u8]) -> String {
    let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
    String::from_utf8_lossy(&field[..end]).into_owned()
}

fn parse_pax_path(data: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(data).ok()?;
    let mut rest = text;
    while !rest.is_empty() {
        let sp = rest.find(' ')?;
        let len: usize = rest[..sp].parse().ok()?;
        if len == 0 || len > rest.len() {
            break;
        }
        let rec = &rest[sp + 1..len];
        if let Some(val) = rec.strip_prefix("path=") {
            return Some(val.trim_end_matches('\n').to_string());
        }
        rest = &rest[len..];
    }
    None
}

fn skip_exact<R: Read>(r: &mut R, mut n: u64) -> io::Result<()> {
    let mut buf = [0u8; 8192];
    while n > 0 {
        let want = (n as usize).min(buf.len());
        r.read_exact(&mut buf[..want])?;
        n -= want as u64;
    }
    Ok(())
}

/// Pure-Rust streaming tar.gz extractor (ustar + PAX + GNU LongLink) that updates only
/// allowed open-source directories and preserves user `build/` and `.tools/` data.
pub fn extract_source_tar_gz(archive_path: &Path, dest_root: &Path) -> Result<usize, String> {
    let file = File::open(archive_path)
        .map_err(|e| format!("open {}: {e}", archive_path.display()))?;
    let mut dec = GzDecoder::new(file);
    let mut header = [0u8; 512];
    let mut pax_path: Option<String> = None;
    let mut gnu_long_path: Option<String> = None;
    let mut extracted = 0usize;
    let mut copy_buf = vec![0u8; 64 * 1024];

    loop {
        match dec.read_exact(&mut header) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(format!("tar read error: {e}")),
        }
        if header.iter().all(|&b| b == 0) {
            break;
        }

        let size = parse_tar_octal(&header[124..136])?;
        let typeflag = header[156];
        let pad = (512 - (size % 512)) % 512;

        // PAX extended header ('x') or GNU long filename ('L')
        if typeflag == b'x' || typeflag == b'L' {
            if size > 1024 * 1024 {
                return Err(format!("Oversized tar metadata entry ({size} bytes)"));
            }
            let mut meta = vec![0u8; size as usize];
            dec.read_exact(&mut meta)
                .map_err(|e| format!("read tar metadata: {e}"))?;
            skip_exact(&mut dec, pad).map_err(|e| format!("skip tar pad: {e}"))?;
            if typeflag == b'x' {
                pax_path = parse_pax_path(&meta);
            } else {
                gnu_long_path = Some(parse_cstr(&meta));
            }
            continue;
        }

        // Global PAX header ('g') — ignore safely
        if typeflag == b'g' {
            skip_exact(&mut dec, size + pad).map_err(|e| format!("skip pax global: {e}"))?;
            continue;
        }

        let raw_path = if let Some(p) = pax_path.take() {
            gnu_long_path = None;
            p
        } else if let Some(p) = gnu_long_path.take() {
            p
        } else {
            let name = parse_cstr(&header[0..100]);
            let prefix = parse_cstr(&header[345..500]);
            if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            }
        };

        // Regular files only (typeflag '0' or NUL). Skip directories, symlinks, hardlinks, FIFOs.
        let is_regular = typeflag == b'0' || typeflag == 0;
        if !is_regular {
            skip_exact(&mut dec, size + pad).map_err(|e| format!("skip non-file entry: {e}"))?;
            continue;
        }

        let Some(rel) = sanitize_stripped_tar_path(&raw_path)? else {
            skip_exact(&mut dec, size + pad).map_err(|e| format!("skip top entry: {e}"))?;
            continue;
        };

        if !is_allowed_source_rel(&rel)? {
            skip_exact(&mut dec, size + pad).map_err(|e| format!("skip excluded entry: {e}"))?;
            continue;
        }

        let dst = dest_root.join(&rel);
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("create {}: {e}", parent.display()))?;
        }
        let mut out =
            File::create(&dst).map_err(|e| format!("create {}: {e}", dst.display()))?;
        let mut remaining = size;
        while remaining > 0 {
            let want = (remaining as usize).min(copy_buf.len());
            dec.read_exact(&mut copy_buf[..want])
                .map_err(|e| format!("decompress {}: {e}", rel.display()))?;
            out.write_all(&copy_buf[..want])
                .map_err(|e| format!("write {}: {e}", dst.display()))?;
            remaining -= want as u64;
        }
        drop(out);
        skip_exact(&mut dec, pad).map_err(|e| format!("skip tar pad: {e}"))?;

        let rel_str = rel.to_string_lossy();
        if rel_str == "dopamine.py" || rel_str.ends_with(".sh") || rel_str.ends_with(".command") {
            let _ = set_executable_0755(&dst);
        }
        extracted += 1;
    }

    if extracted == 0 {
        return Err("Release source archive contained no recognized DopamineBH files.".to_string());
    }
    Ok(extracted)
}

fn unix_timestamp_string() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("unix:{secs}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn tar_header(path: &str, size: u64, typeflag: u8) -> [u8; 512] {
        let mut hdr = [0u8; 512];
        let pb = path.as_bytes();
        let n = pb.len().min(100);
        hdr[..n].copy_from_slice(&pb[..n]);
        hdr[100..108].copy_from_slice(b"0000644\0");
        hdr[108..116].copy_from_slice(b"0000000\0");
        hdr[116..124].copy_from_slice(b"0000000\0");
        let sz = format!("{size:011o}\0");
        hdr[124..136].copy_from_slice(sz.as_bytes());
        hdr[136..148].copy_from_slice(b"00000000000\0");
        for b in &mut hdr[148..156] {
            *b = b' ';
        }
        hdr[156] = typeflag;
        hdr[257..263].copy_from_slice(b"ustar\0");
        hdr[263..265].copy_from_slice(b"00");
        let sum: u32 = hdr.iter().map(|&b| b as u32).sum();
        let chk = format!("{sum:06o}\0 ");
        hdr[148..156].copy_from_slice(chk.as_bytes());
        hdr
    }

    fn write_test_tar_gz(path: &Path, entries: &[(&str, &[u8])]) {
        let f = File::create(path).expect("create tar.gz");
        let mut enc = GzEncoder::new(f, Compression::default());
        for (name, data) in entries {
            let hdr = tar_header(name, data.len() as u64, b'0');
            enc.write_all(&hdr).unwrap();
            enc.write_all(data).unwrap();
            let pad = (512 - (data.len() % 512)) % 512;
            if pad > 0 {
                enc.write_all(&vec![0u8; pad]).unwrap();
            }
        }
        enc.write_all(&[0u8; 1024]).unwrap();
        enc.finish().unwrap();
    }

    fn unique_tmp(tag: &str) -> PathBuf {
        let ns = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("dopamine_updater_src_{tag}_{}_{ns}", std::process::id()))
    }

    #[test]
    fn extracts_allowed_sources_and_preserves_user_data() {
        let dir = unique_tmp("ok");
        fs::create_dir_all(dir.join("build/storage")).unwrap();
        fs::write(dir.join("build/storage/user.sav"), b"keep-me").unwrap();
        fs::create_dir_all(dir.join(".tools/haxe")).unwrap();
        fs::write(dir.join(".tools/haxe/marker"), b"keep-tool").unwrap();

        let arc = dir.join("release.tar.gz");
        write_test_tar_gz(
            &arc,
            &[
                ("DopamineBH-0.3.0/dopamine.py", b"#!/usr/bin/env python3\n# new\n"),
                ("DopamineBH-0.3.0/launcher/Cargo.toml", b"[workspace]\n"),
                ("DopamineBH-0.3.0/pipeline/build_client.py", b"# updated\n"),
                ("DopamineBH-0.3.0/build/storage/user.sav", b"MUST_NOT_OVERWRITE"),
                ("DopamineBH-0.3.0/.github/workflows/ci.yml", b"ignored"),
            ],
        );

        let n = extract_source_tar_gz(&arc, &dir).expect("extract ok");
        assert_eq!(n, 3);
        assert_eq!(
            fs::read_to_string(dir.join("dopamine.py")).unwrap(),
            "#!/usr/bin/env python3\n# new\n"
        );
        assert_eq!(
            fs::read_to_string(dir.join("launcher/Cargo.toml")).unwrap(),
            "[workspace]\n"
        );
        assert_eq!(
            fs::read(dir.join("build/storage/user.sav")).unwrap(),
            b"keep-me"
        );
        assert_eq!(
            fs::read(dir.join(".tools/haxe/marker")).unwrap(),
            b"keep-tool"
        );
        assert!(!dir.join(".github").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_traversal_and_forbidden_binaries() {
        let dir = unique_tmp("bad");
        fs::create_dir_all(&dir).unwrap();

        let trav = dir.join("trav.tar.gz");
        write_test_tar_gz(&trav, &[("DopamineBH-0.3.0/../../evil.txt", b"nope")]);
        assert!(extract_source_tar_gz(&trav, &dir).is_err());

        let swf = dir.join("swf.tar.gz");
        write_test_tar_gz(&swf, &[("DopamineBH-0.3.0/engine/BrawlhallaAir.swf", b"FWS")]);
        assert!(extract_source_tar_gz(&swf, &dir).is_err());

        let _ = fs::remove_dir_all(&dir);
    }
}
