use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use media_sorterr_core::config::Config;

const MAX_PROMPT_ATTEMPTS: usize = 3;

/// Prepare configuration for `scan`: prompt for missing or empty landing and
/// archive folders when running interactively, otherwise fail with guidance.
pub fn prepare_scan_config(mut config: Config) -> Result<Config> {
    let landing_needs_setup = directory_needs_setup(&config.paths.landing_zone);
    let archive_needs_setup = directory_needs_setup(&config.paths.archive_root);
    if landing_needs_setup || archive_needs_setup {
        if !io::stdin().is_terminal() {
            let mut missing = Vec::new();
            if landing_needs_setup {
                missing.push("landing zone");
            }
            if archive_needs_setup {
                missing.push("archive");
            }
            let noun = if missing.len() == 1 {
                "folder is"
            } else {
                "folders are"
            };
            bail!(
                "{} {} missing or empty and stdin is not a terminal.\n\
                 help: pass `--config <FILE>`, or configure paths.landing_zone and \
                 paths.archive_root in media-sorterr.toml",
                missing.join(" and "),
                noun
            );
        }
        eprintln!("Media folder setup (press Enter to accept the current folder)");
        if landing_needs_setup {
            let default = config.paths.landing_zone.clone();
            config.paths.landing_zone = prompt_directory("Landing zone", &default, true)?;
        }
        if archive_needs_setup {
            let default = config.paths.archive_root.clone();
            config.paths.archive_root =
                prompt_directory("Archive", &default, config.paths.create_archive_root)?;
        }
        config.normalize();
    }
    config.ensure_landing_zone()?;
    config.ensure_archive_root()?;
    config.validate()?;
    Ok(config)
}

/// Prepare configuration for `scan-archive`: only the archive folder is
/// prompted for. The configured landing folder is created if missing because
/// configuration validation still requires it to exist.
pub fn prepare_scan_archive_config(mut config: Config) -> Result<Config> {
    if directory_needs_setup(&config.paths.archive_root) {
        if !io::stdin().is_terminal() {
            bail!(
                "archive folder is missing or empty and stdin is not a terminal.\n\
                 help: pass `--config <FILE>`, or configure paths.archive_root in \
                 media-sorterr.toml"
            );
        }
        eprintln!("Media folder setup (press Enter to accept the current folder)");
        let default = config.paths.archive_root.clone();
        config.paths.archive_root =
            prompt_directory("Archive", &default, config.paths.create_archive_root)?;
        config.normalize();
    }
    // The archive scan does not read the landing zone, but Config::validate
    // requires it to be a directory. Create the configured one if necessary.
    config.ensure_landing_zone()?;
    config.ensure_archive_root()?;
    config.validate()?;
    Ok(config)
}

/// Prepare configuration for `detect-archive-structure`: prompt for a missing
/// archive folder when running interactively. An existing empty archive is
/// allowed because the scan itself reports that no media was found.
pub fn prepare_structure_config(mut config: Config) -> Result<Config> {
    let archive_needs_setup =
        config.paths.archive_root.as_os_str().is_empty() || !config.paths.archive_root.is_dir();
    if archive_needs_setup {
        if !io::stdin().is_terminal() {
            bail!(
                "archive folder is missing or not a directory and stdin is not a terminal.\n\
                 help: pass `--config <FILE>`, or configure paths.archive_root in \
                 media-sorterr.toml"
            );
        }
        eprintln!("Media folder setup (press Enter to accept the current folder)");
        let default = config.paths.archive_root.clone();
        config.paths.archive_root =
            prompt_directory("Archive", &default, config.paths.create_archive_root)?;
        config.normalize();
    }
    // The structure scan does not read the landing zone, but Config::validate
    // requires it to be a directory. Create the configured one if necessary.
    config.ensure_landing_zone()?;
    config.ensure_archive_root()?;
    config.validate()?;
    Ok(config)
}

fn directory_needs_setup(path: &Path) -> bool {
    if path.as_os_str().is_empty() || !path.is_dir() {
        return true;
    }
    is_dir_empty(path)
}

fn is_dir_empty(path: &Path) -> bool {
    std::fs::read_dir(path)
        .map(|mut entries| entries.next().is_none())
        .unwrap_or(true)
}

