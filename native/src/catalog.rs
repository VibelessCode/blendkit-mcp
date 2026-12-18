//! One lazy Blender catalog worker per MCP session. Its actor blocks on a channel
//! while idle. It never polls the network to keep a worker alive.
use crate::{
    library,
    process::{self, Blender},
    Outcome,
};
use serde_json::{json, Value};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Sender},
        Mutex, OnceLock,
    },
    thread,
    time::{Duration, Instant},
};

struct Request {
    data: Value,
    reply: Sender<Outcome>,
}
enum Message {
    Call(Request),
    Prepare,
    Stop(Sender<()>),
}
static QUEUE: OnceLock<Sender<Message>> = OnceLock::new();
static READY: AtomicBool = AtomicBool::new(false);
static PREPARING: AtomicBool = AtomicBool::new(false);
static DOWNLOADING: Mutex<Option<Instant>> = Mutex::new(None);
const IDLE: Duration = Duration::from_secs(90);

fn stop(worker: &mut Option<Blender>) {
    READY.store(false, Ordering::Release);
    *worker = None;
    library::invalidate();
    crate::preview::clear();
}

pub fn ready() -> bool {
    READY.load(Ordering::Acquire)
}

// Prepare only after a real search returns account-dependent results.
// No idle startup or keepalive and no automatic profile or catalog requests.
pub fn prepare() {
    if !ready() && !PREPARING.swap(true, Ordering::AcqRel) {
        let _ = QUEUE.get_or_init(route).send(Message::Prepare);
    }
}

fn send(worker: &mut Option<Blender>, data: &Value) -> Outcome {
    let timeout = if data["action"] == "download" {
        1260
    } else {
        50
    };
    for _ in 0..2 {
        if !worker.as_mut().is_some_and(Blender::alive) {
            stop(worker);
            let Ok(started) = Blender::launch() else {
                // Fallback only before the request has been sent.
                return process::one_shot("catalog.py", data, timeout);
            };
            *worker = Some(started);
            READY.store(true, Ordering::Release);
        }
        match worker.as_mut().unwrap().request(data, timeout) {
            Ok(reply) if reply["reload_preferences"] == true => {
                // This signal occurs before the worker executes the request.
                stop(worker);
            }
            Ok(reply) => return Ok(reply),
            Err(message) => {
                stop(worker);
                return Err(message);
            }
        }
    }
    Err("Blender preferences changed repeatedly. Wait for Blender to finish saving.".into())
}

fn execute(worker: &mut Option<Blender>, data: &Value) -> Outcome {
    let mut result = send(worker, data)?;
    if result["error"] == "AUTH" {
        stop(worker);
        if process::renew()? {
            result = send(worker, data)?;
        }
        if result["error"] == "AUTH" {
            stop(worker);
        }
    }
    Ok(result)
}

fn route() -> Sender<Message> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut worker = None;
        loop {
            match rx.recv_timeout(IDLE) {
                Ok(Message::Prepare) => {
                    if !worker.as_mut().is_some_and(Blender::alive) {
                        worker = Blender::launch().ok();
                        READY.store(worker.is_some(), Ordering::Release);
                    }
                    PREPARING.store(false, Ordering::Release);
                }
                Ok(Message::Call(request)) => {
                    *DOWNLOADING.lock().unwrap() =
                        (request.data["action"] == "download").then(Instant::now);
                    let result = execute(&mut worker, &request.data);
                    *DOWNLOADING.lock().unwrap() = None;
                    let _ = request.reply.send(result);
                }
                Ok(Message::Stop(ack)) => {
                    stop(&mut worker);
                    let _ = ack.send(());
                    break;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => stop(&mut worker),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
    });
    tx
}

pub fn call(action: &str, mut args: Value) -> Outcome {
    args["action"] = json!(action);
    let long_transfer = DOWNLOADING
        .lock()
        .unwrap()
        .is_some_and(|t| t.elapsed().as_secs() >= 20);
    let data = if action != "download" && long_transfer {
        // An existing long transfer should not stall unrelated catalog reads.
        process::one_shot("catalog.py", &args, 50)?
    } else {
        let (reply, rx) = mpsc::channel();
        QUEUE
            .get_or_init(route)
            .send(Message::Call(Request { data: args, reply }))
            .map_err(|_| "Catalog worker unavailable.")?;
        rx.recv()
            .map_err(|_| "Catalog worker stopped unexpectedly.")??
    };
    if let Some(error) = data["error"].as_str() {
        return Err(if error == "AUTH" {
            "Sign in to the Blendkit add-on in Blender and try again.".into()
        } else {
            error.to_owned()
        });
    }
    if action == "download" {
        library::save(&data)?;
        library::invalidate();
    }
    Ok(data)
}

pub fn shutdown() {
    if let Some(sender) = QUEUE.get() {
        let (tx, rx) = mpsc::channel();
        if sender.send(Message::Stop(tx)).is_ok() {
            let _ = rx.recv_timeout(Duration::from_secs(4));
        }
    }
}
