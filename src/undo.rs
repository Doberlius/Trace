//! Remember file contents before a multi-step write; put them back if a later step fails.

use std::fs;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct Undo {
    saved: Vec<(PathBuf, Option<Vec<u8>>)>,
}

impl Undo {
    /// Record the current content (or absence) of `path`.
    pub fn save(&mut self, path: &Path) {
        self.saved.push((path.to_path_buf(), fs::read(path).ok()));
    }

    /// Restore every saved file: rewrite old content, or delete files that did not exist.
    pub fn restore(self) {
        for (path, content) in self.saved.into_iter().rev() {
            let _ = match content {
                Some(bytes) => fs::write(&path, bytes),
                None => fs::remove_file(&path),
            };
        }
    }
}
