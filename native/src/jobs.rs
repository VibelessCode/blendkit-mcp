//! Mutating work uses one queue. Pollable results survive request timeouts.
use crate::{bridge, catalog, Outcome};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{
        mpsc::{self, Sender},
        Arc, Condvar, Mutex, OnceLock,
    },
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;

struct Job {
    started: Instant,
    result: Mutex<Option<Outcome>>,
    ready: Condvar,
}

enum Message {
    Start(String, Value, Arc<Job>),
    Stop(Sender<()>),
}
static TASKS: OnceLock<Mutex<HashMap<String, Arc<Job>>>> = OnceLock::new();
static QUEUE: OnceLock<Sender<Message>> = OnceLock::new();

fn queue() -> Sender<Message> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        while let Ok(msg) = receiver.recv() {
            match msg {
                Message::Start(action, args, job) => {
                    let result = match action.as_str() {
                        "build" => bridge::build(args),
                        "import_live" => bridge::live(args),
                        "download" => catalog::call(&action, args),
                        _ => Err("Unknown job type.".into()),
                    };
                    *job.result.lock().unwrap() = Some(result);
                    job.ready.notify_all();
                }
                Message::Stop(ack) => {
                    let _ = ack.send(());
                    break;
                }
            }
        }
    });
    sender
}

fn tasks() -> &'static Mutex<HashMap<String, Arc<Job>>> {
    TASKS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn start(action: String, args: Value) -> Outcome {
    let id = Uuid::new_v4().to_string();
    let job = Arc::new(Job {
        started: Instant::now(),
        result: Mutex::new(None),
        ready: Condvar::new(),
    });
    {
        let mut tasks = tasks().lock().unwrap();
        tasks.retain(|_, j| {
            j.started.elapsed() < Duration::from_secs(3600) || j.result.lock().unwrap().is_none()
        });
        if tasks.len() >= 100 {
            return Err("Collect the outstanding results with blendkit_job first.".into());
        }
        QUEUE
            .get_or_init(queue)
            .send(Message::Start(action, args, job.clone()))
            .map_err(|_| "Task queue is unavailable.")?;
        tasks.insert(id.clone(), job);
    }
    collect(&id, 22)
}

pub fn collect(id: &str, seconds: u64) -> Outcome {
    let job = tasks()
        .lock()
        .unwrap()
        .get(id)
        .cloned()
        .ok_or("Unknown job. Check blendkit_local after a restart.")?;
    let (guard, _) = job
        .ready
        .wait_timeout_while(
            job.result.lock().unwrap(),
            Duration::from_secs(seconds),
            |r| r.is_none(),
        )
        .unwrap();
    if let Some(result) = guard.clone() {
        drop(guard);
        tasks().lock().unwrap().remove(id);
        return result;
    }
    Ok(json!({"state":"running","job_id":id,"elapsed_seconds":job.started.elapsed().as_secs()}))
}

pub fn shutdown() {
    if let Some(queue) = QUEUE.get() {
        let (tx, rx) = mpsc::channel();
        if queue.send(Message::Stop(tx)).is_ok() {
            let _ = rx.recv_timeout(Duration::from_secs(3));
        }
    }
}
