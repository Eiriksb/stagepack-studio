//! Which talks' folders the user has said may load background maps. The app keeps this itself,
//! in its own data folder, never in a talk: a talk is untrusted, and can't give itself the yes.

use std::collections::BTreeSet;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use slides_engine::write_atomically;

/// The file's name in the app's data folder.
const FILE_NAME: &str = "map-permissions.json";

#[derive(Default, Serialize, Deserialize)]
struct Stored {
    #[serde(default)]
    allowed: BTreeSet<PathBuf>,
}

/// The folders whose talks load background maps without asking.
pub struct TilePermissions {
    file: PathBuf,
    /// Each folder by its canonical path, so however it's written it's the same folder.
    allowed: BTreeSet<PathBuf>,
}

impl TilePermissions {
    /// The permissions kept in `file`. A file that is missing or can't be read counts as no
    /// permissions at all.
    pub fn load(file: PathBuf) -> TilePermissions {
        TilePermissions { allowed: read(&file).allowed, file }
    }

    /// The file these permissions are kept in.
    pub fn file(&self) -> &Path {
        &self.file
    }

    /// Where the app keeps them: in its own data folder, if the system has one.
    pub fn default_file() -> Option<PathBuf> {
        Some(crate::permissions::BuildPermissions::app_folder()?.join(FILE_NAME))
    }

    /// Whether the talk in `folder` loads background maps without asking: `folder` is the same
    /// however it's written.
    pub fn allowed(&self, folder: &Path) -> bool {
        folder.canonicalize().is_ok_and(|folder| self.allowed.contains(&folder))
    }

    /// Says from now on that the talk in `folder` loads background maps without asking, and
    /// writes that down.
    pub fn allow(&mut self, folder: &Path) -> io::Result<()> {
        let folder = folder.canonicalize()?;
        // Another window may have added a folder since this one read the file.
        let mut stored = read(&self.file);
        stored.allowed.extend(self.allowed.iter().cloned());
        stored.allowed.insert(folder);
        let json = serde_json::to_vec_pretty(&stored).map_err(io::Error::other)?;
        if let Some(parent) = self.file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        write_atomically(&self.file, |file| file.write_all(&json))?;
        self.allowed = stored.allowed;
        Ok(())
    }

    /// Reads the file again, for what another window has written since.
    pub fn reload(&mut self) {
        self.allowed.extend(read(&self.file).allowed);
    }
}

fn read(file: &Path) -> Stored {
    std::fs::read(file).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
}
