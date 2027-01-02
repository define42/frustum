//! Local authoring store. The working tree and the active runtime release
//! are deliberately independent. Writers lock, check, then atomically rename.
use crate::{pack::MAX_BYTES, Asset, Pack, Registry, MAX_ASSETS};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;

const MAX_FILE: usize = 16 * 1024 * 1024;
const MAX_INPUT: usize = 64 * 1024 * 1024;
const STATE: &str = ".frustum";

fn at(path: &Path) -> impl FnOnce(io::Error) -> String + '_ {
    move |e| format!("{}: {e}", path.display())
}

// Only direct children of the configured root are ever accessed. Do not
// follow symlinks placed in a content checkout.
fn directory(path: &Path, create: bool) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => Ok(true),
        Ok(_) => Err(format!("Expected a regular directory: {}", path.display())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            if create {
                fs::create_dir(path).map_err(at(path))?;
            }
            Ok(create)
        }
        Err(e) => Err(at(path)(e)),
    }
}

fn read(path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    let meta = fs::symlink_metadata(path).map_err(at(path))?;
    if !meta.is_file() {
        return Err(format!("Expected a regular file: {}", path.display()));
    }
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(at(path))?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(at(path))?;
    if bytes.len() > limit {
        return Err(format!("{} exceeds the content size limit", path.display()));
    }
    Ok(bytes)
}

fn install(path: &Path, bytes: &[u8], replace: bool) -> Result<(), String> {
    let mut temp =
        NamedTempFile::new_in(path.parent().ok_or("Missing parent")?).map_err(at(path))?;
    temp.write_all(bytes).map_err(at(path))?;
    temp.as_file().sync_all().map_err(at(path))?;
    let result = if replace {
        temp.persist(path)
    } else {
        temp.persist_noclobber(path)
    };
    result.map(|_| ()).map_err(|e| at(path)(e.error))
}

pub(crate) fn load(root: &Path) -> Result<Registry, String> {
    Registry::new(read_sources(root, None)?.0)
}

// Compare the full set of sources before writing so two editors cannot
// silently clobber one another. Only expand the graph for the proposed edit.
fn read_sources(root: &Path, replacing: Option<&str>) -> Result<(Vec<Asset>, usize), String> {
    read_sources_into(root, replacing, None)
}

// A sidecar is selected only by a validated template ID. Never accept a
// path from a definition or copy unreferenced models into a seeded library.
fn attach_blueprint(
    root: &Path,
    asset: &mut Asset,
    remaining: usize,
    staging: Option<&Path>,
) -> Result<usize, String> {
    asset.check()?;
    let Asset::Template {
        id,
        blueprint: Some(source),
        ..
    } = asset
    else {
        return Ok(0);
    };
    let dir = root.join("templates");
    directory(&dir, false)?;
    let name = format!("{id}.json.gz");
    let path = dir.join(&name);
    let bytes = read(&path, MAX_FILE)?;
    *source = crate::Blueprint::read(&bytes, MAX_FILE.min(remaining))
        .map_err(|why| format!("{}: {why}", path.display()))?;
    if let Some(staging) = staging {
        let dest = staging.join("templates");
        directory(&dest, true)?;
        install(&dest.join(name), &bytes, false)?;
    }
    Ok(source.source_size)
}

fn read_sources_into(
    root: &Path,
    replacing: Option<&str>,
    staging: Option<&Path>,
) -> Result<(Vec<Asset>, usize), String> {
    if !directory(root, false)? {
        return Err(format!("No content directory at {}", root.display()));
    }
    let mut assets = Vec::new();
    let mut remaining = MAX_INPUT;
    let mut replaced_bytes = 0;
    // Check the legacy directory first so an old library cannot silently
    // compile or seed an empty workspace.
    for kind in ["brick", "template", "biome"] {
        let dir = root.join(format!("{kind}s"));
        if !directory(&dir, false)? {
            continue;
        }
        for entry in fs::read_dir(&dir).map_err(at(&dir))? {
            let entry = entry.map_err(at(&dir))?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            if kind == "brick" {
                return Err(format!(
                    "{}: legacy brick definition. Copy the hexadecimal IDs into template \
                     brickId and biome ground fields, then move bricks/ outside the library.",
                    path.display()
                ));
            }
            if assets.len() >= MAX_ASSETS {
                return Err("Too many content files".into());
            }
            let bytes = read(&path, MAX_FILE.min(remaining))?;
            remaining -= bytes.len();
            let mut asset: Asset =
                serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
            if asset.kind() != kind || path.file_stem().and_then(|s| s.to_str()) != Some(asset.id())
            {
                return Err(format!(
                    "{}: kind and id must match directory and filename",
                    path.display()
                ));
            }
            let model_size = attach_blueprint(root, &mut asset, remaining, staging)?;
            remaining -= model_size;
            if Some(asset.id()) == replacing {
                replaced_bytes = bytes.len() + model_size;
            }
            if let Some(staging) = staging {
                let dest = staging.join(format!("{kind}s"));
                directory(&dest, true)?;
                install(&dest.join(entry.file_name()), &bytes, false)?;
            }
            assets.push(asset);
        }
    }
    assets.sort_unstable_by(|a, b| a.id().cmp(b.id()));
    Ok((assets, MAX_INPUT - remaining - replaced_bytes))
}

