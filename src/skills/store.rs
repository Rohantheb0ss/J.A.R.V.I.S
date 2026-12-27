use super::*;
use crate::{
    agent::{SkillPath, ToolError, open_skill_path},
    config::SkillsConfig,
};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File, OpenOptions},
    io::{self, BufReader},
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
    },
    path::Component,
};

const DISABLED: &str = ".disabled";
// A managed-only marker, empty until the first revision. Never a loadable resource.
const PROCEDURE: &str = ".procedure";

#[derive(Clone)]
pub(super) struct Store(PathBuf);

impl Store {
    pub(super) fn new(config: &SkillsConfig) -> Result<Self> {
        let path = config
            .directory
            .clone()
            .or_else(|| dirs::data_local_dir().map(|dir| dir.join("Jarvis")))
            .ok_or_else(|| invalid("The local skill directory is unavailable."))?;
        if !path.is_absolute() || path.components().any(|part| part == Component::ParentDir) {
            return Err(invalid(
                "Select an absolute local skill directory without parent traversal.",
            ));
        }
        Ok(Self(path.join(STORE_NAME)))
    }

    fn root(&self) -> Result<Option<SkillPath>> {
        match open_skill_path(&self.0, false, true) {
            Ok(path) if path.metadata.is_dir() => Ok(Some(path)),
            Err(ToolError::Absent) => Ok(None),
            _ => Err(invalid(
                "The skill store must be a regular local directory without links.",
            )),
        }
    }

    pub(super) fn list(&self) -> Result<BTreeMap<String, Entry>> {
        let Some(_root) = self.root()? else {
            return Ok(BTreeMap::new());
        };
        let mut entries = BTreeMap::new();
        for (index, item) in fs::read_dir(&self.0)?.enumerate() {
            if index >= MAX_INSTALLED * 4 {
                return Err(invalid(
                    "The skill store contains too many directory entries.",
                ));
            }
            let item = item?;
            let filename = item.file_name();
            let Some(name) = filename.to_str().filter(|key| super::name(key)) else {
                continue;
            };
            if let Ok(entry) = self.entry(name) {
                if entries.len() >= MAX_INSTALLED {
                    return Err(invalid("The skill catalogue is full."));
                }
                entries.insert(name.to_owned(), entry);
            }
        }
        Ok(entries)
    }

    fn entry(&self, name: &str) -> Result<Entry> {
        let path = self.path(name)?;
        let pin = open_skill_path(&path.join(MANIFEST), true, true).map_err(path_error)?;
        if !pin.metadata.is_file() || pin.metadata.len() > MAX_TEXT as u64 {
            return Err(invalid("SKILL.md must be a regular file of at most 6 KiB."));
        }
        let data = metadata(&mut BufReader::with_capacity(MAX_HEADER, pin.handle()))?;
        if data.name != name {
            return Err(invalid(
                "The installed folder name does not match SKILL.md.",
            ));
        }
        let enabled = match fs::symlink_metadata(path.join(DISABLED)) {
            Ok(_) => false,
            Err(error) if error.kind() == io::ErrorKind::NotFound => true,
            Err(error) => return Err(error.into()),
        };
        let learned = match fs::symlink_metadata(path.join(PROCEDURE)) {
            Ok(_) => true,
            Err(error) if error.kind() == io::ErrorKind::NotFound => false,
            Err(error) => return Err(error.into()),
        };
        Ok(Entry {
            data,
            enabled,
            learned,
        })
    }

    fn path(&self, key: &str) -> Result<PathBuf> {
        if !name(key) {
            return Err(invalid("Use a valid installed skill name."));
        }
        Ok(self.0.join(key))
    }

    pub(super) fn load(
        &self,
        key: &str,
        selected: &Entry,
        resource: Option<&str>,
    ) -> Result<String> {
        let dir = self.path(key)?;
        let _pin = pin_dir(&dir, true)?;
        let current = self.entry(key)?;
        if !current.enabled || &current != selected {
            return Err(invalid(
                "The skill changed or was disabled. Start a new turn to refresh the catalogue.",
            ));
        }
        match resource {
            None => {
                let (data, body, _) = manifest(&dir.join(MANIFEST), true)?;
                if data != selected.data {
                    return Err(invalid("The skill metadata changed. Start a new turn."));
                }
                Ok(body)
            }
            Some(resource) => {
                let path = resource_path(resource).ok_or_else(|| {
                    invalid("Use an exact references/ or templates/ resource path.")
                })?;
                read_text(&dir.join(path), true)
            }
        }
    }

