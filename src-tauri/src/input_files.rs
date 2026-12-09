use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

const MEDIA_EXTENSIONS: &[&str] = &[
    "3gp", "aac", "aif", "aifc", "aiff", "amr", "ape", "avi", "caf", "flac", "flv", "m2ts", "m4a",
    "m4b", "m4v", "mka", "mkv", "mov", "mp2", "mp3", "mp4", "mpeg", "mpg", "mts", "oga", "ogg",
    "opus", "ts", "wav", "weba", "webm", "wma", "wmv",
];

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InputFiles {
    pub files: Vec<String>,
    pub skipped: usize,
}

/// Keeps dropped or picked files as given and expands folders into the media
/// files they contain, recursively. Inputs that are neither count as skipped.
pub fn collect(paths: Vec<String>) -> InputFiles {
    let mut result = InputFiles::default();
    for path in paths {
        let path_buf = PathBuf::from(&path);
        if path_buf.is_file() {
            result.files.push(path);
        } else if path_buf.is_dir() {
            collect_media_in_dir(&path_buf, &mut result.files);
        } else {
            result.skipped += 1;
        }
    }
    result
}

fn collect_media_in_dir(dir: &Path, files: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries
        .filter_map(Result::ok)
        .filter(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
        .collect();
    entries.sort_by_key(|entry| entry.file_name());

    for entry in entries {
        // Symlinked folders are not followed, so a link cycle cannot recurse forever.
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if file_type.is_dir() {
            collect_media_in_dir(&path, files);
        } else if path.is_file() && is_media_file(&path) {
            files.push(path.to_string_lossy().into_owned());
        }
    }
}

fn is_media_file(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            MEDIA_EXTENSIONS
                .iter()
                .any(|known| known.eq_ignore_ascii_case(extension))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(path: &Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"").unwrap();
    }

    #[test]
    fn expands_folders_into_sorted_media_files_and_keeps_explicit_files() {
        let root = std::env::temp_dir().join(format!("qwenasr-input-files-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let folder = root.join("folder");
        touch(&folder.join("b.MP3"));
        touch(&folder.join("a.wav"));
        touch(&folder.join("notes.txt"));
        touch(&folder.join(".hidden.wav"));
        touch(&folder.join(".cache/c.wav"));
        touch(&folder.join("nested/d.mp4"));
        let explicit = root.join("explicit.txt");
        touch(&explicit);

        let path = |p: &Path| p.to_string_lossy().into_owned();
        let result = collect(vec![
            path(&explicit),
            path(&folder),
            path(&root.join("missing.wav")),
        ]);

        assert_eq!(
            result,
            InputFiles {
                files: vec![
                    path(&explicit),
                    path(&folder.join("a.wav")),
                    path(&folder.join("b.MP3")),
                    path(&folder.join("nested/d.mp4")),
                ],
                skipped: 1,
            }
        );
        fs::remove_dir_all(&root).unwrap();
    }
}
