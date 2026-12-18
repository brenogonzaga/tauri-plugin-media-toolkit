//! Confining output files to the directories listed in `writeScope`.

use std::path::{Path, PathBuf};

use tauri::{AppHandle, Manager, Runtime};

use crate::error::{Error, Result};
use crate::models::Config;
use crate::paths::validate_path;

/// Empty means unrestricted.
#[derive(Default)]
pub(crate) struct WriteScope(Vec<PathBuf>);

impl WriteScope {
    /// Resolves the path variables, such as `$APPDATA`, of the configured roots.
    pub fn from_config<R: Runtime>(app: &AppHandle<R>, config: &Config) -> Result<Self> {
        let roots = config.write_scope.iter().map(|root| {
            app.path().parse(root).map_err(|e| {
                Error::InvalidPath(format!("writeScope entry '{}': {e}", root.display()))
            })
        });
        Ok(Self(roots.collect::<Result<_>>()?))
    }

    pub fn check(&self, path: &str) -> Result<()> {
        validate_path(path)?;
        if self.0.is_empty() {
            return Ok(());
        }
        let target = resolve(Path::new(path));
        if self.0.iter().any(|root| target.starts_with(resolve(root))) {
            Ok(())
        } else {
            Err(Error::PermissionDenied(format!(
                "writing to '{path}' is outside the configured writeScope"
            )))
        }
    }
}

/// Follows the symlinks of whatever part of `path` exists already: neither an
/// output file nor, on a first run, its directory has to.
fn resolve(path: &Path) -> PathBuf {
    for ancestor in path.ancestors() {
        if let Ok(real) = ancestor.canonicalize() {
            return match path.strip_prefix(ancestor) {
                Ok(rest) if !rest.as_os_str().is_empty() => real.join(rest),
                _ => real,
            };
        }
    }
    path.to_path_buf()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allows(scope: &WriteScope, path: &Path) -> bool {
        scope.check(path.to_str().unwrap()).is_ok()
    }

    #[test]
    fn no_scope_allows_everything() {
        assert!(WriteScope::default().check("/anywhere/at/all.mp4").is_ok());
    }

    #[test]
    fn a_scope_confines_outputs_to_its_roots() {
        let root = std::env::temp_dir().join(format!("media-toolkit-scope-{}", std::process::id()));
        let scope = WriteScope(vec![root.clone()]);

        // Neither the root nor the subdirectory has to exist yet.
        assert!(allows(&scope, &root.join("new/ok.mp4")));
        std::fs::create_dir_all(&root).unwrap();
        assert!(allows(&scope, &root.join("new/ok.mp4")));

        let outside = scope.check("/etc/definitely-not-here.mp4").unwrap_err();
        assert_eq!(outside.code(), "PERMISSION_DENIED");
        assert!(!allows(&scope, &root.join("..").join("escaped.mp4")));
        let sibling = PathBuf::from(format!("{}-sibling/x.mp4", root.display()));
        assert!(!allows(&scope, &sibling));

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/etc", root.join("link")).unwrap();
            assert!(!allows(&scope, &root.join("link/escaped.mp4")));
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
