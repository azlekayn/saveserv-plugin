//! Desktop coordination protocol v1. Kept compatible with SaveServ's
//! src/desktop.rs without requiring a newer core submodule to build the plugin.
use std::fs::{File, OpenOptions};
use std::io;
use std::path::Path;
use fs2::FileExt;
use saveserv::{sha256_hex, Config};

pub struct Lease(File);
impl Drop for Lease {
    fn drop(&mut self) { let _ = FileExt::unlock(&self.0); }
}

fn open(cfg: &Config, key: &str) -> io::Result<File> {
    let dir = cfg.path.with_file_name("locks");
    std::fs::create_dir_all(&dir)?;
    OpenOptions::new().read(true).write(true).create(true).truncate(false)
        .open(dir.join(format!("{}.lock", sha256_hex(key.as_bytes()))))
}

pub fn sync_lock(cfg: &Config) -> io::Result<Lease> {
    let file = open(cfg, "sync-state")?;
    file.lock_exclusive()?;
    Ok(Lease(file))
}

pub fn prepare_state(cfg: &Config, data: &Path) -> io::Result<()> {
    std::fs::create_dir_all(data)?;
    let context = serde_json::json!([cfg.server, cfg.account]).to_string();
    let marker = data.join("sync-context.json");
    if let Ok(old) = std::fs::read_to_string(&marker) {
        if old != context {
            let state = data.join("state.tsv");
            if state.exists() {
                let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
                std::fs::rename(&state, data.join(format!("state-before-switch-{stamp}.tsv")))?;
            }
            let _ = std::fs::remove_file(data.join("use-server-copy"));
        }
    }
    let tmp = marker.with_extension("new");
    std::fs::write(&tmp, context)?;
    std::fs::rename(tmp, marker)
}

pub fn claim_and_register(cfg: &Config, game: &str, title: &str, dir: &Path, patterns: &[String], data: &Path) -> io::Result<Lease> {
    let path = dir.canonicalize().or_else(|_| std::path::absolute(dir))?;
    let key = path.to_string_lossy().into_owned();
    let key = if cfg!(windows) { key.to_lowercase() } else { key };
    let file = open(cfg, &key)?;
    file.lock_exclusive()?;
    let registry = cfg.path.with_file_name("games");
    std::fs::create_dir_all(&registry)?;
    let record = serde_json::json!({"game": game, "title": title, "dir": path,
        "patterns": patterns, "data": std::path::absolute(data)?, "version": 1});
    let dest = registry.join(format!("{}.json", sha256_hex(key.as_bytes())));
    // Folder ownership serializes registration; the desktop ignores partial JSON.
    let tmp = dest.with_extension("new");
    std::fs::write(&tmp, record.to_string())?;
    std::fs::rename(tmp, dest)?;
    Ok(Lease(file))
}
