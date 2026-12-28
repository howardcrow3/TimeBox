//! Keeping tasks the same on the person's devices, and letting AI services in from elsewhere. The work
//! is done by `timebox-devices`; this runs it in the background and answers the Connections screen.
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use timebox_core::Store;
use timebox_devices::{forget, is_on, waiting, Asking, Device, Devices, Error, Round};

use crate::{secrets, text, Answer, Tasks};

const SITE: &str = "https://sync.turtlebox.studio";
/// Keychain entry with this device's own keys.
const KEYS: &str = "sync device";
/// Between looks for changes made here.
const BEAT: Duration = Duration::from_secs(2);
/// Before trying again after something went wrong.
const AGAIN: Duration = Duration::from_secs(30);
/// How long a code to link this device works.
const CODE: Duration = Duration::from_secs(600);
/// After letting someone in, how long to look for what they do at every beat.
const EAGER: Duration = Duration::from_secs(180);

#[derive(Default)]
pub struct Sync {
    /// One thing at a time: what the background does and what the person asks for.
    working: tokio::sync::Mutex<()>,
    state: Mutex<Now>,
}

#[derive(Default)]
struct Now {
    /// The code this device shows until another one lets it in, and since when.
    code: Option<(String, Instant)>,
    /// The AI service the person was asked about.
    asking: Option<(String, Asking)>,
    /// When someone was let in last.
    let_in: Option<Instant>,
    synced_at: Option<i64>,
    problem: String,
    left_out: bool,
}

impl Sync {
    fn state(&self) -> MutexGuard<'_, Now> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Tests bring their own service and names. A real build only ever talks to the real service.
fn for_test(name: &str) -> Option<String> {
    cfg!(debug_assertions)
        .then(|| std::env::var(name).ok())
        .flatten()
}

fn site() -> String {
    for_test("TIMEBOX_SYNC_SITE").unwrap_or_else(|| SITE.into())
}

/// What the other devices call this one.
fn name() -> String {
    if let Some(name) = for_test("TIMEBOX_DEVICE_NAME") {
        return name;
    }
    let name = gethostname::gethostname().to_string_lossy().into_owned();
    let name = name.trim_end_matches(".local").trim_end_matches(".lan");
    match name {
        "" | "localhost" if cfg!(target_os = "ios") => "iPhone".into(),
        "" | "localhost" => "Computer".into(),
        n => n.into(),
    }
}

fn say(e: Error) -> String {
    e.to_string()
}

fn store(tasks: &Tasks) -> Answer<&Mutex<Store>> {
    tasks.0.as_ref().map_err(Clone::clone)
}

/// `fresh`: with new keys instead of the ones this device has.
fn devices(tasks: &Tasks, fresh: bool) -> Answer<Devices<'_>> {
    let kept = if fresh { None } else { secrets::get(KEYS) };
    let device = match kept.and_then(|k| Device::from_text(&k).ok()) {
        Some(d) => d,
        None if fresh => {
            let new = Device::new();
            secrets::set(KEYS, &new.to_text())?;
            new
        }
        None => return Err("This device's sync keys are missing from the keychain. Turn sync off here and link this device again.".into()),
    };
    Devices::new(&site(), device, store(tasks)?, &name()).map_err(say)
}

