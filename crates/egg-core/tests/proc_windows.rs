//! What only Windows has.
#![cfg(windows)]
#![allow(clippy::unwrap_used)]
use egg_core::native::trash;
use std::{fs, path::Path};

/// Wine has no working Recycle Bin, so there this only proves that a failure keeps the files.
#[tokio::test]
async fn the_recycle_bin_takes_it_or_nothing_changes() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path().join("Mundo de Ñandú");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("level.dat"), "x").unwrap();
    let r = trash(&dir).await;
    eprintln!("{r:?}");
    assert_eq!(r.is_ok(), !dir.exists());
    if r.is_err() { assert_eq!(fs::read(dir.join("level.dat")).unwrap(), b"x"); }
    assert!(trash(&d.path().join("no existe")).await.is_err());
    assert!(trash(Path::new("relativo.txt")).await.is_err());
}