fn current(root: &Path) -> Result<Option<u64>, String> {
    let state = root.join(STATE);
    if !directory(&state, false)? {
        return Ok(None);
    }
    let path = state.join("current");
    if let Err(e) = fs::symlink_metadata(&path) {
        if e.kind() == io::ErrorKind::NotFound {
            return Ok(None);
        }
        return Err(at(&path)(e));
    }
    let bytes = read(&path, 32)?;
    let release = std::str::from_utf8(&bytes)
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .filter(|&n| n > 0)
        .ok_or("Invalid published release pointer")?;
    Ok(Some(release))
}

/// Persistent JSON authoring with explicit live reload. Use one store per session.
#[derive(Debug)]
pub struct Store {
    root: PathBuf,
    registry: Registry,
    published: Option<u64>,
}

/// A validated workspace. Dropping it discards any unpublished seed directory.
pub struct PreparedStore {
    store: Store,
    staging: Option<tempfile::TempDir>,
}

impl PreparedStore {
    /// Install a new workspace atomically, or return the existing one untouched.
    pub fn open(mut self) -> Result<Store, String> {
        if let Some(staging) = self.staging {
            let root = &self.store.root;
            fs::rename(staging.path(), root).map_err(at(root))?;
            let _ = staging.keep();
            self.store.root = root.canonicalize().map_err(at(root))?;
        }
        Ok(self.store)
    }
}

impl Store {
    /// Seed a missing workspace from the original JSON definitions. Runtime
    /// packs flatten template references, so they cannot be used for authoring.
    /// Once the workspace exists its drafts and releases take precedence.
    pub fn open_or_seed(root: impl AsRef<Path>, source: impl AsRef<Path>) -> Result<Self, String> {
        Self::prepare(root, source)?.open()
    }

    /// Validate the workspace before opening a world. Defer installation of a
    /// new library until the caller has accepted the world and its pack.
    pub fn prepare(
        root: impl AsRef<Path>,
        source: impl AsRef<Path>,
    ) -> Result<PreparedStore, String> {
        let root = root.as_ref();
        if directory(root, false)? {
            return Ok(PreparedStore {
                store: Self::open(root)?,
                staging: None,
            });
        }
        let parent = root.parent().ok_or("Missing content parent")?;
        fs::create_dir_all(parent).map_err(at(parent))?;
        let staging = tempfile::tempdir_in(parent).map_err(at(parent))?;
        // Copy only the bytes we validate, never unrelated files or release
        // state. Publish the entire graph in a single rename after validation.
        let (assets, _) = read_sources_into(source.as_ref(), None, Some(staging.path()))?;
        Ok(PreparedStore {
            store: Self {
                root: root.to_owned(),
                registry: Registry::new(assets)?,
                published: None,
            },
            staging: Some(staging),
        })
    }

    pub fn open(root: impl AsRef<Path>) -> Result<Self, String> {
        let root = root.as_ref();
        fs::create_dir_all(root).map_err(at(root))?;
        let registry = load(root)?;
        let published = current(root)?;
        Ok(Self {
            root: root.canonicalize().map_err(at(root))?,
            registry,
            published,
        })
    }
    pub fn root(&self) -> &Path {
        &self.root
    }
    pub fn registry(&self) -> &Registry {
        &self.registry
    }
    pub fn published(&self) -> Option<u64> {
        self.published
    }

    /// Refresh the whole graph. Keep the last known good state on error.
    pub fn reload(&mut self) -> Result<(), String> {
        let registry = load(&self.root)?;
        let published = current(&self.root)?;
        self.registry = registry;
        self.published = published;
        Ok(())
    }

