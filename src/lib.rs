//! SaveServ as a recomp plugin (`include/recomp_plugin.h`): one
//! shared library that any port implementing that header loads from its
//! `plugins/` folder. It adds a SaveServ tab (pair the device, find the server,
//! see the sync, settle a conflict) and keeps the game's save folder in sync
//! with the player's own server.
//!
//! The save folder is one slot, `<game id>/save`, synced by
//! [`saveserv::folder::sync_folder`]: its files in one archive, so one
//! revision is always one whole save, the same format and history as the
//! `saveserv add` / `run` tool's folder sync.
//!
//! When it syncs:
//! - while the game does not hold its saves (`saves_released`, and
//!   `saves_loading` just before the game reads them): both ways;
//! - while the game runs: uploads only, a settled save at most once a minute
//!   (the server keeps a limited number of revisions per slot), and what is
//!   left at quit (`shutdown`). A newer save on the server waits for the next
//!   start: the game would overwrite it with its next save.
//!
//! Pairing is shared with every other SaveServ client on the device (the
//! `saveserv` tool, other games): `saveserv::Config::default_path()`.
//!
//! Threads: one worker runs everything that waits on the network. The UI
//! (`draw_tab`) only reads the status under a lock no request is made under.

use std::ffi::{c_char, c_int, CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use saveserv::folder::{self, FolderOutcome, Mode, Profile, FOLDER_SLOT};
use saveserv::{Client, Config, Error, Remote, State};

mod desktop;

const ABI: u32 = 1;
/// In game, between two uploads.
const MIN_UPLOAD: Duration = Duration::from_secs(60);
/// After a save: wait this long for more files of the same save.
const SETTLE: Duration = Duration::from_secs(2);
/// A server that did not answer this recently is not waited for again when the game starts.
const OFFLINE_GRACE: Duration = Duration::from_secs(60);

// ---- the C interface (recomp_plugin.h) ------------------------------------------

#[repr(C)]
pub struct RpHost {
    abi: u32,
    size: u32,
    port: *const c_char,
    game_id: *const c_char,
    game_title: *const c_char,
    data_dir: *const c_char,
    save_dir: *const c_char,
    save_files: *const *const c_char,
    lang: *const c_char,
    log: Option<unsafe extern "C" fn(*const c_char)>,
    backup_saves: Option<unsafe extern "C" fn(*const c_char)>,
    save_lock: Option<unsafe extern "C" fn()>,
    save_unlock: Option<unsafe extern "C" fn()>,
    heading: Option<unsafe extern "C" fn(*const c_char)>,
    text: Option<unsafe extern "C" fn(*const c_char, c_int)>,
    button: Option<unsafe extern "C" fn(*const c_char, *const c_char, *const c_char, *const c_char) -> c_int>,
    toggle: Option<unsafe extern "C" fn(*const c_char, *const c_char, c_int, *const c_char) -> c_int>,
    text_input: Option<unsafe extern "C" fn(*const c_char, *const c_char, *mut c_char, usize, *const c_char) -> c_int>,
}

#[repr(C)]
pub struct RpPlugin {
    abi: u32,
    size: u32,
    name: *const c_char,
    tab_label: *const c_char,
    draw_tab: Option<extern "C" fn()>,
    saves_released: Option<extern "C" fn()>,
    saves_loading: Option<extern "C" fn()>,
    saves_committed: Option<extern "C" fn()>,
    shutdown: Option<extern "C" fn(c_int)>,
}

struct Static(RpPlugin);
unsafe impl Sync for Static {}

static PLUGIN: Static = Static(RpPlugin {
    abi: ABI,
    size: std::mem::size_of::<RpPlugin>() as u32,
    name: c"SaveServ".as_ptr(),
    tab_label: c"SaveServ".as_ptr(),
    draw_tab: Some(draw_tab),
    saves_released: Some(saves_released),
    saves_loading: Some(saves_loading),
    saves_committed: Some(saves_committed),
    shutdown: Some(shutdown),
});

/// The host's table; it outlives the plugin (recomp_plugin.h).
#[derive(Clone, Copy)]
struct Host(*const RpHost);
unsafe impl Send for Host {}
unsafe impl Sync for Host {}

fn cs(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap_or_default()
}

unsafe fn rs(p: *const c_char) -> Option<String> {
    (!p.is_null()).then(|| CStr::from_ptr(p).to_string_lossy().into_owned())
}

impl Host {
    fn h(&self) -> &RpHost {
        unsafe { &*self.0 }
    }
    fn log(&self, msg: &str) {
        if let Some(f) = self.h().log {
            let m = cs(&format!("saveserv: {msg}"));
            unsafe { f(m.as_ptr()) }
        }
    }
    /// Read fresh each time: the host fills it in when it knows it.
    fn save_dir(&self) -> Option<PathBuf> {
        unsafe { rs(std::ptr::read_volatile(&self.h().save_dir)) }.filter(|s| !s.is_empty()).map(PathBuf::from)
    }
    fn save_files(&self) -> Option<Vec<String>> {
        let mut p = self.h().save_files;
        if p.is_null() {
            return None;
        }
        let mut out = Vec::new();
        unsafe {
            while !(*p).is_null() {
                out.extend(rs(*p));
                p = p.add(1);
            }
        }
        Some(out)
    }
    fn lock(&self) -> SaveLock {
        if let Some(f) = self.h().save_lock {
            unsafe { f() }
        }
        SaveLock(*self)
    }
    fn heading(&self, t: &str) {
        if let Some(f) = self.h().heading {
            let t = cs(t);
            unsafe { f(t.as_ptr()) }
        }
    }
    fn text(&self, t: &str, warn: bool) {
        if let Some(f) = self.h().text {
            let t = cs(t);
            unsafe { f(t.as_ptr(), warn as c_int) }
        }
    }
    fn button(&self, id: &str, label: &str, value: &str, desc: &str) -> bool {
        let Some(f) = self.h().button else { return false };
        let (id, label, value, desc) = (cs(id), cs(label), cs(value), cs(desc));
        unsafe { f(id.as_ptr(), label.as_ptr(), value.as_ptr(), desc.as_ptr()) != 0 }
    }
    fn text_input(&self, id: &str, label: &str, buf: &mut [u8], desc: &str) -> bool {
        let Some(f) = self.h().text_input else { return false };
        let (id, label, desc) = (cs(id), cs(label), cs(desc));
        unsafe { f(id.as_ptr(), label.as_ptr(), buf.as_mut_ptr() as *mut c_char, buf.len(), desc.as_ptr()) != 0 }
    }
}

struct SaveLock(Host);
impl Drop for SaveLock {
    fn drop(&mut self) {
        if let Some(f) = self.0.h().save_unlock {
            unsafe { f() }
        }
    }
}

// ---- text ---------------------------------------------------------------------

static PT: AtomicBool = AtomicBool::new(false);

/// English, or Portuguese for a host whose menu is in Portuguese.
fn tr(en: &'static str, pt: &'static str) -> &'static str {
    if PT.load(Ordering::Relaxed) {
        pt
    } else {
        en
    }
}