    pub(super) fn package(&self, key: &str) -> Result<Package> {
        self.entry(key)?;
        Package::read(&self.path(key)?, true)
    }

    pub(super) fn install(&self, package: &Package) -> Result<()> {
        let _writer = self.writer()?;
        let dest = self.path(&package.data.name)?;
        if self.list()?.len() >= MAX_INSTALLED {
            return Err(invalid("The skill catalogue is full."));
        }
        absent(&dest)?;
        let stage = tempfile::Builder::new()
            .prefix(".skill-stage-")
            .tempdir_in(&self.0)?;
        package.write_disabled(stage.path())?;
        move_new(stage.path(), &dest)
    }

    #[cfg(feature = "desktop")]
    pub(super) fn revise(&self, current: &Package, replacement: &Package) -> Result<()> {
        let _writer = self.writer()?;
        let key = &current.data.name;
        let dest = self.path(key)?;
        if current.history.is_none()
            || replacement.data.name != *key
            || replacement.history.as_deref() != current.resource(MANIFEST)
        {
            return Err(invalid("Only a reviewed local procedure can be revised."));
        }
        let stage = tempfile::Builder::new()
            .prefix(".skill-stage-")
            .tempdir_in(&self.0)?;
        let next = stage.path().join("next");
        let old = stage.path().join("previous");
        fs::create_dir(&next)?;
        replacement.write_disabled(&next)?;
        if self.package(key)? != *current {
            return Err(invalid("The skill changed. Review it again before saving."));
        }
        // Publish the entire reviewed package at once, including the disabled marker.
        move_new(&dest, &old)?;
        if let Err(error) = move_new(&next, &dest) {
            if move_new(&old, &dest).is_err() {
                // Never let cleanup remove the original if the destination was taken.
                let _ = stage.keep();
                return Err(invalid(
                    "Could not restore the original skill. Its copy is preserved in the skill store.",
                ));
            }
            return Err(error);
        }
        Ok(())
    }

    pub(super) fn enable(&self, key: &str, enable: bool) -> Result<()> {
        self.set_enabled(key, enable, None)
    }

    pub(super) fn set_enabled(
        &self,
        key: &str,
        enable: bool,
        reviewed: Option<&Package>,
    ) -> Result<()> {
        let dir = self.path(key)?;
        let _writer = self.writer()?;
        let _pin = pin_dir(&dir, true)?;
        let state = self.entry(key)?;
        if state.enabled == enable {
            return Ok(());
        }
        let marker = dir.join(DISABLED);
        if enable {
            let package = Package::read(&dir, true)?;
            if package.data != state.data || reviewed.is_some_and(|old| old != &package) {
                return Err(invalid(
                    "The skill changed. Review it again before enabling.",
                ));
            }
            fs::remove_file(marker)?;
        } else {
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(marker)?;
        }
        Ok(())
    }

    pub(super) fn remove(&self, key: &str) -> Result<()> {
        self.remove_reviewed(key, None)
    }

    pub(super) fn remove_reviewed(&self, key: &str, reviewed: Option<&Package>) -> Result<()> {
        let path = self.path(key)?;
        let _writer = self.writer()?;
        self.entry(key)?;
        if let Some(old) = reviewed
            && self.package(key)? != *old
        {
            return Err(invalid(
                "The skill changed. Review it again before removing.",
            ));
        }
        let stage = tempfile::Builder::new()
            .prefix(".skill-removed-")
            .tempdir_in(&self.0)?;
        move_new(&path, &stage.path().join("package"))?;
        stage.close()?;
        Ok(())
    }