fn prompt_directory(label: &str, default: &Path, allow_create: bool) -> Result<PathBuf> {
    let mut last_error: Option<String> = None;
    for _ in 0..MAX_PROMPT_ATTEMPTS {
        eprint!("{label} folder [{}]: ", default.display());
        let _ = io::stderr().flush();
        let mut line = String::new();
        let read = io::stdin()
            .read_line(&mut line)
            .with_context(|| format!("read {label} folder from stdin"))?;
        if read == 0 {
            return match resolve_directory_choice(default, allow_create) {
                Ok(path) => Ok(warn_if_empty(path)),
                Err(_) => bail!(
                    "no input while choosing the {label} folder; pass `--config <FILE>` or \
                     configure paths in media-sorterr.toml"
                ),
            };
        }
        let trimmed = line.trim();
        let chosen = if trimmed.is_empty() {
            default.to_path_buf()
        } else {
            expand_tilde(trimmed)
        };
        match resolve_directory_choice(&chosen, allow_create) {
            Ok(path) => return Ok(warn_if_empty(path)),
            Err(message) => {
                eprintln!("error: {message}");
                last_error = Some(message);
            }
        }
    }
    // Repeated invalid input: fall back to the configured default when usable.
    match resolve_directory_choice(default, allow_create) {
        Ok(path) => {
            eprintln!(
                "using current configured {label} folder: {}",
                path.display()
            );
            Ok(warn_if_empty(path))
        }
        Err(_) => bail!(
            "could not choose a valid {label} folder: {}",
            last_error.unwrap_or_else(|| "invalid input".into())
        ),
    }
}

fn resolve_directory_choice(
    path: &Path,
    allow_create: bool,
) -> std::result::Result<PathBuf, String> {
    if path.as_os_str().is_empty() {
        return Err("folder path cannot be empty".into());
    }
    if path.exists() {
        if !path.is_dir() {
            return Err(format!("{} exists but is not a directory", path.display()));
        }
    } else {
        if !allow_create {
            return Err(format!(
                "{} does not exist and paths.create_archive_root is false; create it or set \
                 paths.create_archive_root = true",
                path.display()
            ));
        }
        std::fs::create_dir_all(path)
            .map_err(|err| format!("could not create {}: {err}", path.display()))?;
    }
    Ok(path.to_path_buf())
}

fn warn_if_empty(path: PathBuf) -> PathBuf {
    if is_dir_empty(&path) {
        eprintln!(
            "warning: {} is empty; continuing with the selected folder",
            path.display()
        );
    }
    path
}

fn expand_tilde(input: &str) -> PathBuf {
    expand_tilde_with_home(input, home_dir().as_deref())
}

fn expand_tilde_with_home(input: &str, home: Option<&Path>) -> PathBuf {
    if let Some(home) = home {
        if input == "~" {
            return home.to_path_buf();
        }
        if let Some(rest) = input
            .strip_prefix("~/")
            .or_else(|| input.strip_prefix("~\\"))
        {
            return home.join(rest);
        }
    }
    PathBuf::from(input)
}

fn home_dir() -> Option<PathBuf> {
    ["HOME", "USERPROFILE"].iter().find_map(|key| {
        std::env::var_os(key)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "media-sorterr-cli-{name}-{}-{nanos}",
            std::process::id()
        ))
    }

    #[test]
    fn tilde_expansion_uses_home() {
        let home = Path::new("/home/tester");
        assert_eq!(expand_tilde_with_home("~", Some(home)), home);
        assert_eq!(
            expand_tilde_with_home("~/media/inbox", Some(home)),
            home.join("media/inbox")
        );
        assert_eq!(
            expand_tilde_with_home("relative/path", Some(home)),
            PathBuf::from("relative/path")
        );
        assert_eq!(
            expand_tilde_with_home("~other", Some(home)),
            PathBuf::from("~other")
        );
        assert_eq!(expand_tilde_with_home("~", None), PathBuf::from("~"));
    }

    #[test]
    fn directory_setup_detects_missing_and_empty() {
        let base = unique_temp_dir("setup-check");
        let missing = base.join("missing");
        assert!(directory_needs_setup(&missing));

        let empty = base.join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        assert!(directory_needs_setup(&empty));

        std::fs::write(empty.join("photo.jpg"), b"x").unwrap();
        assert!(!directory_needs_setup(&empty));

        let file = base.join("file");
        std::fs::write(&file, b"x").unwrap();
        assert!(directory_needs_setup(&file));

        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn resolve_directory_choice_respects_create_flag() {
        let base = unique_temp_dir("resolve");
        let nested = base.join("archive");

        assert!(resolve_directory_choice(&nested, false).is_err());
        assert!(!nested.exists());

        assert_eq!(resolve_directory_choice(&nested, true).unwrap(), nested);
        assert!(nested.is_dir());

        std::fs::remove_dir_all(&base).unwrap();
    }
}