fn ago(t: u64) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let s = now.saturating_sub(t);
    let pt = PT.load(Ordering::Relaxed);
    match (s, pt) {
        (0..=59, false) => "just now".into(),
        (0..=59, true) => "agora".into(),
        (60..=3599, false) => format!("{} min ago", s / 60),
        (60..=3599, true) => format!("há {} min", s / 60),
        (3600..=86_399, false) => format!("{} h ago", s / 3600),
        (3600..=86_399, true) => format!("há {} h", s / 3600),
        (_, false) => format!("{} d ago", s / 86_400),
        (_, true) => format!("há {} d", s / 86_400),
    }
}

// ---- state --------------------------------------------------------------------

/// Where the game is with its saves.
const UNKNOWN: u8 = 0; // no hook yet: nothing is written to the save folder
const RELEASED: u8 = 1; // the game does not hold its saves: both ways
const LOADING: u8 = 2; // saves_loading is running
const IN_GAME: u8 = 3; // uploads only

#[derive(Clone, Copy, PartialEq)]
enum Did {
    Nothing,
    Sent,
    Received,
    /// The save was deleted on the website: it stays deleted until a new save.
    Deleted,
    /// No save here or on the server yet.
    Empty,
}

#[derive(Clone)]
enum Status {
    NotPaired,
    Pairing { pin: String, until: Instant },
    Busy,
    Synced { at: u64, what: Did },
    Offline(String),
    Conflict(Remote),
    Newer(Remote),
    Error(String),
}