fn on(tasks: &Tasks) -> Answer<bool> {
    is_on(&*tasks.store()?).map_err(text)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Shared {
    id: String,
    /// `device` or `ai`.
    role: String,
    name: String,
    since: i64,
    /// This very device.
    here: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    on: bool,
    /// Shown while this device waits to be let in.
    code: Option<String>,
    synced_at: Option<i64>,
    problem: String,
    left_out: bool,
    members: Vec<Shared>,
    /// What to give an AI service that asks for an address.
    address: String,
}

#[tauri::command]
pub fn sync_status(tasks: State<Tasks>, sync: State<Sync>) -> Answer<Status> {
    let (on, members) = {
        let store = tasks.store()?;
        (is_on(&store).map_err(text)?, store.members().map_err(text)?)
    };
    let me = if on { secrets::get(KEYS) } else { None };
    let me = me.and_then(|k| Device::from_text(&k).ok());
    let me = me.map(|d| d.public().id()).unwrap_or_default();
    let now = sync.state();
    Ok(Status {
        on,
        code: now.code.as_ref().map(|c| c.0.clone()),
        synced_at: now.synced_at,
        problem: now.problem.clone(),
        left_out: now.left_out,
        members: members
            .into_iter()
            .filter(|m| m.role != "recovery")
            .map(|m| Shared {
                here: m.id == me,
                id: m.id,
                role: m.role,
                name: m.name,
                since: m.since,
            })
            .collect(),
        address: format!("{}/mcp", site()),
    })
}

/// Turns sync on for the first device. Gives back the recovery code, to be shown once.
#[tauri::command]
pub async fn sync_start(tasks: State<'_, Tasks>, sync: State<'_, Sync>) -> Answer<String> {
    let _one = sync.working.lock().await;
    if on(&tasks)? {
        return Err("Sync is already on.".into());
    }
    *sync.state() = Now::default();
    let code = devices(&tasks, true)?.start().await.map_err(say)?;
    Ok(code)
}

/// Asks to join the person's other devices. The background notices when one lets this one in.
#[tauri::command]
pub async fn sync_ask(tasks: State<'_, Tasks>, sync: State<'_, Sync>) -> Answer<()> {
    let _one = sync.working.lock().await;
    if on(&tasks)? {
        return Err("Sync is already on.".into());
    }
    *sync.state() = Now::default();
    let code = devices(&tasks, true)?.ask().await.map_err(say)?;
    sync.state().code = Some((code, Instant::now()));
    Ok(())
}

#[tauri::command]
pub fn sync_stop_asking(sync: State<Sync>) {
    sync.state().code = None;
}

#[tauri::command]
pub async fn sync_recover(app: AppHandle, code: String) -> Answer<()> {
    let (tasks, sync) = (app.state::<Tasks>(), app.state::<Sync>());
    let _one = sync.working.lock().await;
    if on(&tasks)? {
        return Err("Sync is already on.".into());
    }
    *sync.state() = Now::default();
    let devices = devices(&tasks, true)?;
    devices.recover(&code).await.map_err(|e| match e {
        Error::Sync(timebox_devices::Problem::Refused { status: 403, .. }) => {
            "No tasks are kept under that recovery code.".into()
        }
        e => say(e),
    })?;
    done(&app, devices.round().await)
}

/// Lets in the device that shows `code`.
#[tauri::command]
pub async fn sync_add(app: AppHandle, code: String) -> Answer<()> {
    let _one = app.state::<Sync>().inner().working.lock().await;
    let tasks = app.state::<Tasks>();
    let r = devices(&tasks, false)?.add(&code).await;
    r.map_err(say)?;
    app.state::<Sync>().state().let_in = Some(Instant::now());
    Ok(())
}

#[tauri::command]
pub async fn sync_remove(app: AppHandle, id: String) -> Answer<()> {
    let _one = app.state::<Sync>().inner().working.lock().await;
    let tasks = app.state::<Tasks>();
    let r = devices(&tasks, false)?.remove(&id).await;
    r.map_err(say)
}

/// Turns sync off on this device only.
#[tauri::command]
pub async fn sync_leave(tasks: State<'_, Tasks>, sync: State<'_, Sync>) -> Answer<()> {
    let _one = sync.working.lock().await;
    // Without its keys there is nothing left to say to the others.
    match devices(&tasks, false) {
        Ok(d) => d.leave().await.map_err(say)?,
        Err(_) => forget(&*tasks.store()?).map_err(text)?,
    }
    off(&sync);
    Ok(())
}

/// Ends sync on every device and deletes what the service has.
#[tauri::command]
pub async fn sync_end(tasks: State<'_, Tasks>, sync: State<'_, Sync>) -> Answer<()> {
    let _one = sync.working.lock().await;
    devices(&tasks, false)?.end().await.map_err(say)?;
    off(&sync);
    Ok(())
}

fn off(sync: &Sync) {
    secrets::delete(KEYS);
    *sync.state() = Now::default();
}

#[derive(Serialize)]
pub struct Guest {
    name: String,
    site: String,
}

/// Who shows this code, for the person to check before [`ai_connect`].
#[tauri::command]
pub async fn ai_asking(
    tasks: State<'_, Tasks>,
    sync: State<'_, Sync>,
    code: String,
) -> Answer<Guest> {
    let asking = devices(&tasks, false)?.asking(&code).await.map_err(say)?;
    let guest = Guest {
        name: asking.name.clone(),
        site: asking.site.clone(),
    };
    sync.state().asking = Some((code, asking));
    Ok(guest)
}

/// Lets in the AI service the person was just asked about.
#[tauri::command]
pub async fn ai_connect(tasks: State<'_, Tasks>, sync: State<'_, Sync>) -> Answer<()> {
    tasks.store()?.may_change().map_err(text)?;
    let _one = sync.working.lock().await;
    let asked = sync.state().asking.take();
    let (code, asking) = asked.ok_or("Type the code first.")?;
    let r = devices(&tasks, false)?.connect(&code, &asking).await;
    r.map_err(say)?;
    sync.state().let_in = Some(Instant::now());
    Ok(())
}

#[tauri::command]
pub async fn ai_disconnect(
    tasks: State<'_, Tasks>,
    sync: State<'_, Sync>,
    id: String,
) -> Answer<()> {
    let _one = sync.working.lock().await;
    let r = devices(&tasks, false)?.disconnect(&id).await;
    r.map_err(say)
}

/// Keeps how a round went, and lets the window know.
fn done(app: &AppHandle, r: Result<Round, Error>) -> Answer<()> {
    let sync = app.state::<Sync>();
    let (mut tell, answer) = match r {
        Ok(round) => {
            let mut now = sync.state();
            let tell = round.changed || !now.problem.is_empty() || now.synced_at.is_none();
            now.problem.clear();
            now.left_out |= round.left_out > 0;
            let since = std::time::UNIX_EPOCH.elapsed().unwrap_or_default();
            now.synced_at = Some(since.as_millis() as i64);
            (tell, Ok(()))
        }
        Err(e) => {
            if matches!(e, Error::Out) {
                forget(&*app.state::<Tasks>().store()?).map_err(text)?;
                off(&sync);
            }
            let why = say(e);
            let was = std::mem::replace(&mut sync.state().problem, why.clone());
            (was != why, Err(why))
        }
    };
    tell |= answer.is_err() && !on(&app.state::<Tasks>())?;
    if tell {
        let _ = app.emit("changed", ());
    }
    answer
}

/// One look in the background. Gives back how long to wait before asking for news again.
async fn look(app: &AppHandle, since: Option<Instant>, wait: Duration) -> Answer<Option<Duration>> {
    let (tasks, sync) = (app.state::<Tasks>(), app.state::<Sync>());
    let Ok(_one) = sync.working.try_lock() else {
        return Ok(None);
    };
    let code = sync.state().code.clone();
    if let Some((code, asked)) = code {
        if asked.elapsed() > CODE {
            let mut now = sync.state();
            now.code = None;
            now.problem = "That code has run out. Ask for a new one.".into();
            drop(now);
            let _ = app.emit("changed", ());
            return Ok(None);
        }
        let devices = devices(&tasks, false)?;
        // Offline for a moment: keep asking. A wrong answer ends it.
        match devices.let_in(&code).await {
            Ok(true) => sync.state().code = None,
            Ok(false) | Err(Error::Sync(timebox_devices::Problem::Offline)) => return Ok(None),
            Err(e) => {
                sync.state().code = None;
                done(app, Err(e))?;
            }
        }
        let _ = app.emit("changed", ());
    }
    let new = {
        let store = tasks.store()?;
        if !is_on(&store).map_err(text)? {
            return Ok(None);
        }
        waiting(&store).map_err(text)?
    };
    let eager = sync.state().let_in.is_some_and(|t| t.elapsed() < EAGER);
    if since.is_some_and(|s| s.elapsed() < if new || eager { BEAT } else { wait }) {
        return Ok(None);
    }
    let round = devices(&tasks, false)?.round().await;
    let wait = round.as_ref().map_or(AGAIN, |r| {
        Duration::from_secs(u64::from(r.wait).clamp(10, 3600))
    });
    let _ = done(app, round);
    Ok(Some(wait))
}

pub fn start(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let (mut since, mut wait) = (None, Duration::ZERO);
        loop {
            match look(&app, since, wait).await {
                Ok(Some(w)) => (since, wait) = (Some(Instant::now()), w),
                Ok(None) => {}
                Err(why) => {
                    let was =
                        std::mem::replace(&mut app.state::<Sync>().state().problem, why.clone());
                    if was != why {
                        let _ = app.emit("changed", ());
                    }
                }
            }
            tokio::time::sleep(BEAT).await;
        }
    });
}
