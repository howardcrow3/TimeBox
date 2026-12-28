use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::{download, shared, Engine, Error, Model, Request, Result};

/// This app's name in the shared folder's list of who uses what.
const APP: &str = "timebox";
/// How long the model stays in memory with nothing to do.
const IDLE: Duration = Duration::from_secs(300);

type Load = fn(&Path) -> Result<Box<dyn Engine>>;

/// The model is on when this app has claimed it in the shared folder and the file is there, so
/// there is no separate setting to get out of step.
pub struct Local {
    dir: PathBuf,
    model: Option<Model>,
    load: Option<Load>,
    engine: Mutex<Option<(Box<dyn Engine>, Instant)>>,
    getting: AtomicBool,
    stop: AtomicBool,
    closing: AtomicBool,
    got: AtomicU64,
    problem: Mutex<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// Why it can't be used on this computer. Empty when it can.
    pub unavailable: String,
    pub on: bool,
    /// Already here, for example because CeeVee downloaded it.
    pub here: bool,
    pub getting: bool,
    pub got_bytes: u64,
    pub size_bytes: u64,
    pub problem: String,
}

#[cfg(feature = "llama")]
const LOAD: Option<Load> = Some(|p| Ok(Box::new(crate::llama::Llama::load(p)?)));
#[cfg(not(feature = "llama"))]
const LOAD: Option<Load> = None;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Local {
    /// `data_dir` is the system's own data folder: `~/Library/Application Support` or `%APPDATA%`.
    pub fn new(data_dir: &Path) -> Self {
        Self::with(shared::shared_models_dir(data_dir), pick(ram_gb()), LOAD)
    }

    fn with(dir: PathBuf, model: Option<Model>, load: Option<Load>) -> Self {
        Self {
            dir,
            model,
            load,
            engine: Mutex::default(),
            getting: AtomicBool::default(),
            stop: AtomicBool::default(),
            closing: AtomicBool::default(),
            got: AtomicU64::default(),
            problem: Mutex::default(),
        }
    }

    pub fn status(&self) -> Status {
        let unavailable = match (&self.load, &self.model) {
            (None, _) => "This build of TimeBox does not include it.",
            (_, None) => "This computer does not have enough memory for it.",
            _ => "",
        };
        Status {
            unavailable: unavailable.into(),
            on: self.on(),
            here: self.path().is_some_and(|p| p.exists()),
            getting: self.getting.load(Ordering::SeqCst),
            got_bytes: self.got.load(Ordering::Relaxed),
            size_bytes: self.model.as_ref().map_or(0, |m| m.size_bytes),
            problem: lock(&self.problem).clone(),
        }
    }

    pub fn on(&self) -> bool {
        self.load.is_some()
            && !self.closing.load(Ordering::SeqCst)
            && self
                .model
                .as_ref()
                .is_some_and(|m| shared::uses(&self.dir, APP, &m.file))
            && self.path().is_some_and(|p| p.exists())
    }

    fn path(&self) -> Option<PathBuf> {
        self.model.as_ref().map(|m| self.dir.join(&m.file))
    }

    /// Downloads the model unless a Turtlebox app already did, then claims it.
    pub async fn turn_on(&self) -> Result<()> {
        let (Some(m), Some(_)) = (&self.model, &self.load) else {
            return Err(Error::Other(self.status().unavailable));
        };
        if self.getting.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        self.stop.store(false, Ordering::SeqCst);
        self.got.store(0, Ordering::Relaxed);
        lock(&self.problem).clear();
        let done = download::download(m, &self.dir, &self.stop, |p| {
            self.got.store(p.downloaded, Ordering::Relaxed);
        })
        .await
        .and_then(|_| shared::register_use(&self.dir, APP, std::slice::from_ref(&m.file)));
        self.getting.store(false, Ordering::SeqCst);
        match done {
            Err(Error::Cancelled) => Ok(()),
            Err(e) => {
                self.trouble(&e);
                Err(e)
            }
            Ok(()) => Ok(()),
        }
    }

    /// What was downloaded so far is kept, so turning it on again carries on from there.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    /// Gives up this app's claim. The file goes only when no other Turtlebox app uses it.
    /// Slow when it is in the middle of an answer: call it off the main thread.
    pub fn turn_off(&self) -> Result<()> {
        // Off from this moment, so nothing new is asked while the last answer finishes.
        self.closing.store(true, Ordering::SeqCst);
        *lock(&self.engine) = None;
        lock(&self.problem).clear();
        let done = match &self.model {
            Some(m) => shared::release(&self.dir, APP, &m.file).map(|_| ()),
            None => Ok(()),
        };
        self.closing.store(false, Ordering::SeqCst);
        done
    }

    /// Answers one question, loading the model first if needed. Slow: call it off the main thread.
    pub fn ask(&self, req: &Request) -> Result<String> {
        let mut engine = lock(&self.engine);
        // Looked at only now: it can have been turned off while this waited its turn.
        let (true, Some(load), Some(path)) = (self.on(), self.load, self.path()) else {
            return Err(Error::Other(
                "Turn on the local model in Connections first.".into(),
            ));
        };
        if engine.is_none() {
            let e = load(&path).inspect_err(|e| self.trouble(e))?;
            lock(&self.problem).clear();
            *engine = Some((e, Instant::now()));
        }
        let (e, used) = engine.as_mut().expect("just loaded");
        let answer = e.generate(req);
        *used = Instant::now();
        answer
    }

    /// Frees the memory when it has not been asked anything for a while.
    pub fn rest(&self) {
        // Busy means in use.
        if let Ok(mut e) = self.engine.try_lock() {
            if e.as_ref().is_some_and(|(_, used)| used.elapsed() >= IDLE) {
                *e = None;
            }
        }
    }

    fn trouble(&self, e: &Error) {
        *lock(&self.problem) = e.to_string();
    }
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn ram_gb() -> u64 {
    let mut sys = sysinfo::System::new();
    sys.refresh_memory();
    // A "16 GB" laptop reports a little less.
    (sys.total_memory() as f64 / (1u64 << 30) as f64).round() as u64
}
#[cfg(any(target_os = "ios", target_os = "android"))]
fn ram_gb() -> u64 {
    0
}

/// The largest model this much memory can hold.
fn pick(ram_gb: u64) -> Option<Model> {
    let all: Vec<Model> = serde_json::from_str(include_str!("../catalog.json"))
        .expect("the built-in catalog is valid");
    all.into_iter()
        .filter(|m| m.min_ram_gb <= ram_gb)
        .max_by_key(|m| m.min_ram_gb)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Echo;
    impl Engine for Echo {
        fn generate(&mut self, req: &Request) -> Result<String> {
            Ok(req.prompt.to_uppercase())
        }
    }
    fn hi() -> Request {
        Request {
            prompt: "hi".into(),
            grammar: None,
            max_tokens: 1,
            temperature: 0.0,
        }
    }
    /// A model whose file is the word "model".
    fn local(dir: &Path) -> Local {
        let m = Model {
            file: "m.gguf".into(),
            size_bytes: 5,
            min_ram_gb: 1,
            url: "http://127.0.0.1:1/none".into(),
            sha256: "9372c470eeadd5ecd9c3c74c2b3cb633f8e2f2fad799250a0f70d652b6b825e4".into(),
        };
        Local::with(dir.into(), Some(m), Some(|_| Ok(Box::new(Echo))))
    }

    #[test]
    fn memory_decides_the_model() {
        assert!(pick(6).is_none());
        assert_eq!(pick(8).unwrap().min_ram_gb, 8);
        assert_eq!(pick(64).unwrap().min_ram_gb, 16);
        assert!([8, 16].iter().all(|r| pick(*r).unwrap().sha256.len() == 64));
    }

    #[tokio::test]
    async fn a_model_another_app_downloaded_is_used_and_left_for_it() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("m.gguf"), "model").unwrap();
        shared::register_use(t.path(), "ceevee", &["m.gguf".into()]).unwrap();
        let l = local(t.path());
        // Being there is not permission to read mail with it.
        assert!(l.status().here && !l.status().on && l.ask(&hi()).is_err());
        l.turn_on().await.unwrap();
        assert!(l.on());
        assert_eq!(l.ask(&hi()).unwrap(), "HI");
        l.turn_off().unwrap();
        assert!(!l.on() && l.ask(&hi()).is_err());
        assert!(t.path().join("m.gguf").exists());
    }

    #[tokio::test]
    async fn the_last_app_to_turn_it_off_frees_the_space() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("m.gguf"), "model").unwrap();
        let l = local(t.path());
        l.turn_on().await.unwrap();
        l.turn_off().unwrap();
        assert!(!t.path().join("m.gguf").exists());
    }

    #[tokio::test]
    async fn a_failed_download_says_why_and_can_be_tried_again() {
        let t = tempfile::tempdir().unwrap();
        let l = local(t.path());
        assert!(l.turn_on().await.is_err());
        let s = l.status();
        assert!(
            !s.on && !s.getting && s.problem.contains("download"),
            "{s:?}"
        );
    }
}