struct Shared {
    status: Status,
    /// What the server field shows and edits.
    server_buf: Vec<u8>,
    /// A one-line answer to the last thing the player did (server set, PIN expired...).
    note: Option<(String, bool)>,
    found: Vec<String>,
    discovering: bool,
    /// "Use the server's" chosen in game: applied the next time the saves are released.
    pending_server: bool,
    unpair_armed: Option<Instant>,
    offline_at: Option<Instant>,
}

enum Job {
    Sync,
    Committed,
    Pair,
    Discover,
    SetServer(String),
    Resolve { keep_local: bool },
    Unpair,
    Flush(Sender<()>),
}

struct App {
    host: Host,
    game: String,
    title: String,
    data: PathBuf,
    files: Option<Vec<String>>,
    shared: Mutex<Shared>,
    tx: Mutex<Sender<Job>>,
    /// One sync at a time: the worker's or saves_loading's.
    sync_lock: Mutex<()>,
    phase: AtomicU8,
    cancel_pair: AtomicBool,
    meta_sent: AtomicBool,
    ownership: Mutex<Vec<(PathBuf, desktop::Lease)>>,
}

static APP: OnceLock<App> = OnceLock::new();

fn app() -> Option<&'static App> {
    APP.get()
}

impl App {
    fn claim_save(&self) -> bool {
        let mut ownership = self.ownership.lock().unwrap();
        let Some(dir) = self.host.save_dir() else { return false };
        let key = dir.canonicalize().unwrap_or_else(|_| dir.clone());
        if ownership.iter().any(|(path, _)| path == &key) { return true; }
        match desktop::claim_and_register(&self.cfg(), &self.game, &self.title, &dir,
            &self.files.clone().unwrap_or_default(), &self.data) {
            Ok(lease) => { ownership.push((key, lease)); true },
            Err(e) => { self.set(Status::Error(format!("Cannot claim save folder: {e}"))); false }
        }
    }
    fn send(&self, j: Job) {
        let _ = self.tx.lock().unwrap().send(j);
    }
    fn set(&self, s: Status) {
        self.shared.lock().unwrap().status = s;
    }
    fn note(&self, text: impl Into<String>, warn: bool) {
        self.shared.lock().unwrap().note = Some((text.into(), warn));
    }
    fn cfg(&self) -> Config {
        Config::load(&Config::default_path())
    }
    fn pending_path(&self) -> PathBuf {
        self.data.join("use-server-copy")
    }
}

// ---- sync ---------------------------------------------------------------------------

fn profile(app: &App, dir: PathBuf) -> Profile {
    Profile { name: app.game.clone(), dir, patterns: app.files.clone().unwrap_or_default() }
}

/// The revision of the save this device last synced (the plugin's state.tsv, `State`'s format).
fn base_rev(app: &App) -> Option<u64> {
    let text = std::fs::read_to_string(app.data.join("state.tsv")).ok()?;
    text.lines().find_map(|l| {
        let f: Vec<&str> = l.split('\t').collect();
        (f.len() == 4 && f[0] == app.game && f[1] == FOLDER_SLOT).then(|| f[2].parse().ok()).flatten()
    })
}

/// In game: the save's files copied under the host's save lock, so the upload is one whole save and the lock is not
/// held across the network.
fn snapshot(app: &App, dir: &Path) -> std::io::Result<PathBuf> {
    let snap = app.data.join("snapshot");
    let _ = std::fs::remove_dir_all(&snap);
    let _l = app.host.lock();
    for (rel, path) in folder::list_files(dir, &app.files.clone().unwrap_or_default()) {
        let to = snap.join(&rel);
        if let Some(p) = to.parent() {
            std::fs::create_dir_all(p)?;
        }
        std::fs::copy(&path, &to)?;
    }
    std::fs::create_dir_all(&snap)?;
    Ok(snap)
}

