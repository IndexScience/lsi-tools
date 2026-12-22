//! A bundle can be opened directly, or installed into a private version store.
//! The only mutable pointer is active.json. Publish it after every file verifies.
use crate::cli::{Install, Part};
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};
use tempfile::NamedTempFile;

#[derive(Deserialize)]
pub struct FileInfo {
    pub bytes: u64,
    pub sha256: String,
}
#[derive(Deserialize)]
pub struct Module {
    pub files: BTreeMap<String, FileInfo>,
}
#[derive(Deserialize)]
pub struct Manifest {
    schema: String,
    pub editions: usize,
    pub passages: usize,
    pub modules: BTreeMap<String, Module>,
}
#[derive(Serialize, Deserialize, Clone, PartialEq)]
struct Active {
    pin: String,
    parts: BTreeSet<String>,
}

pub struct Release {
    pub root: PathBuf,
    pub pin: String,
    pub manifest: Manifest,
    enabled: BTreeSet<String>,
}
pub fn hash(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}
pub fn valid_pin(p: &str) -> bool {
    p.len() == 64
        && p.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

pub fn safe(root: &Path, key: &str) -> Result<PathBuf> {
    let mut dest = root.to_owned();
    for part in key.split('/') {
        ensure!(
            !matches!(part, "" | "." | "..") && !part.contains(['\\', ':', '?', '#', '%']),
            "invalid component of {key}"
        );
        dest.push(part);
        ensure!(!dest.is_symlink(), "symlink in bundle path: {key}");
    }
    Ok(dest)
}

fn read_active(root: &Path) -> Result<Option<Active>> {
    let path = safe(root, "active.json")?;
    if !path.try_exists()? {
        return Ok(None);
    }
    let state: Active = serde_json::from_slice(&fs::read(path)?)?;
    ensure!(valid_pin(&state.pin), "bad active release pin");
    Ok(Some(state))
}
fn decode(raw: &[u8], pin: &str) -> Result<Manifest> {
    ensure!(
        valid_pin(pin) && hash(raw) == pin,
        "release.json SHA-256 mismatch"
    );
    let m: Manifest = serde_json::from_slice(raw)?;
    ensure!(
        m.schema == "lsi-modular-1" && m.editions > 0 && m.passages > 0,
        "unsupported or empty release"
    );
    let mut paths = BTreeSet::new();
    for &part in Part::Full.modules() {
        let module = m.modules.get(part).context("missing module")?;
        let prefix = match part {
            "figures" => "figures/",
            "tables" => "tables/",
            _ => "core/",
        };
        for (name, entry) in &module.files {
            ensure!(
                name.starts_with(prefix) && paths.insert(name.as_str()) && valid_pin(&entry.sha256),
                "bad or duplicate file: {name}"
            );
        }
    }
    for key in [
        "core/manifest.json",
        "core/data/catalogue.sqlite",
        "core/data/frames.bin",
        "core/data/papers.zst",
        "core/data/metadata.sqlite",
        "core/data/references.sqlite",
        "core/data/occurrences.sqlite",
        "core/search/chunks/meta.json",
    ] {
        ensure!(paths.contains(key), "missing file entry: {key}");
    }
    ensure!(
        m.modules["text"].files.contains_key("core/manifest.json")
            && m.modules["search"]
                .files
                .contains_key("core/search/chunks/meta.json"),
        "core files assigned to incorrect modules"
    );
    Ok(m)
}

impl Release {
    pub fn open(dir: &Path, expected: Option<&str>) -> Result<Self> {
        let base = dir.canonicalize().with_context(|| {
            format!(
                "No bundle at {}. Set LSI_ROOT or run lsi install core --help.",
                dir.display()
            )
        })?;
        let active = read_active(&base)?;
        let root = match &active {
            Some(a) => safe(&base, &format!("snapshots/{}", a.pin))?,
            None => base,
        };
        let raw = fs::read(safe(&root, "release.json")?)
            .context("expected release.json at the top of a modular LSI bundle")?;
        let pin = active
            .as_ref()
            .map(|a| a.pin.clone())
            .unwrap_or_else(|| hash(&raw));
        if let Some(p) = expected {
            ensure!(p == pin, "unexpected release SHA-256")
        }
        let manifest = decode(&raw, &pin)?;
        let enabled = active
            .map(|a| a.parts)
            .unwrap_or_else(|| Part::Full.modules().iter().map(|s| s.to_string()).collect());
        Ok(Self {
            root,
            pin,
            manifest,
            enabled,
        })
    }
    pub fn has(&self, part: &str) -> bool {
        self.enabled.contains(part) && self.root.join(part).join("catalogue.sqlite").is_file()
    }
    pub fn file(&self, key: &str) -> Result<PathBuf> {
        let f = self
            .manifest
            .modules
            .iter()
            .filter(|(p, _)| self.enabled.contains(*p))
            .find_map(|(_, m)| m.files.get(key))
            .with_context(|| format!("not in release: {key}"))?;
        let path = safe(&self.root, key)?;
        let md = path.metadata().with_context(|| format!("missing {key}"))?;
        ensure!(
            md.is_file() && md.len() == f.bytes,
            "incorrect file size: {key}"
        );
        Ok(path)
    }
}

/// Install and verify only the data. Never execute the legacy bundle's tools.
fn payload(name: &str) -> bool {
    name == "core/manifest.json"
        || name.starts_with("core/data/")
        || name.starts_with("core/search/chunks/")
        || name.starts_with("figures/")
        || name.starts_with("tables/")
}

pub fn checked<R: Read, W: Write>(mut src: R, mut sink: W, f: &FileInfo) -> Result<()> {
    let mut h = Sha256::new();
    let mut left = f.bytes;
    let mut buf = vec![0; 1 << 20];
    loop {
        let n = src.read(&mut buf)?;
        if n == 0 {
            break;
        }
        left = left.checked_sub(n as u64).context("oversized payload")?;
        h.update(&buf[..n]);
        sink.write_all(&buf[..n])?;
    }
    ensure!(
        left == 0 && format!("{:x}", h.finalize()) == f.sha256,
        "length or SHA-256 mismatch"
    );
    Ok(())
}

pub fn verify(dir: &Path, part: Part, expected: Option<&str>) -> Result<Value> {
    let release = Release::open(dir, expected)?;
    let mut bytes = 0;
    let mut files = 0;
    for &p in part.modules() {
        let module = &release.manifest.modules[p];
        ensure!(!module.files.is_empty(), "no {p} in this release");
        for (k, v) in &module.files {
            if !payload(k) {
                continue;
            }
            let path = release.file(k)?;
            checked(File::open(path)?, std::io::sink(), v)
                .with_context(|| format!("verifying {k}"))?;
            files += 1;
            bytes += v.bytes;
        }
    }
    Ok(json!({"sha256":release.pin,"files":files,"verified_bytes":bytes}))
}

enum Source {
    Local(PathBuf),
    Https(ureq::Agent, String),
}
impl Source {
    fn new(from: &str) -> Result<Self> {
        if from.starts_with("https://") {
            ensure!(
                !from.contains(['@', '#', '?']),
                "use a base URL without credentials or query parameters"
            );
            let agent = ureq::Agent::config_builder()
                .https_only(true)
                .timeout_connect(Some(Duration::from_secs(30)))
                .timeout_per_read(Some(Duration::from_secs(120)))
                .build()
                .into();
            Ok(Self::Https(agent, from.trim_end_matches('/').to_string()))
        } else {
            ensure!(
                !from.contains("://") && !from.is_empty(),
                "provide a directory or HTTPS mirror"
            );
            Ok(Self::Local(Path::new(from).canonicalize()?))
        }
    }
    fn read(&self, name: &str) -> Result<Box<dyn Read>> {
        match self {
            Self::Local(root) => Ok(Box::new(File::open(safe(root, name)?)?)),
            Self::Https(agent, url) => {
                ensure!(
                    name.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_./".contains(&b)),
                    "unsupported mirror filename"
                );
                Ok(Box::new(
                    agent
                        .get(format!("{url}/{name}"))
                        .call()?
                        .into_body()
                        .into_reader(),
                ))
            }
        }
    }
}

fn save(root: &Path, name: &str, contents: &[u8]) -> Result<()> {
    let mut tmp = NamedTempFile::new_in(root)?;
    tmp.write_all(contents)?;
    tmp.as_file().sync_all()?;
    tmp.persist(safe(root, name)?)?;
    File::open(root)?.sync_all()?;
    Ok(())
}

fn transfer(
    src: &Source,
    dest: &Path,
    name: &str,
    f: &FileInfo,
    prior: Option<&Release>,
) -> Result<u64> {
    let path = safe(dest, name)?;
    if path.try_exists()? {
        checked(File::open(path)?, std::io::sink(), f)?;
        return Ok(0);
    }
    let parent = path.parent().context("missing parent")?;
    fs::create_dir_all(parent)?;
    // Immutable snapshots can share files. Never link directly into the source
    // mirror, and never reuse a file based on its name or size alone.
    if let Some(old) = prior {
        let same = old.manifest.modules.values().any(|m| {
            m.files
                .get(name)
                .is_some_and(|prev| prev.sha256 == f.sha256 && prev.bytes == f.bytes)
        });
        if same {
            if let Ok(local) = old.file(name) {
                if checked(File::open(&local)?, std::io::sink(), f).is_ok()
                    && fs::hard_link(&local, &path).is_ok()
                {
                    return Ok(0);
                }
            }
        }
    }
    let mut tmp = NamedTempFile::new_in(parent)?;
    checked(src.read(name)?, &mut tmp, f)?;
    tmp.as_file().sync_all()?;
    tmp.persist_noclobber(path)?;
    Ok(f.bytes)
}

pub fn install(root: &Path, args: &Install, update: bool, expected: Option<&str>) -> Result<Value> {
    let pin =
        expected.context("pass --sha256 with the trusted release.json hash or set LSI_SHA256")?;
    ensure!(valid_pin(pin), "invalid SHA-256");
    let source = Source::new(
        args.from
            .as_deref()
            .context("specify --from or LSI_SOURCE")?,
    )?;
    fs::create_dir_all(root)?;
    let root = root.canonicalize()?;
    ensure!(
        !root.join("release.json").exists(),
        "this is an existing bundle; choose a different --root for managed installs"
    );
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(safe(&root, "install.lock")?)?;
    lock.try_lock().context("another installation is active")?;
    let active = read_active(&root)?;
    if update && active.is_none() {
        bail!("use install core first")
    }
    if !update && active.as_ref().is_some_and(|a| a.pin != pin) {
        bail!("different release; use update to switch all modules together")
    }
    let prior = if update {
        Some(Release::open(&root, None)?)
    } else {
        None
    };
    let mut parts = active.map(|s| s.parts).unwrap_or_default();
    if parts.is_empty() && matches!(args.part, Part::Figures | Part::Tables) {
        bail!("install core first")
    }
    parts.extend(args.part.modules().iter().map(|s| s.to_string()));
    let mut raw = vec![];
    source
        .read("release.json")?
        .take(64 << 20)
        .read_to_end(&mut raw)?;
    let m = decode(&raw, pin)?;
    let snapshot = safe(&root, &format!("snapshots/{pin}"))?;
    fs::create_dir_all(&snapshot)?;
    let mut bytes = 0;
    for p in &parts {
        let module = m.modules.get(p).context("unknown module")?;
        ensure!(!module.files.is_empty(), "missing module: {p}");
        // An add-on never rewrites or recopies the active core.
        if !update && !args.part.modules().contains(&p.as_str()) {
            continue;
        }
        for (key, f) in &module.files {
            if payload(key) {
                bytes += transfer(&source, &snapshot, key, f, prior.as_ref())
                    .with_context(|| format!("installing {key}"))?;
            }
        }
    }
    if !snapshot.join("release.json").exists() {
        save(&snapshot, "release.json", &raw)?;
    }
    let release = Release::open(&snapshot, Some(pin))?;
    let _reader = crate::corpus::Reader::open(&release)?;
    let (_view, index) = crate::search::open_index(&release)?;
    let _searcher = index
        .reader_builder()
        .reload_policy(tantivy::ReloadPolicy::Manual)
        .try_into()?;
    for kind in ["figures", "tables"] {
        if parts.contains(kind) {
            let db = crate::corpus::ro(&release.file(&format!("{kind}/catalogue.sqlite"))?)?;
            db.prepare("SELECT id,xml,locator,href,sha,mime,size,credit,pin,version FROM installed LIMIT 1")?;
        }
    }
    let state = Active {
        pin: pin.to_string(),
        parts,
    };
    save(&root, "active.json", &serde_json::to_vec(&state)?)?;
    Ok(json!({"sha256":pin,"installed":state.parts,"transferred_bytes":bytes}))
}
