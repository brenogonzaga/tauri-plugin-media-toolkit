// Path management utilities based on tauri-plugin-sql patterns
// See: https://github.com/tauri-apps/plugins-workspace/tree/v2/plugins/sql

use std::fs::{create_dir_all, read_dir, remove_file};
#[cfg(any(mobile, all(test, unix)))]
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;

use tauri::{AppHandle, Manager, Runtime};

use crate::error::Error;
use crate::models::CleanupResult;

/// Default retention window for `cleanupCache()`, overridable through
/// `plugins.media-toolkit.cacheMaxAgeHours`.
pub(crate) const DEFAULT_CACHE_MAX_AGE_HOURS: u64 = 24;

/// Default subdirectory for media cache within app_cache_dir. The Kotlin and
/// Swift sides put picked files in the same place.
const MEDIA_CACHE_SUBDIR: &str = "media-cache";

/// Default subdirectory for processed media within app_data_dir
const MEDIA_OUTPUT_SUBDIR: &str = "media";

/// Gets the media cache directory for temporary processing files.
///
/// Uses `app_cache_dir()` as base directory - files here can be deleted anytime.
pub fn get_media_cache_dir<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, Error> {
    let base_path = app
        .path()
        .app_cache_dir()
        .map_err(|e| Error::InvalidPath(format!("Could not determine app cache directory: {e}")))?;

    let full_path = base_path.join(MEDIA_CACHE_SUBDIR);

    create_dir_all(&full_path).map_err(|e| {
        Error::InvalidPath(format!(
            "Could not create cache directory {}: {}",
            full_path.display(),
            e
        ))
    })?;

    Ok(full_path)
}

/// Gets the media output directory for permanent processed files.
///
/// Uses `app_data_dir()` as base directory for user data.
pub fn get_media_output_dir<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, Error> {
    let base_path = app
        .path()
        .app_data_dir()
        .map_err(|e| Error::InvalidPath(format!("Could not determine app data directory: {e}")))?;

    let full_path = base_path.join(MEDIA_OUTPUT_SUBDIR);

    create_dir_all(&full_path).map_err(|e| {
        Error::InvalidPath(format!(
            "Could not create output directory {}: {}",
            full_path.display(),
            e
        ))
    })?;

    Ok(full_path)
}

/// Validates that a path doesn't contain path traversal attacks.
pub fn validate_path(path: &str) -> Result<(), Error> {
    let path_buf = PathBuf::from(path);

    for component in path_buf.components() {
        if let std::path::Component::ParentDir = component {
            return Err(Error::InvalidPath(
                "Path traversal not allowed (contains '..')".to_string(),
            ));
        }
    }

    Ok(())
}

/// The plain path behind an `outputPath` given on mobile, where save dialogs
/// hand out URLs and a relative path has nothing sensible to be relative to
/// but `base`.
#[cfg(any(mobile, all(test, unix)))]
pub(crate) fn mobile_output_path(path: &str, base: &Path) -> Result<String, Error> {
    let invalid = |why| Err(Error::InvalidPath(format!("outputPath '{path}' {why}")));
    if path.is_empty() || path.ends_with('/') {
        return invalid("does not name a file");
    }
    let full = match path.split_once("://") {
        None => Some(base.join(path)),
        Some(("file", _)) => tauri::Url::parse(path)
            .ok()
            .and_then(|url| url.to_file_path().ok()),
        Some(_) => None,
    };
    match full {
        Some(full) => Ok(full.to_string_lossy().into_owned()),
        None => invalid("is not a file path"),
    }
}

/// Deletes the files in the media cache directory older than `max_age_hours`.
pub fn cleanup_old_cache<R: Runtime>(
    app: &AppHandle<R>,
    max_age_hours: u64,
) -> Result<CleanupResult, Error> {
    let max_age = Duration::from_secs(max_age_hours * 3600);
    let mut result = CleanupResult {
        success: true,
        files_deleted: 0,
        bytes_freed: 0,
    };
    for entry in read_dir(get_media_cache_dir(app)?)?.flatten() {
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        let expired = metadata
            .modified()
            .is_ok_and(|at| at.elapsed().is_ok_and(|age| age > max_age));
        if metadata.is_file() && expired && remove_file(entry.path()).is_ok() {
            result.files_deleted += 1;
            result.bytes_freed += metadata.len();
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{remove_dir_all, write, File};
    use std::time::SystemTime;
    use tauri::test::{mock_builder, mock_context, noop_assets};

    #[test]
    #[cfg(unix)]
    fn mobile_outputs_become_plain_absolute_paths() {
        let resolve = |path| mobile_output_path(path, Path::new("/cache"));
        assert_eq!(resolve("/a/take 1%20.mp4").unwrap(), "/a/take 1%20.mp4");
        assert_eq!(resolve("take.mp4").unwrap(), "/cache/take.mp4");
        assert_eq!(
            resolve("file:///a/my%20take.mp4").unwrap(),
            "/a/my take.mp4"
        );
        // Decoded here, so that `writeScope` judges the path really written to.
        assert_eq!(resolve("file:///a/%2e%2e/b.mp4").unwrap(), "/b.mp4");
        for path in ["", "/a/dir/", "content://media/1", "https://x/a.mp4"] {
            assert_eq!(resolve(path).unwrap_err().code(), "INVALID_PATH", "{path}");
        }
    }

    #[test]
    fn only_expired_files_are_cleaned_up() {
        let mut context = mock_context(noop_assets());
        context.config_mut().identifier =
            format!("media-toolkit-cleanup-test-{}", std::process::id());
        let app = mock_builder().build(context).unwrap();
        let cache = get_media_cache_dir(app.handle()).unwrap();
        write(cache.join("fresh.mp3"), "12345").unwrap();
        write(cache.join("stale.mp3"), "123").unwrap();
        File::options()
            .write(true)
            .open(cache.join("stale.mp3"))
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(3 * 3600))
            .unwrap();

        let result = cleanup_old_cache(app.handle(), 2).unwrap();
        assert_eq!((result.files_deleted, result.bytes_freed), (1, 3));
        assert!(cache.join("fresh.mp3").exists());

        remove_dir_all(cache.parent().unwrap()).unwrap();
    }
}