    fn writer(&self) -> Result<(SkillPath, File)> {
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT,
        };
        let root = make_dir(&self.0)?;
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(self.0.join(".manage.lock"))
            .map_err(|_| invalid("The skill store is busy or cannot be updated."))?;
        let info = file.metadata()?;
        if !info.is_file() || info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(invalid("The skill store lock is not a regular file."));
        }
        Ok((root, file))
    }
}

#[derive(Clone, Eq, PartialEq)]
pub(super) struct Entry {
    pub(super) data: Metadata,
    pub(super) enabled: bool,
    pub(super) learned: bool,
}

#[derive(PartialEq, Eq)]
pub(super) struct Package {
    pub(super) data: Metadata,
    pub(super) body: String,
    files: BTreeMap<String, String>,
    pub(super) history: Option<String>,
}

impl Package {
    #[cfg(feature = "desktop")]
    pub(super) fn bundled(manifest: &str, resource: Option<(&str, &str)>) -> Result<Self> {
        let (data, body, text) = parse_manifest(manifest.to_owned())?;
        let mut files = BTreeMap::from([(MANIFEST.into(), text)]);
        if let Some((path, content)) = resource {
            if resource_path(path).is_none() {
                return Err(invalid("Invalid bundled skill resource."));
            }
            files.insert(path.into(), content.into());
        }
        if files
            .values()
            .any(|text| text.len() > MAX_TEXT || !ordinary_text(text))
        {
            return Err(invalid("Invalid bundled skill text."));
        }
        Ok(Self {
            data,
            body,
            files,
            history: None,
        })
    }

    pub(super) fn read(dir: &Path, managed: bool) -> Result<Self> {
        let _pin = pin_dir(dir, managed)?;
        let (data, body, text) = manifest(&dir.join(MANIFEST), managed)?;
        let mut package = Self {
            data,
            body,
            files: BTreeMap::from([(MANIFEST.into(), text)]),
            history: None,
        };
        let mut remaining = MAX_ENTRIES;
        package.collect(dir, "", managed, &mut remaining)?;
        if package.files.values().map(String::len).sum::<usize>() > MAX_PACKAGE {
            return Err(invalid("The skill text exceeds 64 KiB in total."));
        }
        Ok(package)
    }

    fn collect(
        &mut self,
        root: &Path,
        prefix: &str,
        managed: bool,
        remaining: &mut usize,
    ) -> Result<()> {
        let mut seen = HashSet::new();
        for child in fs::read_dir(root.join(prefix))? {
            *remaining = remaining
                .checked_sub(1)
                .ok_or_else(|| invalid("A skill may contain at most 24 files and directories."))?;
            let child = child?;
            let name = child.file_name();
            let name = name
                .to_str()
                .ok_or_else(|| invalid("Invalid skill resource name."))?;
            if !seen.insert(name.to_ascii_lowercase()) {
                return Err(invalid("Duplicate skill entry name."));
            }
            if prefix.is_empty() && name == MANIFEST {
                continue;
            }
            if prefix.is_empty() && managed && name == PROCEDURE {
                self.history = Some(read_text(&child.path(), true)?);
                continue;
            }
            if prefix.is_empty() && managed && name == DISABLED {
                let meta = fs::symlink_metadata(child.path())?;
                if !meta.is_file() || meta.file_type().is_symlink() {
                    return Err(invalid("The skill state marker must be a regular file."));
                }
                continue;
            }
            let key = if prefix.is_empty() {
                name.to_owned()
            } else {
                format!("{prefix}/{name}")
            };
            let file_type = child.file_type()?;
            if file_type.is_dir()
                && (if prefix.is_empty() {
                    matches!(name, "references" | "templates")
                } else {
                    prefix.split('/').count() < 3 && resource_component(name)
                })
            {
                let _pin = pin_dir(&child.path(), managed)?;
                self.collect(root, &key, managed, remaining)?;
            } else if file_type.is_file() && resource_path(&key).is_some() {
                let text = read_text(&child.path(), managed)?;
                self.files.insert(key, text);
            } else {
                return Err(invalid(
                    "Skills allow only SKILL.md and supported text resources under references/ or templates/. Links and executables are excluded.",
                ));
            }
        }
        Ok(())
    }