/// One sync of the save folder in `mode` (Both and KeepServer only while the game does not hold its saves).
fn run_sync(app: &App, cfg: &Config, c: &Client, mode: Mode) -> saveserv::Result<FolderOutcome> {
    if !app.claim_save() { return Err(Error::Io("save folder not owned".into())); }
    let _state = desktop::sync_lock(cfg).map_err(|e| Error::Io(e.to_string()))?;
    let current = app.cfg();
    if current.server != cfg.server || current.token != cfg.token || current.account != cfg.account {
        return Err(Error::Io("Connection changed; sync again".into()));
    }
    let context_changed = app.data.join("sync-context.json").exists()
        && std::fs::read_to_string(app.data.join("sync-context.json")).ok().as_deref()
            != Some(serde_json::json!([cfg.server, cfg.account]).to_string().as_str());
    desktop::prepare_state(cfg, &app.data).map_err(|e| Error::Io(e.to_string()))?;
    if context_changed {
        app.shared.lock().unwrap().pending_server = false;
        app.meta_sent.store(false, Ordering::SeqCst);
        if mode == Mode::KeepServer || mode == Mode::KeepLocal {
            return Err(Error::Io("Account or server changed; sync again before choosing a copy".into()));
        }
    }
    let dir = app.host.save_dir().ok_or_else(|| Error::Io("no save folder yet".into()))?;
    let mut st = State::load(&app.data.join("state.tsv"));
    let backups = app.data.join("backups");
    if !app.meta_sent.swap(true, Ordering::SeqCst) {
        let _ = c.set_meta(&app.game, &app.title, None, None, &[]);
    }
    if mode == Mode::UploadOnly || (mode == Mode::KeepLocal && app.phase.load(Ordering::SeqCst) == IN_GAME) {
        let snap = snapshot(app, &dir).map_err(|e| Error::Io(e.to_string()))?;
        return folder::sync_folder(c, &mut st, &profile(app, snap), &backups, mode);
    }
    // A download may come: the host keeps its own backup of the save first (the plugin keeps one too).
    if let Some(f) = app.host.h().backup_saves {
        let remote = c.list(&app.game)?.remove(FOLDER_SLOT);
        if remote.is_some_and(|r| Some(r.rev) != base_rev(app)) && !folder::list_files(&dir, &app.files.clone().unwrap_or_default()).is_empty() {
            unsafe { f(c"sync".as_ptr()) }
        }
    }
    folder::sync_folder(c, &mut st, &profile(app, dir), &backups, mode)
}

fn status_of(o: FolderOutcome) -> Status {
    let did = match o {
        FolderOutcome::Conflict(r) => return Status::Conflict(r),
        FolderOutcome::NewerOnServer(r) => return Status::Newer(r),
        FolderOutcome::Uploaded => Did::Sent,
        FolderOutcome::Downloaded { .. } => Did::Received,
        FolderOutcome::DeletedOnServer => Did::Deleted,
        FolderOutcome::Empty => Did::Empty,
        FolderOutcome::Unchanged => Did::Nothing,
    };
    Status::Synced { at: now(), what: did }
}

/// One sync of the save slot. Downloads only while the game does not hold its saves.
fn sync_pass(app: &App) {
    let _g = app.sync_lock.lock().unwrap();
    let phase = app.phase.load(Ordering::SeqCst);
    let mode = if phase == RELEASED || phase == LOADING { Mode::Both } else { Mode::UploadOnly };
    let cfg = app.cfg();
    if !cfg.paired() {
        let mut s = app.shared.lock().unwrap();
        if !matches!(s.status, Status::Pairing { .. }) {
            s.status = Status::NotPaired;
        }
        return;
    }
    if app.host.save_dir().is_none() {
        return;
    }
    let c = cfg.client().unwrap();
    app.set(Status::Busy);
    let pending = mode == Mode::Both && app.shared.lock().unwrap().pending_server;
    let result = run_sync(app, &cfg, &c, if pending { Mode::KeepServer } else { mode });
    if pending && result.is_ok() {
        app.shared.lock().unwrap().pending_server = false;
        let _ = std::fs::remove_file(app.pending_path());
        app.host.log("the server's save, chosen in game, is in place");
    }
    finish(app, cfg, result);
}