    fn lock(&self) -> Result<File, String> {
        if !directory(&self.root, false)? {
            return Err("Missing content root".into());
        }
        let state = self.root.join(STATE);
        directory(&state, true)?;
        let path = state.join("write.lock");
        if fs::symlink_metadata(&path).is_ok_and(|m| !m.is_file()) {
            return Err("Invalid content lock file".into());
        }
        let lock = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)
            .map_err(at(&path))?;
        lock.try_lock()
            .map_err(|e| format!("Content library is busy: {e}"))?;
        Ok(lock)
    }

    fn candidate(&self, asset: &Asset) -> Result<Registry, String> {
        if let Some(old) = self.registry.get(asset.id()) {
            if asset.kind() != old.kind() {
                return Err(format!("Cannot change kind of {}", asset.id()));
            }
        }
        let mut asset = asset.clone();
        attach_blueprint(&self.root, &mut asset, MAX_INPUT, None)?;
        let id = asset.id().to_owned();
        Registry::new(
            self.registry
                .iter()
                .filter(|a| a.id() != id)
                .cloned()
                .chain([asset]),
        )
    }

    /// Check a possible replacement and all dependants without committing it.
    pub fn validate(&self, asset: &Asset) -> Result<(), String> {
        self.candidate(asset).map(|_| ())
    }

    pub fn create(&mut self, asset: Asset) -> Result<(), String> {
        self.write(asset, None)
    }

    pub fn update(&mut self, asset: Asset, expected_version: u32) -> Result<(), String> {
        self.write(asset, Some(expected_version))
    }

    fn write(&mut self, asset: Asset, expected: Option<u32>) -> Result<(), String> {
        let _lock = self.lock()?;
        let previous = self.registry.get(asset.id()).map(Asset::version);
        if expected != previous {
            return Err(format!(
                "{}: expected version {expected:?}, found {previous:?}",
                asset.id()
            ));
        }
        if expected.is_some_and(|v| asset.version() <= v) {
            return Err("Update requires a higher asset version".into());
        }
        let next = self.candidate(&asset)?;
        let mut bytes = serde_json::to_vec_pretty(&asset).map_err(|e| e.to_string())?;
        bytes.push(b'\n');
        if bytes.len() > MAX_FILE {
            return Err("Asset exceeds 16 MiB".into());
        }
        let dir = self.root.join(format!("{}s", asset.kind()));
        let path = dir.join(format!("{}.json", asset.id()));
        let (disk, used) = read_sources(&self.root, Some(asset.id()))?;
        if disk.iter().ne(self.registry.iter()) {
            return Err("Content changed on disk. Reload before writing.".into());
        }
        let model_size = match next.get(asset.id()) {
            Some(Asset::Template {
                blueprint: Some(model),
                ..
            }) => model.source_size,
            _ => 0,
        };
        if used + bytes.len() + model_size > MAX_INPUT {
            return Err("Library exceeds 64 MiB".into());
        }
        directory(&dir, true)?;
        install(&path, &bytes, previous.is_some())?;
        self.registry = next;
        Ok(())
    }

    /// Write a new immutable pack, then switch the current pointer.
    pub fn publish(&mut self) -> Result<u64, String> {
        let _lock = self.lock()?;
        if read_sources(&self.root, None)?
            .0
            .iter()
            .ne(self.registry.iter())
            || current(&self.root)? != self.published
        {
            return Err("Content changed on disk. Reload before publishing.".into());
        }
        if self.registry.assets.is_empty() {
            return Err("Cannot publish an empty library".into());
        }
        let state = self.root.join(STATE);
        let mut highest = self.published.unwrap_or_default();
        for entry in fs::read_dir(&state).map_err(at(&state))? {
            let name = entry.map_err(at(&state))?.file_name();
            if let Some(n) = name
                .to_str()
                .and_then(|s| s.strip_suffix(".frcp"))
                .and_then(|s| s.parse::<u64>().ok())
            {
                highest = highest.max(n);
            }
        }
        let release = highest.checked_add(1).ok_or("Release numbers exhausted")?;
        let bytes = self.registry.compile()?;
        install(&state.join(format!("{release}.frcp")), &bytes, false)?;
        self.activate(release)?;
        Ok(release)
    }

    fn activate(&mut self, release: u64) -> Result<(), String> {
        install(
            &self.root.join(STATE).join("current"),
            format!("{release}\n").as_bytes(),
            true,
        )?;
        self.published = Some(release);
        Ok(())
    }

    /// Activate a previous pack. Working files and draft previews are untouched.
    pub fn rollback(&mut self, release: u64) -> Result<(), String> {
        let _lock = self.lock()?;
        if current(&self.root)? != self.published {
            return Err("Published release changed on disk. Reload first.".into());
        }
        self.release(release)?;
        self.activate(release)
    }

    pub fn release(&self, release: u64) -> Result<Pack, String> {
        Pack::open_release(&self.root, release)
    }

    /// Validated bytes of an immutable release for transferring to a game server.
    pub fn release_bytes(&self, release: u64) -> Result<Vec<u8>, String> {
        let bytes = read_release(&self.root, release)?;
        Pack::from_bytes(&bytes)?;
        Ok(bytes)
    }
}