    pub(super) fn paths(&self) -> impl Iterator<Item = &str> {
        self.files.keys().map(String::as_str)
    }

    pub(super) fn resource(&self, key: &str) -> Option<&str> {
        self.files.get(key).map(String::as_str)
    }

    fn write_disabled(&self, directory: &Path) -> Result<()> {
        fs::write(directory.join(DISABLED), [])?;
        if let Some(previous) = &self.history {
            fs::write(directory.join(PROCEDURE), previous)?;
        }
        for (path, text) in &self.files {
            let target = directory.join(path);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(target, text)?;
        }
        Ok(())
    }
}

pub(super) fn create(path: &Path, data: &Metadata) -> Result<()> {
    if path.components().any(|part| part == Component::ParentDir) {
        return Err(invalid("Parent traversal is unavailable."));
    }
    let path = std::path::absolute(path)?;
    let parent = path
        .parent()
        .ok_or_else(|| invalid("Select a new skill folder."))?;
    let _pin = pin_dir(parent, false)?;
    let filename = path
        .file_name()
        .and_then(|part| part.to_str())
        .ok_or_else(|| invalid("Select a valid skill directory name."))?;
    crate::agent::validate_skill_name(filename).map_err(path_error)?;
    absent(&path)?;
    let frontmatter =
        toml::to_string(data).map_err(|_| invalid("Could not write skill metadata."))?;
    let content = format!(
        "+++\n{frontmatter}+++\n\n# {}\n\nDescribe the procedure and reference any supporting files here.\n",
        data.name
    );
    metadata(&mut content.as_bytes())?;
    let stage = tempfile::Builder::new()
        .prefix(".skill-stage-")
        .tempdir_in(parent)?;
    fs::write(stage.path().join(MANIFEST), content)?;
    move_new(stage.path(), &path)
}

pub(super) fn read_text(path: &Path, managed: bool) -> Result<String> {
    let file = open_skill_path(path, true, managed).map_err(path_error)?;
    if !file.metadata.is_file() || file.metadata.len() > MAX_TEXT as u64 {
        return Err(invalid(
            "Use a regular UTF-8 skill text file of at most 6 KiB.",
        ));
    }
    let mut text = String::new();
    file.handle()
        .take(MAX_TEXT as u64 + 1)
        .read_to_string(&mut text)?;
    if text.len() > MAX_TEXT || !ordinary_text(&text) {
        return Err(invalid(
            "Skill text exceeds its limit or contains disallowed control characters or credential-like data.",
        ));
    }
    Ok(text)
}

fn path_error(error: ToolError) -> Error {
    match error {
        ToolError::Absent => invalid("The skill or resource is absent."),
        _ => invalid("Use a regular local skill path without links or protected components."),
    }
}

pub(super) fn pin_dir(path: &Path, managed: bool) -> Result<SkillPath> {
    let pin = open_skill_path(path, false, managed).map_err(path_error)?;
    if !pin.metadata.is_dir() {
        return Err(invalid("Select a skill directory."));
    }
    Ok(pin)
}

fn make_dir(path: &Path) -> Result<SkillPath> {
    match open_skill_path(path, false, true) {
        Ok(pin) if pin.metadata.is_dir() => Ok(pin),
        Err(ToolError::Absent) => {
            let parent = path
                .parent()
                .ok_or_else(|| invalid("The skill store has no parent."))?;
            let _parent = make_dir(parent)?;
            match fs::create_dir(path) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error.into()),
            }
            pin_dir(path, true)
        }
        _ => Err(invalid(
            "The skill store must be a regular local directory without links.",
        )),
    }
}

fn absent(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Ok(_) => Err(invalid("That skill name already exists.")),
        Err(error) => Err(error.into()),
    }
}

pub(super) fn move_new(from: &Path, to: &Path) -> Result<()> {
    use windows_sys::Win32::Storage::FileSystem::MoveFileExW;
    let from: Vec<_> = from.as_os_str().encode_wide().chain([0]).collect();
    let to: Vec<_> = to.as_os_str().encode_wide().chain([0]).collect();
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) } == 0 {
        return Err(io::Error::last_os_error().into());
    }
    Ok(())
}