fn finish(app: &App, cfg: Config, result: saveserv::Result<FolderOutcome>) {
    let status = match result {
        Ok(o) => {
            app.shared.lock().unwrap().offline_at = None;
            match o {
                FolderOutcome::Uploaded => app.host.log("uploaded the save"),
                FolderOutcome::Downloaded { .. } => app.host.log("downloaded the save"),
                _ => {}
            }
            status_of(o)
        }
        Err(Error::NotPaired) => {
            // A request using the previous token must not erase a new pairing.
            let current = app.cfg();
            if current.server != cfg.server || current.token != cfg.token {
                app.set(Status::NotPaired);
                return;
            }
            let mut cfg = cfg;
            cfg.token = None;
            cfg.account = None;
            let _ = cfg.save();
            app.note(tr("This device was removed on the website. Pair it again to sync.", "Este aparelho foi removido no site. Pareie de novo para sincronizar."), true);
            Status::NotPaired
        }
        Err(Error::Offline(e)) => {
            app.shared.lock().unwrap().offline_at = Some(Instant::now());
            app.host.log(&format!("offline: {e}"));
            Status::Offline(e)
        }
        Err(e) => {
            app.host.log(&e.to_string());
            Status::Error(e.to_string())
        }
    };
    app.set(status);
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn normalize(url: &str) -> String {
    let u = url.trim().trim_end_matches('/');
    if u.contains("://") {
        u.to_string()
    } else {
        format!("http://{u}")
    }
}

fn set_server(app: &App, url: &str) -> bool {
    let url = normalize(url);
    match Client::new(&url, None).hello() {
        Ok(()) => {
            let mut cfg = app.cfg();
            if cfg.server.as_deref() != Some(url.as_str()) {
                cfg.token = None;
                cfg.account = None;
            }
            cfg.server = Some(url.clone());
            let _ = cfg.save();
            let mut s = app.shared.lock().unwrap();
            s.server_buf = buf_of(&url);
            s.note = Some((tr("Server found. Now pair this device.", "Servidor encontrado. Agora pareie este aparelho.").into(), false));
            true
        }
        Err(e) => {
            app.note(format!("{} {url} ({e})", tr("No SaveServ server answers at", "Nenhum servidor SaveServ responde em")), true);
            false
        }
    }
}

fn pair(app: &App) {
    let cfg = app.cfg();
    let Some(server) = cfg.server.clone() else {
        app.note(tr("Set the server first, or find it.", "Defina o servidor primeiro, ou procure-o."), true);
        return;
    };
    let c = Client::new(&server, None);
    let p = match c.start_pair(&saveserv::hostname()) {
        Ok(p) => p,
        Err(e) => {
            app.note(e.to_string(), true);
            return;
        }
    };
    app.cancel_pair.store(false, Ordering::SeqCst);
    let until = Instant::now() + Duration::from_secs(p.expires);
    app.set(Status::Pairing { pin: format!("{} {}", &p.pin[..p.pin.len() / 2], &p.pin[p.pin.len() / 2..]), until });
    loop {
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(100));
            if app.cancel_pair.load(Ordering::SeqCst) {
                app.set(Status::NotPaired);
                return;
            }
        }
        match c.poll_pair(&p) {
            Ok(None) => continue,
            Ok(Some((token, account))) => {
                let mut cfg = app.cfg();
                cfg.server = Some(server);
                cfg.token = Some(token);
                cfg.account = Some(account);
                cfg.device = Some(saveserv::hostname());
                let _ = cfg.save();
                app.host.log("paired");
                app.note(tr("Paired.", "Pareado."), false);
                app.set(Status::Busy);
                sync_pass(app);
                return;
            }
            Err(Error::Expired) => {
                app.set(Status::NotPaired);
                app.note(tr("The PIN expired. Pair again for a new one.", "O PIN expirou. Pareie de novo para outro."), true);
                return;
            }
            Err(e) => {
                app.set(Status::NotPaired);
                app.note(e.to_string(), true);
                return;
            }
        }
    }
}

fn resolve(app: &App, keep_local: bool) {
    if !keep_local && app.phase.load(Ordering::SeqCst) == IN_GAME {
        // The game would overwrite it with its next save: the next start puts it in place.
        let _ = std::fs::create_dir_all(&app.data);
        let _ = std::fs::write(app.pending_path(), b"1");
        app.shared.lock().unwrap().pending_server = true;
        app.set(Status::Synced { at: now(), what: Did::Nothing });
        app.note(tr("The server's save loads the next time the game starts. Until then, don't save.", "A save do servidor entra na próxima vez que o jogo iniciar. Até lá, não salve."), false);
        return;
    }
    let _g = app.sync_lock.lock().unwrap();
    let cfg = app.cfg();
    let Some(c) = cfg.client().filter(|_| cfg.paired()) else { return };
    app.set(Status::Busy);
    let result = run_sync(app, &cfg, &c, if keep_local { Mode::KeepLocal } else { Mode::KeepServer });
    finish(app, cfg, result);
}

