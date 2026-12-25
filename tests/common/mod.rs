#![allow(dead_code)]
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

pub const BIN: &str = env!("CARGO_BIN_EXE_bitkodi");

/// A directory of our own under the system temp dir, removed on drop.
pub struct Temp(pub PathBuf);

impl Temp {
    pub fn new(tag: &str) -> Temp {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("bitkodi-test-{}-{tag}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir(&dir).unwrap();
        Temp(dir)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

pub fn source_project() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fonts/bitkodi")
}

pub fn copy_latin(from: &Path, to: &Path) {
    for variant in std::fs::read_dir(from.join("latin")).unwrap() {
        let folder = variant.unwrap().path();
        let target = to.join("latin").join(folder.file_name().unwrap());
        std::fs::create_dir_all(&target).unwrap();
        for entry in std::fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            std::fs::copy(&path, target.join(path.file_name().unwrap())).unwrap();
        }
    }
}

pub fn copy_project(to: &Path) {
    let from = source_project();
    std::fs::create_dir_all(to).unwrap();
    std::fs::copy(from.join("bitkodi.toml"), to.join("bitkodi.toml")).unwrap();
    for sub in ["consonant", "vowel"] {
        std::fs::create_dir_all(to.join(sub)).unwrap();
        for entry in std::fs::read_dir(from.join(sub)).unwrap() {
            let path = entry.unwrap().path();
            std::fs::copy(&path, to.join(sub).join(path.file_name().unwrap())).unwrap();
        }
    }
    copy_latin(&from, to);
    std::fs::create_dir_all(to.join("overrides")).unwrap();
}

/// The shipped project without its emoji pictures: what the checks of the Hangul look at.
pub fn copy_without_emoji(to: &Path) {
    copy_project(to);
    for entry in std::fs::read_dir(source_project().join("overrides")).unwrap() {
        let path = entry.unwrap().path();
        std::fs::copy(&path, to.join("overrides").join(path.file_name().unwrap())).unwrap();
    }
}

pub fn run(args: &[&str]) -> Output {
    Command::new(BIN).args(args).output().unwrap()
}
