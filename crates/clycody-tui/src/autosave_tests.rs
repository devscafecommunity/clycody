//! Saving by itself, end to end.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use clycody_layout::{Action, Rect};

use crate::app::App;
use crate::app_tests::{H, W, app, key, status, typ};

fn open(tag: &str, on: bool) -> (App, PathBuf) {
    let (mut a, d) = app(tag);
    let set = [format!("files.auto_save={on}")];
    let src = clycody_config::ConfigSources::new(None, &d, &set).unwrap();
    a.configure(src.load());
    let path = d.join("x.php");
    fs::write(&path, "disk").unwrap();
    a.open_path(&path).unwrap();
    a.prepare(Rect::new(0, 0, W, H));
    (a, path)
}

fn pause(a: &mut App) -> bool {
    a.tick(Instant::now() + Duration::from_secs(1))
}

fn read(path: &PathBuf) -> String {
    fs::read_to_string(path).unwrap()
}

#[test]
fn saves_after_a_pause_without_a_word() {
    let (mut a, path) = open("auto-on", true);
    typ(&mut a, "ab");
    assert!(a.next_deadline().is_some());
    a.autosave_tick(Instant::now());
    assert_eq!(read(&path), "disk", "not while typing");
    let before = a.status.clone();
    assert!(pause(&mut a));
    assert_eq!(read(&path), "abdisk");
    assert_eq!(a.status, before);
    assert!(a.autosave_deadline().is_none());
    key(&mut a, "ctrl+z");
    pause(&mut a);
    assert_eq!(read(&path), "disk", "undo is an edit too");
}

#[test]
fn off_by_default() {
    assert!(!clycody_config::Config::default().files.auto_save);
    let (mut a, path) = open("auto-off", false);
    typ(&mut a, "a");
    pause(&mut a);
    assert_eq!(read(&path), "disk");
}

#[test]
fn never_over_what_something_else_wrote() {
    let (mut a, path) = open("auto-clash", true);
    typ(&mut a, "a");
    fs::write(&path, "written by sed").unwrap();
    pause(&mut a);
    assert_eq!(read(&path), "written by sed");
    assert!(status(&a).0.contains("changed on disk"));
    key(&mut a, "ctrl+s");
    assert_eq!(read(&path), "adisk", "asked for");
    typ(&mut a, "b");
    fs::remove_file(&path).unwrap();
    pause(&mut a);
    assert!(!path.exists(), "a deleted file stays deleted");
}

#[test]
fn closing_and_quitting_save_first() {
    let (mut a, path) = open("auto-close", true);
    typ(&mut a, "a");
    a.run(Action::TabClose);
    assert!(a.active_editor().is_none());
    assert_eq!(read(&path), "adisk");
    a.open_path(&path).unwrap();
    a.prepare(Rect::new(0, 0, W, H));
    typ(&mut a, "b");
    a.run(Action::AppQuit);
    assert!(a.should_quit);
    assert_eq!(read(&path), "badisk");
}
