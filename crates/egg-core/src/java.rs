//! Keeps private copies of Eclipse Temurin inside the app's data folder. Never touches the system Java or PATH.
use crate::error::{AppError, Result};
use crate::fsutil::{move_dir, read_names, remove_tree, unzip};
use crate::http::{field, no_checksum, odd, Algorithm, Checksum, Download, Http, FRESH};
use crate::jsstr::now_ms;
use crate::types::{CancellationToken, OnProgress};
use futures_util::future::{BoxFuture, FutureExt, Shared};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

const EXE: &str = if cfg!(windows) { "java.exe" } else { "java" };
type Job = Shared<BoxFuture<'static, Result<PathBuf>>>;

struct Inner { root: PathBuf, http: Arc<Http>, over: Option<PathBuf>, in_flight: Mutex<HashMap<u32, Job>> }
#[derive(Clone)]
pub struct JavaManager(Arc<Inner>);

impl JavaManager {
    pub fn new(root: impl Into<PathBuf>, http: Arc<Http>) -> Self { Self(Arc::new(Inner { root: root.into(), http, over: None, in_flight: Mutex::default() })) }
    /// Uses this Java for every version, so tests do not download one.
    #[cfg(feature = "test-hooks")]
    pub fn with_override(root: impl Into<PathBuf>, http: Arc<Http>, java: impl Into<PathBuf>) -> Self {
        Self(Arc::new(Inner { root: root.into(), http, over: Some(java.into()), in_flight: Mutex::default() }))
    }

    /// Path of java for a major version, or `None` if it has not been downloaded yet.
    pub fn find(&self, major: u32) -> Option<PathBuf> { self.0.find(major) }

    pub fn installed(&self) -> Vec<u32> {
        let number = |n: &String| n.strip_prefix("java-").filter(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))?.parse::<u32>().ok();
        let mut out: Vec<u32> = dir_names(&self.0.root).iter().filter_map(number).filter(|n| *n > 0 && self.find(*n).is_some()).collect();
        out.sort_unstable();
        out
    }

    /// Two servers that need the same Java share one download. The first one gets the progress and is the one that can cancel it.
    pub async fn ensure(&self, major: u32, on_progress: &OnProgress, signal: &CancellationToken) -> Result<PathBuf> {
        let job = {
            let mut jobs = self.0.in_flight.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(have) = self.find(major) { return Ok(have); }
            if let Some(running) = jobs.get(&major) { running.clone() } else {
                let (me, on_progress, signal) = (self.0.clone(), on_progress.clone(), signal.clone());
                // Its own task, so it goes on when the one that asked first stops waiting.
                let task = tokio::spawn(async move {
                    let r = me.fetch(major, &on_progress, &signal).await;
                    me.in_flight.lock().unwrap_or_else(PoisonError::into_inner).remove(&major);
                    r
                });
                let job = async move { task.await.unwrap_or_else(|e| Err(AppError::unexpected(e))) }.boxed().shared();
                jobs.insert(major, job.clone());
                job
            }
        };
        job.await
    }

    pub fn asset_url(major: u32, image: &str) -> String {
        format!("https://api.adoptium.net/v3/assets/latest/{major}/hotspot?architecture=x64&image_type={image}&os=windows&vendor=eclipse")
    }
}

impl Inner {
    fn find(&self, major: u32) -> Option<PathBuf> {
        self.over.clone().or_else(|| Some(self.root.join(format!("java-{major}")).join("bin").join(EXE)).filter(|p| p.exists()))
    }
    async fn fetch(&self, major: u32, on_progress: &OnProgress, signal: &CancellationToken) -> Result<PathBuf> {
        let missing = || AppError::new("javaMissing").with("major", major);
        let mut found = None;
        for image in ["jre", "jdk"] {
            let list = match self.http.json(&JavaManager::asset_url(major, image), FRESH).await { Err(e) if e.is("notFound") => continue, r => r? };
            let package = |a: &Value| a.get("binary")?.get("package").filter(|p| field(p, "name").ends_with(".zip")).cloned();
            found = list.as_array().ok_or_else(|| odd("assets"))?.iter().find_map(package);
            if found.is_some() { break; }
        }
        let package = found.ok_or_else(missing)?;
        // Only the last part of the name is used, so an answer cannot choose another folder.
        let zip = self.root.join(Path::new(field(&package, "name")).file_name().ok_or_else(missing)?);
        let tmp = self.root.join(format!("tmp-{major}-{}", now_ms()));
        let done = self.unpack(major, &package, &zip, &tmp, on_progress, signal).await;
        remove_tree(&zip).await?;
        remove_tree(&tmp).await?;
        done
    }
    async fn unpack(&self, major: u32, package: &Value, zip: &Path, tmp: &Path, on_progress: &OnProgress, signal: &CancellationToken) -> Result<PathBuf> {
        // Java is a program that this PC will run, so it is not even downloaded without its checksum.
        let sum = Some(field(package, "checksum")).filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())).map(|s| Checksum::new(Algorithm::Sha256, s)).ok_or_else(|| no_checksum(field(package, "link")))?;
        let o = Download { checksum: Some(sum), size: package.get("size").and_then(Value::as_u64), signal: Some(signal), on_progress: Some(on_progress), stage: "downloadingJava", note: Some(format!("Java {major}")) };
        self.http.download(field(package, "link"), zip, o).await?;
        unzip(zip, tmp, None, "extractingJava", on_progress, signal).await?;
        let top = dir_names(tmp).into_iter().find(|d| tmp.join(d).join("bin").join(EXE).exists()).ok_or_else(|| AppError::new("javaMissing").with("major", major))?;
        let dest = self.root.join(format!("java-{major}"));
        remove_tree(&dest).await?;
        move_dir(&tmp.join(top), &dest).await?;
        Ok(dest.join("bin").join(EXE))
    }
}
/// Names in a folder. A missing one has none.
fn dir_names(dir: &Path) -> Vec<String> { read_names(dir).unwrap_or_default().into_iter().map(|n| n.0).collect() }

/// Temurin has no Java 16 server runtime, and Minecraft 1.17 works on 17.
pub fn usable_java(major: u32) -> u32 { if major == 16 { 17 } else { major } }
