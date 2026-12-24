//! Core of ifmobile Helper. The app sends one [`Command`] per call and receives
//! [`Event`]s; both are JSON unions with the same cases as in ios-app/Core.swift.

mod pair;
mod phone;
mod profile;
mod tunnel;

use anyhow::{Context, Result};
use phone::{Sim, Slot};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::ffi::{c_char, c_void, CStr};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Command {
    Pair {},
    Profile {},
    Read {},
    Repair { slot: Slot },
    Restore { slot: Slot },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
enum Event {
    /// Offer this pairing over Bonjour.
    Advertise {
        name: String,
        port: u16,
        txt: BTreeMap<String, String>,
    },
    Pin {
        code: String,
    },
    Paired {},
    /// The repair is removed and the phone is asked to restart.
    Restarting {},
    Open {
        url: String,
    },
    Phone {
        sims: Vec<Sim>,
    },
    Failed {
        message: String,
        detail: String,
    },
}

/// Where events go. Dropping it sends null, which ends the app's stream however
/// the work ended.
struct App {
    emit: extern "C" fn(*mut c_void, *const c_char),
    context: *mut c_void,
}

// SAFETY: the app accepts events for `context` on any thread.
unsafe impl Send for App {}

impl App {
    fn send(&self, event: &Event) {
        let mut json = serde_json::to_vec(event).unwrap_or_default();
        json.push(0);
        (self.emit)(self.context, json.as_ptr().cast());
    }
}

impl Drop for App {
    fn drop(&mut self) {
        (self.emit)(self.context, std::ptr::null());
    }
}

/// Runs `work` for at most `seconds`. If it fails, the user reads `problem`.
async fn within<T, E>(
    seconds: u64,
    problem: &'static str,
    work: impl Future<Output = Result<T, E>>,
) -> Result<T>
where
    Result<T, E>: Context<T, E>,
{
    tokio::time::timeout(Duration::from_secs(seconds), work)
        .await
        .context(problem)?
        .context(problem)
}

#[tokio::main(flavor = "current_thread")]
async fn run(command: &str, pairing: &Path, app: &App) -> Result<()> {
    let result = execute(serde_json::from_str(command)?, pairing, app).await;
    // Gives the tunnel time to tell the phone that its connections are closed.
    tokio::time::sleep(Duration::from_millis(100)).await;
    result
}

async fn execute(command: Command, pairing: &Path, app: &App) -> Result<()> {
    match command {
        Command::Pair {} => pair::pair(pairing, app).await,
        Command::Profile {} => profile::serve(app).await,
        Command::Read {} => phone::read(pairing, app).await,
        Command::Repair { slot } => phone::repair(slot, pairing, app).await,
        Command::Restore { slot } => phone::restore(slot, pairing, app).await,
    }
}

/// Runs one command on its own thread and returns at once. `emit` receives each
/// event as JSON and finally null, after which `context` is no longer used.
///
/// # Safety
/// `command` and `pairing`, the path of the pairing file, must be C strings.
#[no_mangle]
pub unsafe extern "C" fn im_run(
    command: *const c_char,
    pairing: *const c_char,
    emit: extern "C" fn(*mut c_void, *const c_char),
    context: *mut c_void,
) {
    // SAFETY: guaranteed by the caller.
    let text = |p| unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
    let (command, pairing) = (text(command), PathBuf::from(text(pairing)));
    let app = App { emit, context };
    let work = move || {
        if let Err(error) = run(&command, &pairing, &app) {
            app.send(&Event::Failed { message: error.to_string(), detail: format!("{error:#}") });
        }
    };
    // The connection needs more stack than iOS gives its worker threads. If no
    // thread starts, dropping `app` still ends the stream.
    drop(std::thread::Builder::new().stack_size(8 << 20).spawn(work));
}

/// Whether the WireGuard tunnel is on. From the first call on, this app answers
/// at its other end.
#[no_mangle]
pub extern "C" fn im_tunnel() -> bool {
    tunnel::start();
    tunnel::is_on()
}
