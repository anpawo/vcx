//! The bundle, built and signed under `dist`.

use crate::files::{copy, make_folder, remove_folder, run, said};
use crate::places::{DICTATION, Places, program};
use crate::{Outcome, Parts, sign};
use std::path::Path;
use std::process::Command;

const INFO: &str = include_str!("../Info.plist");
/// macOS shows a localized display name only while the file name matches the plist's `CFBundleDisplayName`.
const SHOWN: &str = include_str!("../InfoPlist.strings");

pub fn bundle(install: bool, parts: Parts, places: &Places) -> Outcome {
    if parts.worker || parts.app {
        compile(parts, places)?;
    }
    if parts.dictation {
        compile_dictation(places)?;
    }
    let built = &places.built;
    remove_folder(built)?;
    if install && !parts.every_program() {
        // The part not named stays as installed, so the bundle is sealed over it unchanged.
        copy(&places.installed, built)?;
    }
    let identity = sign::identity();
    if parts.worker {
        let worker = program(built, "vcx-worker");
        copy(&places.workspace.join("target/release/vcx-worker"), &worker)?;
        sign::sign(identity, &worker)?;
    }
    if parts.dictation {
        let dictation = program(built, DICTATION);
        copy(&places.dictation().join(".build/release").join(DICTATION), &dictation)?;
        sign::sign(identity, &dictation)?;
    }
    if parts.app {
        copy(&places.workspace.join("target/release/vcx-rust"), &program(built, "vcx-rust"))?;
        resources(places)?;
    }
    sign::sign(identity, built)
}

/// Cargo unifies features across the packages it is given: a worker built without the app is another binary, which would
/// replace an unchanged part. Both packages are always given, and `--bin` picks what is built.
fn compile(parts: Parts, places: &Places) -> Outcome {
    let mut command = queued();
    command.args(["cargo", "build", "--release", "-j", "2", "-p", "vcx-worker", "-p", "vcx-app"]);
    for (named, name) in [(parts.worker, "vcx-worker"), (parts.app, "vcx-rust")] {
        if named {
            command.args(["--bin", name]);
        }
    }
    run(command.current_dir(&places.workspace))
}

fn compile_dictation(places: &Places) -> Outcome {
    run(queued().args(["swift", "build", "-c", "release"]).current_dir(places.dictation()))
}

/// A build waits for its turn on this Mac.
fn queued() -> Command {
    let queue = vcx_config::homes::home_directory().join(".local/bin/build-stack");
    match queue.is_file() {
        true => Command::new(queue),
        false => Command::new("/usr/bin/env"),
    }
}

fn resources(places: &Places) -> Outcome {
    let contents = places.built.join("Contents");
    let resources = contents.join("Resources");
    remove_folder(&resources)?;
    copy(&places.template(), &resources.join("template"))?;
    copy(&places.workspace.join("VCX.icns"), &resources.join("VCX.icns"))?;
    make_folder(&resources.join("en.lproj"))?;
    write(&resources.join("en.lproj/InfoPlist.strings"), SHOWN)?;
    write(&contents.join("Info.plist"), &INFO.replace("{version}", env!("CARGO_PKG_VERSION")))
}

fn write(path: &Path, text: &str) -> Outcome {
    std::fs::write(path, text).map_err(|error| said("write", path, &error))
}
