//! The flattened file tree the add dialog and the Files tab both draw
//! (FR-076, FR-097).

use super::metainfo::TorrentFileEntry;

/// One row of a flattened file tree, in display order.
#[derive(Debug, Clone, PartialEq)]
pub struct FileTreeRow {
    /// Nesting depth; 0 for an entry directly under the torrent.
    pub depth: usize,
    /// The leaf or folder name shown on the row.
    pub name: String,
    /// The full path inside the torrent; folders carry no trailing slash.
    pub path: String,
    /// A folder's rolled-up size, a leaf's own length.
    pub size: u64,
    /// The size-weighted progress over the row's leaves.
    pub progress: f64,
    /// The leaf's flat index; None on a folder row.
    pub index: Option<usize>,
    /// True when every leaf under the row is wanted.
    pub wanted: bool,
    /// True when only some leaves under the row are wanted.
    pub mixed: bool,
}

#[derive(Default)]
struct TreeFolder {
    name: String,
    path: String,
    size: u64,
    wanted_bytes: u64,
    done_bytes: f64,
    folders: Vec<TreeFolder>,
    leaves: Vec<(usize, String, String, u64, f64, bool)>,
}

impl TreeFolder {
    fn insert(&mut self, entry: &TorrentFileEntry) {
        let segments: Vec<&str> = entry
            .path
            .split(['/', '\\'])
            .filter(|segment| !segment.is_empty())
            .collect();
        let mut folder = self;
        for segment in &segments[..segments.len().saturating_sub(1)] {
            let path = if folder.path.is_empty() {
                (*segment).to_string()
            } else {
                format!("{}/{segment}", folder.path)
            };
            let position = match folder
                .folders
                .iter()
                .position(|child| child.name == *segment)
            {
                Some(position) => position,
                None => {
                    folder.folders.push(TreeFolder {
                        name: (*segment).to_string(),
                        path,
                        ..TreeFolder::default()
                    });
                    folder.folders.len() - 1
                }
            };
            folder = &mut folder.folders[position];
        }
        // A torrent with no path at all still has to show one row.
        let name = segments
            .last()
            .map(|segment| (*segment).to_string())
            .unwrap_or_else(|| entry.name.clone());
        folder.leaves.push((
            entry.index,
            name,
            entry.path.clone(),
            entry.size,
            entry.progress,
            entry.wanted,
        ));
    }

    fn roll_up(&mut self) {
        for folder in &mut self.folders {
            folder.roll_up();
        }
        self.folders
            .sort_by(|left, right| left.name.cmp(&right.name));
        self.leaves.sort_by(|left, right| left.1.cmp(&right.1));
        for folder in &self.folders {
            self.size += folder.size;
            self.wanted_bytes += folder.wanted_bytes;
            self.done_bytes += folder.done_bytes;
        }
        for leaf in &self.leaves {
            self.size += leaf.3;
            self.done_bytes += leaf.3 as f64 * leaf.4;
            if leaf.5 {
                self.wanted_bytes += leaf.3;
            }
        }
    }

    fn flatten(&self, depth: usize, rows: &mut Vec<FileTreeRow>) {
        let push_folder = |folder: &TreeFolder, rows: &mut Vec<FileTreeRow>| {
            rows.push(FileTreeRow {
                depth,
                name: folder.name.clone(),
                path: folder.path.clone(),
                size: folder.size,
                progress: if folder.size == 0 {
                    0.0
                } else {
                    (folder.done_bytes / folder.size as f64).clamp(0.0, 1.0)
                },
                index: None,
                wanted: folder.wanted_bytes == folder.size,
                mixed: folder.wanted_bytes != 0 && folder.wanted_bytes != folder.size,
            });
            folder.flatten(depth + 1, rows);
        };
        for folder in &self.folders {
            push_folder(folder, rows);
        }
        for (index, name, path, size, progress, wanted) in &self.leaves {
            rows.push(FileTreeRow {
                depth,
                name: name.clone(),
                path: path.clone(),
                size: *size,
                progress: progress.clamp(0.0, 1.0),
                index: Some(*index),
                wanted: *wanted,
                mixed: false,
            });
        }
    }
}

/// Flatten the metainfo file list into the tree the dialog and the Files tab
/// both draw (FR-076, FR-097).
///
/// Folders sort before leaves and both sort by name, so the same tree is drawn
/// every time it is built.
pub fn file_tree(entries: &[TorrentFileEntry]) -> Vec<FileTreeRow> {
    let mut root = TreeFolder::default();
    for entry in entries {
        root.insert(entry);
    }
    root.roll_up();
    let mut rows = Vec::new();
    root.flatten(0, &mut rows);
    rows
}
