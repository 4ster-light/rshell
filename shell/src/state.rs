//! Mutable shell state: environment overrides, working directory history,
//! and last command exit status.
//!
//! Environment overrides are tracked in memory rather than mutating the
//! process-wide environment via `unsafe { env::set_var(...) }`, keeping the
//! crate 100% safe Rust and thread-safe for concurrent pipeline stages.

use std::collections::BTreeMap;
use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone)]
pub struct ShellState {
    pub last_status: i32,
    pub old_pwd: Option<PathBuf>,
    env_overrides: BTreeMap<String, Option<String>>,
}

impl Default for ShellState {
    fn default() -> Self {
        Self::new()
    }
}

impl ShellState {
    pub fn new() -> Self {
        let old_pwd = env::var_os("OLDPWD").map(PathBuf::from);
        Self {
            last_status: 0,
            old_pwd,
            env_overrides: BTreeMap::new(),
        }
    }

    /// Look up an environment variable, consulting shell overrides before the
    /// inherited process environment.
    pub fn get_var(&self, key: &str) -> Option<String> {
        match self.env_overrides.get(key) {
            Some(opt) => opt.clone(),
            None => env::var(key).ok(),
        }
    }

    /// Set (and export) an environment variable for this shell and its children.
    pub fn set_var(&mut self, key: String, value: String) {
        self.env_overrides.insert(key, Some(value));
    }

    /// Unset an environment variable for this shell and its children.
    pub fn unset_var(&mut self, key: &str) {
        self.env_overrides.insert(key.to_string(), None);
    }

    /// Compute the effective sorted environment map.
    pub fn effective_env(&self) -> BTreeMap<String, String> {
        let mut map: BTreeMap<String, String> = env::vars().collect();
        for (k, v) in &self.env_overrides {
            match v {
                Some(val) => {
                    map.insert(k.clone(), val.clone());
                }
                None => {
                    map.remove(k);
                }
            }
        }
        map
    }

    /// Apply shell environment overrides to a child [`Command`].
    pub fn apply_env(&self, cmd: &mut Command) {
        for (k, v) in &self.env_overrides {
            match v {
                Some(val) => {
                    cmd.env(k, val);
                }
                None => {
                    cmd.env_remove(k);
                }
            }
        }
    }

    /// Resolve a command name against the effective `PATH`.
    pub fn find_in_path(&self, name: &str) -> Option<PathBuf> {
        if name.is_empty() {
            return None;
        }
        if name.contains('/') {
            let p = PathBuf::from(name);
            return is_executable_file(&p).then_some(p);
        }

        let path_var = self.get_var("PATH")?;
        for dir in env::split_paths(&path_var) {
            let candidate = dir.join(name);
            if is_executable_file(&candidate) {
                return Some(candidate);
            }
        }
        None
    }
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}
