use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::{download, shared, Ears, Engine, Error, Model, Request, Result};

/// This app's name in the shared folder's list of who uses what.
const APP: &str = "timebox";
/// How long the model stays in memory with nothing to do.
const IDLE: Duration = Duration::from_secs(300);

type Load<E> = fn(&[PathBuf]) -> Result<Box<E>>;

/// The model is on when this app has claimed its files in the shared folder and they are there, so
/// there is no separate setting to get out of step. One that reads and writes, or one that listens.
pub struct Local<E: ?Sized = dyn Engine> {
    dir: PathBuf,
    /// What it is made of. Empty when this computer can't hold it.
    files: Vec<Model>,
    load: Option<Load<E>>,
    engine: Mutex<Option<(Box<E>, Instant)>>,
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
const LOAD: Option<Load<dyn Engine>> = Some(|p| Ok(Box::new(crate::llama::Llama::load(&p[0])?)));
#[cfg(feature = "llama")]
const LISTEN: Option<Load<dyn Ears>> =
    Some(|p| Ok(Box::new(crate::llama::Listener::load(&p[0], &p[1])?)));
#[cfg(not(feature = "llama"))]
const LOAD: Option<Load<dyn Engine>> = None;
#[cfg(not(feature = "llama"))]
const LISTEN: Option<Load<dyn Ears>> = None;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Local {
    /// `data_dir` is the system's own data folder: `~/Library/Application Support` or `%APPDATA%`.
    pub fn new(data_dir: &Path) -> Self {
        let model = pick(ram_gb()).into_iter().collect();
        Self::with(shared::shared_models_dir(data_dir), model, LOAD)
    }

    /// Answers one question, loading the model first if needed. Slow: call it off the main thread.
    pub fn ask(&self, req: &Request) -> Result<String> {
        self.used(|e| e.generate(req))
    }
}

impl Local<dyn Ears> {
    /// The model that turns speech into text.
    pub fn voice(data_dir: &Path) -> Self {
        let mut files = catalog(include_str!("../voice.json"));
        let ram = ram_gb();
        files.retain(|m| m.min_ram_gb <= ram);
        Self::with(shared::shared_models_dir(data_dir), files, LISTEN)
    }

    /// What was said, loading the model first if needed. Slow: call it off the main thread.
    pub fn hear(&self, sound: &[f32]) -> Result<String> {
        self.used(|e| e.hear(sound))
    }
}

impl<E: ?Sized> Local<E> {
    fn with(dir: PathBuf, files: Vec<Model>, load: Option<Load<E>>) -> Self {
        Self {
            dir,
            files,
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
        let unavailable = match self.load {
            None => "This build of TimeBox does not include it.",
            _ if self.files.is_empty() => "This computer does not have enough memory for it.",
            _ => "",
        };
        Status {
            unavailable: unavailable.into(),
            on: self.on(),
            here: self.here(),
            getting: self.getting.load(Ordering::SeqCst),
            got_bytes: self.got.load(Ordering::Relaxed),
            size_bytes: self.files.iter().map(|m| m.size_bytes).sum(),
            problem: lock(&self.problem).clone(),
        }
    }

    pub fn on(&self) -> bool {
        self.load.is_some()
            && !self.closing.load(Ordering::SeqCst)
            && self.here()
            && self
                .files
                .iter()
                .all(|m| shared::uses(&self.dir, APP, &m.file))
    }

    fn paths(&self) -> Vec<PathBuf> {
        self.files.iter().map(|m| self.dir.join(&m.file)).collect()
    }

    fn here(&self) -> bool {
        !self.files.is_empty() && self.paths().iter().all(|p| p.exists())
    }

    /// Downloads the model unless a Turtlebox app already did, then claims it.
    pub async fn turn_on(&self) -> Result<()> {
        if self.files.is_empty() || self.load.is_none() {
            return Err(Error::Other(self.status().unavailable));
        }
        if self.getting.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        self.stop.store(false, Ordering::SeqCst);
        self.got.store(0, Ordering::Relaxed);
        lock(&self.problem).clear();
        let done = self.fetch().await;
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

    async fn fetch(&self) -> Result<()> {
        let mut before = 0;
        for m in &self.files {
            download::download(m, &self.dir, &self.stop, |p| {
                self.got.store(before + p.downloaded, Ordering::Relaxed);
            })
            .await?;
            before += m.size_bytes;
            self.got.store(before, Ordering::Relaxed);
        }
        let names: Vec<_> = self.files.iter().map(|m| m.file.clone()).collect();
        shared::register_use(&self.dir, APP, &names)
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
        let done = self
            .files
            .iter()
            .try_for_each(|m| shared::release(&self.dir, APP, &m.file).map(|_| ()));
        self.closing.store(false, Ordering::SeqCst);
        done
    }

    fn used<T>(&self, work: impl FnOnce(&mut E) -> Result<T>) -> Result<T> {
        let mut engine = lock(&self.engine);
        // Looked at only now: it can have been turned off while this waited its turn.
        let (true, Some(load)) = (self.on(), self.load) else {
            return Err(Error::Other("Turn it on in Connections first.".into()));
        };
        if engine.is_none() {
            let e = load(&self.paths()).inspect_err(|e| self.trouble(e))?;
            lock(&self.problem).clear();
            *engine = Some((e, Instant::now()));
        }
        let (e, used) = engine.as_mut().expect("just loaded");
        let answer = work(e);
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

fn catalog(json: &str) -> Vec<Model> {
    serde_json::from_str(json).expect("the built-in catalog is valid")
}

/// The largest model this much memory can hold.
fn pick(ram_gb: u64) -> Option<Model> {
    catalog(include_str!("../catalog.json"))
        .into_iter()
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
        Local::with(dir.into(), vec![m], Some(|_| Ok(Box::new(Echo))))
    }

    #[test]
    fn memory_decides_the_model() {
        assert!(pick(6).is_none());
        assert_eq!(pick(8).unwrap().min_ram_gb, 8);
        assert_eq!(pick(64).unwrap().min_ram_gb, 16);
        assert_eq!(catalog(include_str!("../voice.json")).len(), 2);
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
    async fn a_model_of_two_files_needs_both() {
        let t = tempfile::tempdir().unwrap();
        let mut l = local(t.path());
        l.files.push(Model {
            file: "ears.gguf".into(),
            ..l.files[0].clone()
        });
        std::fs::write(t.path().join("m.gguf"), "model").unwrap();
        assert!(!l.status().here);
        std::fs::write(t.path().join("ears.gguf"), "model").unwrap();
        l.turn_on().await.unwrap();
        assert!(l.on() && l.status().got_bytes == 10);
        l.turn_off().unwrap();
        assert!(!t.path().join("m.gguf").exists() && !t.path().join("ears.gguf").exists());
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