fn worker(app: &'static App, rx: Receiver<Job>) {
    let mut due: Option<Instant> = None; // an in-game upload waiting
    let mut last_upload: Option<Instant> = None;
    loop {
        let job = match due {
            Some(d) => match rx.recv_timeout(d.saturating_duration_since(Instant::now())) {
                Ok(j) => Some(j),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            },
            None => match rx.recv() {
                Ok(j) => Some(j),
                Err(_) => return,
            },
        };
        match job {
            None => {
                due = None;
                last_upload = Some(Instant::now());
                sync_pass(app);
            }
            Some(Job::Committed) => {
                let earliest = last_upload.map_or(Instant::now(), |t| t + MIN_UPLOAD);
                let at = earliest.max(Instant::now() + SETTLE);
                due = Some(due.map_or(at, |d| d.min(at).max(Instant::now() + SETTLE)));
            }
            Some(Job::Sync) => {
                due = None;
                sync_pass(app);
            }
            Some(Job::Flush(ack)) => {
                if due.take().is_some() {
                    sync_pass(app);
                }
                let _ = ack.send(());
            }
            Some(Job::Pair) => pair(app),
            Some(Job::Discover) => {
                let (found, report) = saveserv::discover_verbose(saveserv::DEFAULT_PORT);
                for line in &report {
                    app.host.log(&format!("find server: {line}"));
                }
                let has_server = app.cfg().server.is_some();
                {
                    let mut s = app.shared.lock().unwrap();
                    s.discovering = false;
                    s.found = found.clone();
                    if found.is_empty() {
                        s.note = Some((tr("No server found on this network. Type its address instead.", "Nenhum servidor encontrado nesta rede. Digite o endereço.").into(), true));
                    }
                }
                if found.len() == 1 && !has_server {
                    set_server(app, &found[0]);
                }
            }
            Some(Job::SetServer(u)) => {
                set_server(app, &u);
            }
            Some(Job::Resolve { keep_local }) => resolve(app, keep_local),
            Some(Job::Unpair) => {
                let mut cfg = app.cfg();
                cfg.token = None;
                cfg.account = None;
                let _ = cfg.save();
                app.set(Status::NotPaired);
                app.note(tr("Unpaired. Remove the device on the website's Devices page too.", "Despareado. Remova o aparelho também na página Aparelhos do site."), false);
            }
        }
    }
}

// ---- the hooks ------------------------------------------------------------------------

fn guard(f: impl FnOnce()) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
}

extern "C" fn saves_released() {
    guard(|| {
        let Some(app) = app() else { return };
        if !app.claim_save() { return; }
        app.phase.store(RELEASED, Ordering::SeqCst);
        app.send(Job::Sync);
    })
}

extern "C" fn saves_loading() {
    guard(|| {
        let Some(app) = app() else { return };
        if !app.claim_save() { return; }
        app.phase.store(LOADING, Ordering::SeqCst);
        let recently_offline = app.shared.lock().unwrap().offline_at.is_some_and(|t| t.elapsed() < OFFLINE_GRACE);
        if !recently_offline {
            sync_pass(app); // waits for a sync the worker is running
        }
        app.phase.store(IN_GAME, Ordering::SeqCst);
    })
}

extern "C" fn saves_committed() {
    guard(|| {
        if let Some(app) = app() {
            app.send(Job::Committed);
        }
    })
}

extern "C" fn shutdown(max_ms: c_int) {
    guard(|| {
        let Some(app) = app() else { return };
        app.cancel_pair.store(true, Ordering::SeqCst);
        let (tx, rx) = channel();
        app.send(Job::Flush(tx));
        let _ = rx.recv_timeout(Duration::from_millis(max_ms.max(0) as u64));
    })
}

fn buf_of(s: &str) -> Vec<u8> {
    let mut b = vec![0u8; 256];
    let n = s.len().min(255);
    b[..n].copy_from_slice(&s.as_bytes()[..n]);
    b
}

fn buf_str(b: &[u8]) -> String {
    let n = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..n]).into_owned()
}