fn read_release(root: &Path, release: u64) -> Result<Vec<u8>, String> {
    if release == 0 || !directory(root, false)? || !directory(&root.join(STATE), false)? {
        return Err("Missing release".into());
    }
    let path = root.join(STATE).join(format!("{release}.frcp"));
    read(&path, MAX_BYTES)
}

impl Pack {
    /// Load the live release independently of edits to the source files.
    pub fn open_published(root: impl AsRef<Path>) -> Result<(u64, Self), String> {
        let root = root.as_ref();
        if !directory(root, false)? {
            return Err("Missing content root".into());
        }
        let release = current(root)?.ok_or("No published content")?;
        Ok((release, Self::open_release(root, release)?))
    }

    /// Load an immutable release by number, e.g. for an existing world.
    pub fn open_release(root: impl AsRef<Path>, release: u64) -> Result<Self, String> {
        Pack::from_bytes(&read_release(root.as_ref(), release)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_brick_files_block_loading_and_seeding() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source");
        let root = temp.path().join("content");
        fs::create_dir_all(source.join("bricks")).unwrap();
        fs::write(
            source.join("bricks/clay.json"),
            r#"{"kind":"brick","id":"clay","version":1,"brickId":"0x17300003678CB001"}"#,
        )
        .unwrap();
        let error = Registry::load(&source).unwrap_err();
        assert!(
            error.contains("clay.json") && error.contains("brickId") && error.contains("ground")
        );
        assert_eq!(Store::open_or_seed(&root, &source).unwrap_err(), error);
        assert!(!root.exists());
    }

    #[test]
    fn unrelated_files_in_a_legacy_directory_do_not_block_empty_libraries() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source");
        let root = temp.path().join("content");
        fs::create_dir_all(source.join("bricks")).unwrap();
        fs::write(source.join("bricks/notes.txt"), "notes").unwrap();
        let store = Store::open_or_seed(&root, &source).unwrap();
        assert_eq!(store.registry().iter().len(), 0);
        assert!(!root.join("bricks").exists());
    }

    #[test]
    fn cancelled_seed_leaves_the_next_source_in_control() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("content");
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let pending = Store::prepare(&root, repo.join("content")).unwrap();
        assert!(!root.exists());
        drop(pending);
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 0);

        let source = repo.join("tests/fixtures/content");
        let store = Store::open_or_seed(&root, &source).unwrap();
        let expected = Registry::load(source).unwrap();
        assert!(store.registry().iter().eq(expected.iter()));
        assert!(Registry::load(root).unwrap().iter().eq(expected.iter()));
    }

    #[test]
    fn seeding_preserves_the_graph_and_never_resets_drafts_or_releases() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("mcp/content");
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        let original = Registry::load(&source).unwrap();
        let mut store = Store::open_or_seed(&root, &source).unwrap();
        assert!(store.registry().iter().eq(original.iter()));
        let release = store.publish().unwrap();
        let mut draft = original.get("forest").unwrap().clone();
        let Asset::Biome { version, .. } = &mut draft else {
            panic!("expected a biome");
        };
        *version += 1;
        store
            .update(draft.clone(), original.get("forest").unwrap().version())
            .unwrap();

        let reopened = Store::open_or_seed(&root, temp.path().join("missing")).unwrap();
        assert_eq!(reopened.registry().get("forest"), Some(&draft));
        assert_eq!(reopened.published(), Some(release));
        assert!(Registry::load(source).unwrap().iter().eq(original.iter()));
    }

    #[test]
    fn failed_seed_leaves_no_partial_workspace() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source");
        let root = temp.path().join("content");
        fs::create_dir_all(source.join("templates")).unwrap();
        fs::write(
            source.join("templates/test.json"),
            r#"{"kind":"template","id":"test","version":1,"parts":[{"key":"a","asset":"missing","at":[0,0,0]}]}"#,
        )
        .unwrap();
        assert!(Store::open_or_seed(&root, &source).is_err());
        assert!(!root.exists());
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);
    }
}
