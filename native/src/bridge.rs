//! Build scene copies with factory startup, or use the existing guarded Rust Blender bridge.
use crate::{library, process, Outcome};
use serde_json::{json, Value};
use std::{env, fs, path::PathBuf, process::Command};
use uuid::Uuid;

pub fn build(mut args: Value) -> Outcome {
    let items = library::resolve(args["items"].take())?;
    let mut source = Value::Null;
    if let Some(file) = args["source"].as_str() {
        let path = dunce::canonicalize(file).map_err(|_| "Source project not found.")?;
        if !path.is_file()
            || !path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("blend"))
        {
            return Err("Source must be an existing Blender project.".into());
        }
        source = json!(path);
    }
    let dir = library::storage()?.join("Projects");
    fs::create_dir_all(&dir).map_err(|_| "Cannot create Blendkit project directory.")?;
    let out = dir.join(format!(
        "Blendkit-{}.blend",
        &Uuid::new_v4().simple().to_string()[..12]
    ));
    let value = process::one_shot(
        "build.py",
        &json!({"source":source,"items":items,"output":out}),
        900,
    )?;
    if let Some(error) = value["error"].as_str() {
        return Err(error.to_owned());
    }
    if !out.is_file() {
        return Err("The new Blender project was not saved.".into());
    }
    Ok(value)
}

fn bridge() -> Outcome<Command> {
    let app = process::from_path("rust-blender-mcp")
        .or_else(|| {
            env::var_os("LOCALAPPDATA")
                .map(|dir| PathBuf::from(dir).join("rust-blender-mcp/bin/rust-blender-mcp.exe"))
        })
        .filter(|path| path.is_file())
        .ok_or("Live import needs rust-blender-mcp. Use blendkit_build for a separate file.")?;
    let mut cmd = process::command(&app);
    cmd.current_dir(process::scripts()?);
    Ok(cmd)
}

pub fn instances() -> Outcome {
    let mut cmd = bridge()?;
    cmd.arg("instances");
    let (ok, text) = process::run(cmd, 12)?;
    if !ok {
        return Err("Cannot list running Blender instances.".into());
    }
    let instances: Vec<_> = text
        .lines()
        .filter(|l| l.starts_with("pid "))
        .filter_map(|line| line.split(" | pipe ").next())
        .collect();
    Ok(json!({"instances":instances}))
}

pub fn live(mut args: Value) -> Outcome {
    let pid = args["pid"]
        .as_u64()
        .filter(|&pid| pid > 0 && pid <= u32::MAX as u64)
        .ok_or("Invalid Blender process ID.")?;
    let items = library::resolve(args["items"].take())?;
    let script = fs::read_to_string(process::scripts()?.join("place.py"))
        .map_err(|_| "Cannot load placement helper.")?;
    // The checked placement schema only permits strings, numbers and arrays after
    // null removal. Serialize them as quoted data, never interpolate field contents.
    let code = format!("{script}\nprint('BLENDKIT_PLACED', place({items}, True))");
    let operation = json!({"Exec":{"code":code}}).to_string();
    if operation.len() > 29000 {
        return Err("Import fewer assets in each live call.".into());
    }
    let mut cmd = bridge()?;
    cmd.args(["--pid", &pid.to_string(), "call", &operation]);
    let (ok, text) = process::run(cmd, 150)?;
    let result = text
        .lines()
        .find_map(|line| line.strip_prefix("BLENDKIT_PLACED "));
    let Some(placed) = result.filter(|_| ok) else {
        return Err("Live import not confirmed. Inspect the scene, PID, target mesh and block names before retrying.".into());
    };
    Ok(json!({"pid":pid,"saved":false,"result":placed.chars().take(3000).collect::<String>()}))
}