extern "C" fn draw_tab() {
    guard(|| {
        let Some(app) = app() else { return };
        let h = app.host;
        let cfg = app.cfg();
        let mut s = app.shared.lock().unwrap();
        let paired = cfg.paired();
        h.heading(tr("Save sync", "Sincronizar saves"));
        if let Some((n, warn)) = &s.note {
            h.text(n, *warn);
        }
        match s.status.clone() {
            Status::Pairing { pin, until } => {
                let host = cfg.host();
                let left = until.saturating_duration_since(Instant::now()).as_secs() / 60 + 1;
                h.heading(&format!("PIN  {pin}"));
                h.text(&format!("{} {host} {}", tr("On", "Em"), tr("open the + cover and type this PIN.", "abra a capa + e digite este PIN.")), false);
                h.text(&format!("{} {left} min.", tr("It expires in", "Expira em")), false);
                if h.button("##ss_cancel", tr("Cancel", "Cancelar"), "", "") {
                    app.cancel_pair.store(true, Ordering::SeqCst);
                }
                return;
            }
            _ if !paired => {
                h.text(tr("Keep this game's saves on your own SaveServ server and carry them between devices. Pair this device once; every game with this plugin uses the pairing.", "Guarde as saves deste jogo no seu próprio servidor SaveServ e leve-as entre aparelhos. Pareie este aparelho uma vez; todo jogo com este plugin usa o pareamento."), false);
                let mut buf = std::mem::take(&mut s.server_buf);
                if h.text_input("##ss_server", tr("Server", "Servidor"), &mut buf, tr("The address of your SaveServ server, like http://saveserv.lan. Or use Find server.", "O endereço do seu servidor SaveServ, como http://saveserv.lan. Ou use Procurar servidor.")) {
                    let typed = buf_str(&buf);
                    if !typed.trim().is_empty() {
                        app.send(Job::SetServer(typed));
                    }
                }
                s.server_buf = buf;
                let searching = if s.discovering { tr("searching…", "procurando…") } else { "" };
                if h.button("##ss_find", tr("Find server", "Procurar servidor"), searching, tr("Look for a SaveServ server on this network.", "Procura um servidor SaveServ nesta rede.")) && !s.discovering {
                    s.discovering = true;
                    s.note = None;
                    app.send(Job::Discover);
                }
                for (i, url) in s.found.clone().iter().enumerate() {
                    if h.button(&format!("##ss_found{i}"), url, tr("use", "usar"), tr("Use this server.", "Usar este servidor.")) {
                        app.send(Job::SetServer(url.clone()));
                    }
                }
                if cfg.server.is_some() && h.button("##ss_pair", tr("Pair this device", "Parear este aparelho"), "", tr("Shows a PIN to type on the server's website.", "Mostra um PIN para digitar no site do servidor.")) {
                    s.note = None;
                    app.send(Job::Pair);
                }
                return;
            }
            _ => {}
        }
        let account = cfg.account.clone().unwrap_or_default();
        h.text(&format!("{} {account} {} {}", tr("Paired with", "Pareado com"), tr("on", "em"), cfg.host()), false);
        match &s.status {
            Status::Busy => h.text(tr("Syncing…", "Sincronizando…"), false),
            Status::Synced { at, what } => {
                let w = match what {
                    Did::Sent => tr("Save sent", "Save enviada"),
                    Did::Received => tr("Save received", "Save recebida"),
                    Did::Deleted => tr("This save was deleted on the website, so it isn't sent again. A new save is.", "Esta save foi apagada no site, então não é enviada de novo. Uma save nova é."),
                    Did::Empty => tr("No save yet, here or on the server", "Nenhuma save ainda, aqui ou no servidor"),
                    Did::Nothing => tr("Up to date", "Em dia"),
                };
                h.text(&format!("{w} · {}", ago(*at)), false);
            }
            Status::Offline(why) => h.text(&format!("{} ({why})", tr("The server didn't answer. Playing from this device's save; it syncs when the server is back.", "O servidor não respondeu. Jogando com a save deste aparelho; sincroniza quando ele voltar.")), true),
            Status::Error(e) => h.text(e, true),
            Status::Newer(r) => h.text(&format!("{} {} ({}). {}", tr("A newer save from", "Uma save mais nova de"), r.device, ago(r.updated), tr("is on the server. It loads the next time the game starts.", "está no servidor. Ela entra na próxima vez que o jogo iniciar.")), true),
            Status::Conflict(r) => {
                h.text(&format!("{} {} ({}). {}", tr("This save changed here and on", "Esta save mudou aqui e em"), r.device, ago(r.updated), tr("Which one do you keep? The other stays on the server as an older revision.", "Qual você mantém? A outra fica no servidor como revisão anterior.")), true);
                if h.button("##ss_keep_local", tr("Keep this device's", "Manter a deste aparelho"), "", "") {
                    app.send(Job::Resolve { keep_local: true });
                }
                if h.button("##ss_keep_server", tr("Use the server's", "Usar a do servidor"), "", "") {
                    app.send(Job::Resolve { keep_local: false });
                }
            }
            _ => {}
        }
        if s.pending_server {
            h.text(tr("The server's save loads the next time the game starts.", "A save do servidor entra na próxima vez que o jogo iniciar."), false);
        }
        let busy = matches!(s.status, Status::Busy);
        if h.button("##ss_sync", tr("Sync now", "Sincronizar agora"), if busy { tr("syncing…", "sincronizando…") } else { "" }, tr("In game only sends this device's save; the start of the game also receives.", "Durante o jogo só envia a save deste aparelho; o início do jogo também recebe.")) && !busy {
            s.note = None;
            app.send(Job::Sync);
        }
        let armed = s.unpair_armed.is_some_and(|t| t.elapsed() < Duration::from_secs(4));
        if h.button("##ss_unpair", tr("Unpair this device", "Desparear este aparelho"), if armed { tr("press again", "pressione de novo") } else { "" }, tr("Forgets the pairing on this device, for every game. Remove it from the website's Devices page too.", "Esquece o pareamento neste aparelho, para todos os jogos. Remova-o também na página Aparelhos do site.")) {
            if armed {
                s.unpair_armed = None;
                app.send(Job::Unpair);
            } else {
                s.unpair_armed = Some(Instant::now());
            }
        }
    })
}

/// # Safety
/// `host` must point to a valid `rp_host` that outlives the plugin (recomp_plugin.h).
#[no_mangle]
pub unsafe extern "C" fn recomp_plugin_init(host: *const RpHost) -> *const RpPlugin {
    if host.is_null() || (*host).abi != ABI || ((*host).size as usize) < std::mem::size_of::<RpHost>() {
        return std::ptr::null();
    }
    let h = Host(host);
    let (Some(game), Some(data)) = (rs((*host).game_id), rs((*host).data_dir)) else {
        h.log("no game id or data folder: not loaded");
        return std::ptr::null();
    };
    if APP.get().is_some() {
        return &PLUGIN.0;
    }
    PT.store(rs((*host).lang).is_some_and(|l| l.to_ascii_lowercase().starts_with("pt")), Ordering::Relaxed);
    let data = PathBuf::from(data);
    let _ = std::fs::create_dir_all(&data);
    let cfg = Config::load(&Config::default_path());
    let (tx, rx) = channel();
    let app = App {
        host: h,
        title: rs((*host).game_title).unwrap_or_else(|| game.clone()),
        game,
        files: h.save_files(),
        shared: Mutex::new(Shared {
            status: if cfg.paired() { Status::Synced { at: now(), what: Did::Nothing } } else { Status::NotPaired },
            server_buf: buf_of(cfg.server.as_deref().unwrap_or("")),
            note: None,
            found: Vec::new(),
            discovering: false,
            pending_server: data.join("use-server-copy").exists(),
            unpair_armed: None,
            offline_at: None,
        }),
        data,
        tx: Mutex::new(tx),
        sync_lock: Mutex::new(()),
        phase: AtomicU8::new(UNKNOWN),
        cancel_pair: AtomicBool::new(false),
        meta_sent: AtomicBool::new(false),
        ownership: Mutex::new(Vec::new()),
    };
    if cfg.paired() {
        // Shown until the first sync says otherwise.
        app.shared.lock().unwrap().status = Status::Busy;
    }
    let _ = APP.set(app);
    let app = APP.get().unwrap();
    std::thread::Builder::new().name("saveserv".into()).spawn(move || worker(app, rx)).ok();
    h.log(&format!("loaded for {} ({})", app.game, if cfg.paired() { cfg.host() } else { "not paired".into() }));
    &PLUGIN.0
}
