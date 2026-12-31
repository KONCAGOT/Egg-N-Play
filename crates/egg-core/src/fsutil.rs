//! Files, folders and zips. Functions that end up doing long disk work run outside the async threads.
use crate::{
    error::{AppError, At, Result},
    jsstr::{is_js_space, js_trim, json_parse, utf16_slice},
    types::{CancellationToken, OnProgress, Progress},
};
use serde_json::Value;
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write},
    path::{Component, Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use unicode_normalization::UnicodeNormalization;
use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

/// Says which paths to leave out. It gets the path from the root, always with `/`.
pub type Skip = Arc<dyn Fn(&str) -> bool + Send + Sync>;
/// New name for a zip entry, or None to leave it out.
pub type MapName = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// Runs disk work on a thread that may block.
pub async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(f).await.map_err(AppError::unexpected)?
}
fn stop_if(cancel: &CancellationToken) -> Result<()> { if cancel.is_cancelled() { Err(AppError::cancelled()) } else { Ok(()) } }
/// `path.basename`
pub fn base_name(p: &Path) -> String { p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default() }
pub fn exists(p: &Path) -> bool { p.exists() }
/// Adds text after the last name of a path: `/a/b` and `.x` give `/a/b.x`.
pub fn with_suffix(p: &Path, suffix: &str) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(suffix);
    s.into()
}
/// A path of a zip or of `walk` below a folder, with the separators of the system.
fn below(root: &Path, rel: &str) -> PathBuf { root.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR)) }
/// Windows drops a final dot or space from a name unless the path starts with `\\?\`, which is what Node always used.
fn literal(p: &Path) -> PathBuf {
    if cfg!(windows) {
        if let Ok(full) = std::path::absolute(p) {
            if let Some(Component::Prefix(x)) = full.components().next() {
                if matches!(x.kind(), std::path::Prefix::Disk(_)) {
                    let mut s = std::ffi::OsString::from(r"\\?\");
                    s.push(&full);
                    return s.into();
                }
            }
        }
    }
    p.to_path_buf()
}

// ---- Writing and moving ----

/// Writes to a temporary file, keeps the previous copy as .bak, then swaps it in.
pub async fn atomic_write(file: &Path, data: impl AsRef<[u8]>) -> Result<()> {
    let (file, data) = (file.to_path_buf(), data.as_ref().to_vec());
    blocking(move || atomic_write_now(&file, &data, true)).await
}
pub(crate) fn atomic_write_now(file: &Path, data: &[u8], keep_previous: bool) -> Result<()> {
    if let Some(parent) = file.parent() { fs::create_dir_all(parent).at(parent)?; }
    let tmp = with_suffix(file, &format!(".{:08x}.tmp", rand::random::<u32>()));
    let mut handle = File::create(&tmp).at(&tmp)?;
    handle.write_all(data).and_then(|()| handle.sync_all()).at(&tmp)?;
    drop(handle);
    if keep_previous && file.exists() { fs::copy(file, with_suffix(file, ".bak")).at(file)?; }
    move_dir_now(&tmp, file)
}
/// EPERM, EBUSY and EACCES in Node's words: antivirus tools often hold a new file for a moment.
fn is_busy(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::PermissionDenied || e.kind() == io::ErrorKind::ResourceBusy || (cfg!(windows) && matches!(e.raw_os_error(), Some(5 | 32 | 33)))
}
/// Renames a file or folder, and tries again for about two seconds while something holds it.
pub async fn move_dir(from: &Path, to: &Path) -> Result<()> {
    let (from, to) = (from.to_path_buf(), to.to_path_buf());
    blocking(move || move_dir_now(&from, &to)).await
}
pub(crate) fn move_dir_now(from: &Path, to: &Path) -> Result<()> { move_with(from, to, |a, b| fs::rename(a, b)) }
fn move_with(from: &Path, to: &Path, rename: impl Fn(&Path, &Path) -> io::Result<()>) -> Result<()> {
    let (a, b) = (literal(from), literal(to));
    for i in 0u64.. {
        match rename(&a, &b) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == io::ErrorKind::CrossesDevices => { clone_all(&a, &b).at(from)?; return remove_tree_now(from); }
            Err(e) if i >= 8 || !is_busy(&e) => return Err(AppError::io(e, from)),
            Err(_) => std::thread::sleep(Duration::from_millis(60 * (i + 1))),
        }
    }
    Ok(())
}
/// Copies everything, links included, because the original is deleted afterwards.
fn clone_all(from: &Path, to: &Path) -> io::Result<()> {
    let kind = fs::symlink_metadata(from)?.file_type();
    if kind.is_symlink() {
        let target = fs::read_link(from)?;
        #[cfg(windows)]
        return if from.is_dir() { std::os::windows::fs::symlink_dir(target, to) } else { std::os::windows::fs::symlink_file(target, to) };
        #[cfg(not(windows))]
        return std::os::unix::fs::symlink(target, to);
    }
    if !kind.is_dir() { return fs::copy(from, to).map(|_| ()); }
    fs::create_dir_all(to)?;
    for e in fs::read_dir(from)? { let e = e?; clone_all(&e.path(), &to.join(e.file_name()))?; }
    Ok(())
}
/// Deletes a file or a whole folder. A missing one is fine, and busy ones are tried again.
pub async fn remove_tree(p: &Path) -> Result<()> {
    let p = p.to_path_buf();
    blocking(move || remove_tree_now(&p)).await
}
pub(crate) fn remove_tree_now(p: &Path) -> Result<()> {
    let real = literal(p);
    for i in 1u64.. {
        let r = fs::symlink_metadata(&real).and_then(|m| if m.is_dir() { fs::remove_dir_all(&real) } else { fs::remove_file(&real).or_else(|e| if cfg!(windows) && m.is_symlink() { fs::remove_dir(&real) } else { Err(e) }) });
        match r {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound && fs::symlink_metadata(&real).is_err() => return Ok(()),
            Err(e) if i > 6 || !(is_busy(&e) || matches!(e.kind(), io::ErrorKind::DirectoryNotEmpty | io::ErrorKind::NotFound)) => return Err(AppError::io(e, p)),
            Err(_) => { if cfg!(windows) { clear_read_only(&real); } std::thread::sleep(Duration::from_millis(120 * i)); }
        }
    }
    Ok(())
}
#[allow(clippy::permissions_set_readonly_false)] // Only used on Windows, where it is one attribute.
fn clear_read_only(p: &Path) {
    let Ok(m) = fs::symlink_metadata(p) else { return };
    let mut access = m.permissions();
    if access.readonly() { access.set_readonly(false); let _ = fs::set_permissions(p, access); }
    if m.is_dir() { for e in fs::read_dir(p).into_iter().flatten().flatten() { clear_read_only(&e.path()); } }
}

/// The parsed file, or its .bak when it is missing or damaged. None when neither works.
pub async fn read_json(file: &Path) -> Option<Value> {
    let file = file.to_path_buf();
    blocking(move || Ok(read_json_now(&file))).await.ok().flatten()
}
fn read_json_now(file: &Path) -> Option<Value> {
    [file.to_path_buf(), with_suffix(file, ".bak")].iter().find_map(|f| json_parse(&String::from_utf8_lossy(&fs::read(f).ok()?))).filter(|v| !v.is_null())
}

// ---- Folders ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind { File, Dir, Other }
/// Names in a folder, in the order that Node gave them. Links count as `Other`.
pub fn read_names(dir: &Path) -> io::Result<Vec<(String, Kind)>> {
    let mut out = Vec::new();
    for e in fs::read_dir(literal(dir))? {
        let e = e?;
        let kind = e.file_type().map_or(Kind::Other, |t| if t.is_symlink() { Kind::Other } else if t.is_dir() { Kind::Dir } else if t.is_file() { Kind::File } else { Kind::Other });
        out.push((e.file_name().to_string_lossy().into_owned(), kind));
    }
    // Windows already lists by name.
    if !cfg!(windows) { out.sort_by(|a, b| a.0.cmp(&b.0)); }
    Ok(out)
}
#[derive(Debug, Clone, PartialEq)]
pub struct WalkEntry { pub rel: String, pub abs: PathBuf, pub size: u64, pub dir: bool }
/// Everything below a folder, each folder before its contents. Links and what cannot be read are left out. Blocks.
pub fn walk(root: &Path, skip: Option<&Skip>) -> Vec<WalkEntry> {
    fn into(dir: &Path, rel: &str, skip: Option<&Skip>, out: &mut Vec<WalkEntry>) {
        for (name, kind) in read_names(dir).unwrap_or_default() {
            let abs = dir.join(&name);
            let rel = if rel.is_empty() { name } else { format!("{rel}/{name}") };
            if kind == Kind::Other || skip.is_some_and(|s| s(&rel)) { continue; }
            if kind == Kind::Dir {
                out.push(WalkEntry { rel: rel.clone(), abs: abs.clone(), size: 0, dir: true });
                into(&abs, &rel, skip, out);
            } else if let Ok(m) = fs::metadata(&abs) { out.push(WalkEntry { rel, abs, size: m.len(), dir: false }); }
        }
    }
    let mut out = Vec::new();
    into(&literal(root), "", skip, &mut out);
    out
}
/// Bytes in a folder. Blocks.
pub fn folder_size(root: &Path) -> u64 { walk(root, None).iter().map(|e| e.size).sum() }

pub async fn copy_tree(from: &Path, to: &Path, skip: Option<Skip>, stage: &str, on_progress: &OnProgress, cancel: &CancellationToken) -> Result<()> {
    let (from, to, stage, on_progress, cancel) = (from.to_path_buf(), to.to_path_buf(), stage.to_owned(), on_progress.clone(), cancel.clone());
    blocking(move || {
        let list = walk(&from, skip.as_ref());
        let total = list.iter().map(|e| e.size).sum();
        fs::create_dir_all(&to).at(&to)?;
        let root = literal(&to);
        let mut done = 0;
        for e in &list {
            stop_if(&cancel)?;
            let dest = below(&root, &e.rel);
            if e.dir { fs::create_dir_all(&dest).at(below(&to, &e.rel))?; } else {
                if let Some(p) = dest.parent() { fs::create_dir_all(p).at(p)?; }
                fs::copy(&e.abs, &dest).at(below(&from, &e.rel))?;
            }
            done += e.size;
            on_progress(Progress { done: Some(done), total: Some(total), ..Progress::stage(&stage) });
        }
        Ok(())
    }).await
}
/// First free name of `base`, `base 2`, `base 3`...
pub fn unique_dir(parent: &Path, base: &str) -> PathBuf {
    let first = parent.join(base);
    if !first.exists() { return first; }
    (2u32..).map(|i| parent.join(format!("{base} {i}"))).find(|d| !d.exists()).unwrap_or(first)
}
/// Free bytes for this user on the disk that holds a folder. None when it cannot be known.
#[cfg(windows)]
pub fn free_space(dir: &Path) -> Option<u64> {
    let mut free = 0;
    // SAFETY: the path is a null-terminated copy and `free` lives until the call returns.
    unsafe { windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(&windows::core::HSTRING::from(dir), Some(&mut free), None, None) }.ok().map(|()| free)
}
/// Free bytes for this user on the disk that holds a folder. None when it cannot be known.
#[cfg(not(windows))]
pub fn free_space(dir: &Path) -> Option<u64> {
    let full = std::path::absolute(dir).ok()?;
    let disks = sysinfo::Disks::new_with_refreshed_list().ok()?;
    disks.iter().filter(|d| full.starts_with(d.mount_point())).max_by_key(|d| d.mount_point().components().count()).map(sysinfo::Disk::available_space)
}

// ---- Names ----

pub fn safe_name(name: &str) -> String {
    let clean: String = name.nfc().map(|c| if c < ' ' || "<>:\"/\\|?*".contains(c) { ' ' } else { c }).collect();
    let words: Vec<&str> = clean.split(is_js_space).filter(|w| !w.is_empty()).collect();
    let cut = utf16_slice(words.join(" ").trim_end_matches(['.', ' ']), 0, 48);
    let cut = js_trim(&cut);
    if cut.is_empty() || is_reserved(cut) { js_trim(&format!("servidor {cut}")).to_owned() } else { cut.to_owned() }
}
/// con, prn, aux, nul, com0-9 and lpt0-9, in any case.
fn is_reserved(s: &str) -> bool {
    let s = s.to_ascii_lowercase();
    matches!(s.as_str(), "con" | "prn" | "aux" | "nul") || s.strip_prefix("com").or_else(|| s.strip_prefix("lpt")).is_some_and(|d| d.len() == 1 && d.bytes().all(|b| b.is_ascii_digit()))
}
/// Windows opens a device, not a file, for these names, also with an extension or final spaces.
fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim_end_matches(' ');
    let plain = stem.replace('¹', "1").replace('²', "2").replace('³', "3");
    is_reserved(&plain) || ["conin$", "conout$"].contains(&stem.to_ascii_lowercase().as_str())
}
/// `path.resolve(base, rel)` without looking at the disk.
fn resolve(base: &Path, rel: &str) -> Result<PathBuf> {
    let joined = std::path::absolute(base).at(base)?.join(rel);
    let mut out = PathBuf::new();
    for c in std::path::absolute(&joined).unwrap_or(joined).components() {
        match c { Component::ParentDir => { out.pop(); } Component::CurDir => {} c => out.push(c) }
    }
    Ok(out)
}
/// Resolves a relative path and refuses anything outside the base folder.
pub fn inside(base: &Path, rel: &str) -> Result<PathBuf> {
    let p = resolve(base, rel)?;
    if p.starts_with(resolve(base, "")?) { Ok(p) } else { Err(AppError::unexpected("path outside folder")) }
}

// ---- Zips ----

/// Reads and writes whole buffers and tells apart which side failed.
fn pump(mut from: impl Read, src: &Path, mut to: impl Write, dest: &Path) -> Result<()> {
    let mut buf = vec![0; 128 * 1024];
    loop {
        let n = match from.read(&mut buf) { Ok(0) => return Ok(()), Ok(n) => n, Err(e) if e.kind() == io::ErrorKind::Interrupted => continue, Err(e) => return Err(AppError::io(e, src)) };
        to.write_all(buf.get(..n).unwrap_or(&buf)).at(dest)?;
    }
}
fn is_packed(rel: &str) -> bool {
    let low = rel.to_ascii_lowercase();
    [".jar", ".zip", ".gz", ".mca", ".png"].iter().any(|x| low.ends_with(x))
}
/// Zips a folder. The result appears only when it is complete, and its size is returned.
pub async fn zip_dir(root: &Path, zip_path: &Path, skip: Option<Skip>, on_progress: &OnProgress, cancel: &CancellationToken) -> Result<u64> {
    let (root, zip_path, on_progress, cancel) = (root.to_path_buf(), zip_path.to_path_buf(), on_progress.clone(), cancel.clone());
    blocking(move || {
        let list = walk(&root, skip.as_ref());
        if let Some(p) = zip_path.parent() { fs::create_dir_all(p).at(p)?; }
        let tmp = with_suffix(&zip_path, ".parcial");
        if let Err(e) = write_zip(&root, &tmp, &list, &on_progress, &cancel) {
            remove_tree_now(&tmp)?;
            return Err(e);
        }
        move_dir_now(&tmp, &zip_path)?;
        Ok(fs::metadata(&zip_path).at(&zip_path)?.len())
    }).await
}
/// Makes a small jar with these texts, or adds them to one that is already there.
pub async fn write_jar(path: &Path, add: bool, texts: Vec<(String, String)>) -> Result<()> {
    let path = path.to_owned();
    blocking(move || {
        let broken = |e: zip::result::ZipError| match e { zip::result::ZipError::Io(e) => AppError::io(e, &path), e => AppError::unexpected(e) };
        let file = fs::OpenOptions::new().read(true).write(true).create(!add).truncate(!add).open(&path).at(&path)?;
        let mut out = if add { ZipWriter::new_append(file).map_err(broken)? } else { ZipWriter::new(file) };
        for (name, text) in texts {
            out.start_file(name, SimpleFileOptions::default().compression_method(CompressionMethod::Deflated)).map_err(broken)?;
            out.write_all(text.as_bytes()).at(&path)?;
        }
        out.finish().map_err(broken).map(drop)
    }).await
}
fn write_zip(root: &Path, tmp: &Path, list: &[WalkEntry], on_progress: &OnProgress, cancel: &CancellationToken) -> Result<()> {
    let broken = |e: zip::result::ZipError| match e { zip::result::ZipError::Io(e) => AppError::io(e, tmp), e => AppError::unexpected(e) };
    let total = list.iter().map(|e| e.size).sum();
    let mut out = ZipWriter::new(BufWriter::with_capacity(256 * 1024, File::create(tmp).at(tmp)?));
    let mut done = 0;
    for e in list {
        stop_if(cancel)?;
        let [y, mo, d, h, mi, s] = crate::jsstr::local_parts(crate::jsstr::now_ms()).map(|n| u16::try_from(n).unwrap_or(0));
        let time = zip::DateTime::from_date_and_time(y, mo as u8, d as u8, h as u8, mi as u8, s as u8).unwrap_or_default();
        // A file that is already near the 4 GB limit gets the fields for large sizes from the start.
        let options = SimpleFileOptions::default().last_modified_time(time).large_file(e.size >= 3 << 30);
        if e.dir { out.add_directory(e.rel.as_str(), options.unix_permissions(0o775)).map_err(broken)?; continue; }
        let options = options.unix_permissions(0o664);
        let options = if is_packed(&e.rel) { options.compression_method(CompressionMethod::Stored) } else { options.compression_method(CompressionMethod::Deflated).compression_level(Some(6)) };
        let src = below(root, &e.rel);
        let file = File::open(&e.abs).at(&src)?;
        out.start_file(e.rel.as_str(), options).map_err(broken)?;
        pump(file, &src, &mut out, tmp)?;
        done += e.size;
        on_progress(Progress { done: Some(done), total: Some(total), ..Progress::stage("zipping") });
    }
    // The last bytes may still be waiting in memory, and a full disk shows up here.
    out.finish().map_err(broken)?.into_inner().map_err(io::IntoInnerError::into_error).at(tmp).map(drop)
}

const CP437: &str = "\0☺☻♥♦♣♠•◘○◙♂♀♪♫☼►◄↕‼¶§▬↨↑↓→←∟↔▲▼ !\"#$%&'()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefghijklmnopqrstuvwxyz{|}~⌂ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■\u{A0}";
fn le(b: &[u8], at: usize, len: usize) -> u64 { b.get(at..at + len).map_or(0, |s| s.iter().rev().fold(0, |n, &x| n << 8 | u64::from(x))) }
fn bad(m: impl Into<String>) -> io::Error { io::Error::new(io::ErrorKind::InvalidData, m.into()) }
fn read_exactly(r: &mut impl Read, len: usize) -> io::Result<Vec<u8>> {
    let mut b = vec![0; len];
    r.read_exact(&mut b).map_err(|e| if e.kind() == io::ErrorKind::UnexpectedEof { bad("unexpected EOF") } else { e })?;
    Ok(b)
}

/// Reads zips with the same rules as the library of the first version (yauzl), so that the same files are accepted and refused.
/// The `zip` crate is not used for this: it checks CRC-32, joins entries with the same name and falls back to other directories.
struct ZipReader { directory: BufReader<File>, data: File, len: u64, count: u64, read: u64 }
struct ZipEntry { name: String, method: u64, encrypted: bool, packed: u64, size: u64, header: u64 }
impl ZipReader {
    fn open(file: &Path) -> Result<Self> { Self::try_open(file).map_err(|e| AppError::new("badZip").with("file", base_name(file)).detail(e)) }
    fn try_open(file: &Path) -> io::Result<Self> {
        let path = literal(file);
        let mut data = File::open(&path)?;
        let len = data.metadata()?.len();
        let tail_len = len.min(20 + 22 + 0xffff);
        data.seek(SeekFrom::Start(len - tail_len))?;
        let tail = read_exactly(&mut data, tail_len as usize)?;
        let end = (0..=tail.len().saturating_sub(22)).rev().find(|&i| tail.len() >= 22 && le(&tail, i, 4) == 0x0605_4b50);
        let end = end.ok_or_else(|| bad("End of central directory record signature not found. Either not a zip file, or file is truncated."))?;
        let (comment, expected) = (le(&tail, end + 20, 2), (tail.len() - end - 22) as u64);
        if comment != expected { return Err(bad(format!("Invalid comment length. Expected: {expected}. Found: {comment}."))); }
        let (mut disk, mut count, mut start) = (le(&tail, end + 4, 2), le(&tail, end + 10, 2), le(&tail, end + 16, 4));
        if let Some(locator) = end.checked_sub(20).filter(|&l| le(&tail, l, 4) == 0x0706_4b50) {
            data.seek(SeekFrom::Start(le(&tail, locator + 8, 8))).map_err(|_| bad("unexpected EOF"))?;
            let big = read_exactly(&mut data, 56)?;
            if le(&big, 0, 4) != 0x0606_4b50 { return Err(bad("invalid zip64 end of central directory record signature")); }
            (disk, count, start) = (le(&big, 16, 4), le(&big, 32, 8), le(&big, 48, 8));
        }
        if disk != 0 { return Err(bad(format!("multi-disk zip files are not supported: found disk number: {disk}"))); }
        let mut directory = BufReader::new(File::open(&path)?);
        // A start past the end fails at the first entry, or never if there are none.
        directory.seek(SeekFrom::Start(start.min(len)))?;
        Ok(Self { directory, data, len, count, read: 0 })
    }
    fn next(&mut self) -> io::Result<Option<ZipEntry>> {
        if self.read == self.count { return Ok(None); }
        let h = read_exactly(&mut self.directory, 46)?;
        if le(&h, 0, 4) != 0x0201_4b50 { return Err(bad(format!("invalid central directory file header signature: 0x{:x}", le(&h, 0, 4)))); }
        let flags = le(&h, 8, 2);
        if flags & 0x40 != 0 { return Err(bad("strong encryption is not supported")); }
        let (name_len, extra_len, comment_len) = (le(&h, 28, 2) as usize, le(&h, 30, 2) as usize, le(&h, 32, 2) as usize);
        let rest = read_exactly(&mut self.directory, name_len + extra_len + comment_len)?;
        let (raw, rest) = rest.split_at(name_len);
        let extras = extra_fields(rest.get(..extra_len).unwrap_or_default())?;
        let name = entry_name(flags, raw, &extras);
        if name.starts_with('/') || matches!(name.as_bytes(), [a, b':', ..] if a.is_ascii_alphabetic()) { return Err(bad(format!("absolute path: {name}"))); }
        if name.split('/').any(|p| p == "..") { return Err(bad(format!("invalid relative path: {name}"))); }
        self.read += 1;
        let (mut packed, mut size, mut header) = (le(&h, 20, 4), le(&h, 24, 4), le(&h, 42, 4));
        if let Some((_, big)) = extras.iter().find(|(id, _)| *id == 1) {
            let mut at = 0;
            for (field, what) in [(&mut size, "uncompressed size"), (&mut packed, "compressed size"), (&mut header, "relative header offset")] {
                if *field != 0xffff_ffff { continue; }
                if at + 8 > big.len() { return Err(bad(format!("zip64 extended information extra field does not include {what}"))); }
                *field = le(big, at, 8);
                at += 8;
            }
        }
        let (method, encrypted) = (le(&h, 10, 2), flags & 1 != 0);
        if method == 0 && packed != size.saturating_add(if encrypted { 12 } else { 0 }) { return Err(bad(format!("compressed/uncompressed size mismatch for stored file: {packed} != {size}"))); }
        Ok(Some(ZipEntry { name, method, encrypted, packed, size, header }))
    }
    /// Sends the contents of an entry to `out`. The size must be the declared one; the CRC is not checked, as always.
    fn extract(&mut self, e: &ZipEntry, mut out: impl FnMut(&[u8]) -> Result<()>) -> Result<()> {
        if e.encrypted { return Err(AppError::unexpected("entry is encrypted, and options.decodeFileData !== false")); }
        if e.method != 0 && e.method != 8 { return Err(AppError::unexpected(format!("unsupported compression method: {}", e.method))); }
        let start = self.data_start(e).map_err(AppError::unexpected)?;
        self.data.seek(SeekFrom::Start(start)).map_err(AppError::unexpected)?;
        let mut src = Read::by_ref(&mut self.data).take(e.packed);
        let (mut input, mut output) = (vec![0; 64 * 1024], vec![0; 128 * 1024]);
        let mut left = e.size;
        let mut inflate = (e.method == 8).then(|| flate2::Decompress::new(false));
        let mut ended = false;
        while !ended {
            let n = src.read(&mut input).map_err(AppError::unexpected)?;
            let mut chunk = input.get(..n).unwrap_or_default();
            let Some(z) = inflate.as_mut() else {
                if n == 0 { ended = true; } else { left = left.checked_sub(n as u64).ok_or_else(|| AppError::unexpected("unexpected EOF"))?; out(chunk)?; }
                continue;
            };
            loop {
                let (i, o) = (z.total_in(), z.total_out());
                let flush = if n == 0 { flate2::FlushDecompress::Finish } else { flate2::FlushDecompress::None };
                let status = z.decompress(chunk, &mut output, flush).map_err(|e| AppError::unexpected(e.to_string()))?;
                let (used, made) = ((z.total_in() - i) as usize, (z.total_out() - o) as usize);
                chunk = chunk.get(used..).unwrap_or_default();
                left = left.checked_sub(made as u64).ok_or_else(|| AppError::unexpected(format!("too many bytes in the stream. expected {}. got at least {}", e.size, z.total_out())))?;
                if made > 0 { out(output.get(..made).unwrap_or_default())?; }
                if status == flate2::Status::StreamEnd { ended = true; break; }
                if n == 0 && made == 0 { return Err(AppError::unexpected("unexpected end of file")); }
                if n > 0 && chunk.is_empty() && made < output.len() { break; }
            }
        }
        if left > 0 { return Err(AppError::unexpected(format!("not enough bytes in the stream. expected {}. got only {}", e.size, e.size - left))); }
        Ok(())
    }
    fn data_start(&mut self, e: &ZipEntry) -> io::Result<u64> {
        if e.header > self.len { return Err(bad("unexpected EOF")); }
        self.data.seek(SeekFrom::Start(e.header))?;
        let h = read_exactly(&mut self.data, 30)?;
        if le(&h, 0, 4) != 0x0403_4b50 { return Err(bad(format!("invalid local file header signature: 0x{:x}", le(&h, 0, 4)))); }
        let start = e.header + 30 + le(&h, 26, 2) + le(&h, 28, 2);
        if start.checked_add(e.packed).is_none_or(|end| end > self.len) { return Err(bad(format!("file data overflows file bounds: {start} + {} > {}", e.packed, self.len))); }
        Ok(start)
    }
}
fn extra_fields(b: &[u8]) -> io::Result<Vec<(u64, &[u8])>> {
    let (mut out, mut i) = (Vec::new(), 0);
    while i + 3 < b.len() {
        let end = i + 4 + le(b, i + 2, 2) as usize;
        out.push((le(b, i, 2), b.get(i + 4..end).ok_or_else(|| bad("extra field length exceeds extra field buffer size"))?));
        i = end;
    }
    Ok(out)
}
fn entry_name(flags: u64, raw: &[u8], extras: &[(u64, &[u8])]) -> String {
    let unicode = extras.iter().find(|(id, d)| *id == 0x7075 && d.len() >= 6 && le(d, 0, 1) == 1 && { let mut c = flate2::Crc::new(); c.update(raw); u64::from(c.sum()) == le(d, 1, 4) });
    let name = match unicode {
        Some((_, d)) => String::from_utf8_lossy(d.get(5..).unwrap_or_default()).into_owned(),
        None if flags & 0x800 != 0 => String::from_utf8_lossy(raw).into_owned(),
        None if raw.iter().all(|b| (0x20..0x7f).contains(b)) => String::from_utf8_lossy(raw).into_owned(),
        None => { let table: Vec<char> = CP437.chars().collect(); raw.iter().filter_map(|&b| table.get(usize::from(b))).collect() }
    };
    name.replace('\\', "/")
}

/// Where an entry goes. The names are cleaned again here because `map` can uncover an absolute one.
fn target_of(root: &Path, name: &str) -> Option<PathBuf> {
    let mut out = root.to_path_buf();
    if name.starts_with(['/', '\\']) { return None; }
    for part in name.split(['/', '\\']) {
        if part.is_empty() || part == "." { continue; }
        // `a:b` is a hidden stream of the file `a` on Windows, and `C:` a drive. Names of only dots and spaces can climb.
        if part.contains(':') || part.trim_end_matches(['.', ' ']).is_empty() || is_device(part) { return None; }
        out.push(part);
    }
    Some(out)
}
/// Extracts a zip. Absolute paths and ".." make the whole zip fail, and links are written as plain files.
pub async fn unzip(file: &Path, dest: &Path, map: Option<MapName>, stage: &str, on_progress: &OnProgress, cancel: &CancellationToken) -> Result<()> {
    let (file, dest, stage, on_progress, cancel) = (file.to_path_buf(), dest.to_path_buf(), stage.to_owned(), on_progress.clone(), cancel.clone());
    blocking(move || unzip_now(&file, &dest, map.as_ref(), &stage, &on_progress, &cancel)).await
}
pub(crate) fn unzip_now(file: &Path, dest: &Path, map: Option<&MapName>, stage: &str, on_progress: &OnProgress, cancel: &CancellationToken) -> Result<()> {
    let mut zip = ZipReader::open(file)?;
    fs::create_dir_all(dest).at(dest)?;
    let root = literal(&std::path::absolute(dest).at(dest)?);
    while let Some(entry) = zip.next().map_err(AppError::unexpected)? {
        stop_if(cancel)?;
        on_progress(Progress { done: Some(zip.read), total: Some(zip.count), ..Progress::stage(stage) });
        let Some(name) = map.map_or_else(|| Some(entry.name.clone()), |m| m(&entry.name)).filter(|n| !n.is_empty()) else { continue };
        let target = target_of(&root, &name).ok_or_else(|| AppError::new("badZip").with("file", base_name(file)).detail(&name))?;
        let shown = below(dest, &name);
        if entry.name.ends_with('/') { fs::create_dir_all(&target).at(&shown)?; continue; }
        if let Some(p) = target.parent() { fs::create_dir_all(p).at(&shown)?; }
        let mut out: Option<File> = None;
        zip.extract(&entry, |bytes| {
            let f = match &mut out { Some(f) => f, None => out.insert(File::create(&target).at(&shown)?) };
            f.write_all(bytes).at(&shown)
        })?;
        if out.is_none() { File::create(&target).at(&shown)?; }
    }
    Ok(())
}
/// Names of all entries, in order.
pub async fn list_zip(file: &Path) -> Result<Vec<String>> {
    let file = file.to_path_buf();
    blocking(move || list_zip_now(&file)).await
}
pub(crate) fn list_zip_now(file: &Path) -> Result<Vec<String>> {
    let mut zip = ZipReader::open(file)?;
    let mut names = Vec::new();
    while let Some(e) = zip.next().map_err(AppError::unexpected)? { names.push(e.name); }
    Ok(names)
}
/// Reads a few small text files from a zip or jar without extracting it. Those over 2,000,000 bytes are left out.
pub async fn read_zip_texts(file: &Path, wanted: impl Fn(&str) -> bool + Send + 'static) -> Result<HashMap<String, String>> {
    let file = file.to_path_buf();
    blocking(move || {
        let mut zip = ZipReader::open(&file)?;
        let mut out = HashMap::new();
        while let Some(e) = zip.next().map_err(AppError::unexpected)? {
            if !wanted(&e.name) || e.size > 2_000_000 { continue; }
            let mut text = Vec::new();
            zip.extract(&e, |b| { text.extend_from_slice(b); Ok(()) })?;
            out.insert(e.name, String::from_utf8_lossy(&text).into_owned());
        }
        Ok(out)
    }).await
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::cell::Cell;
    #[test]
    fn rename_waits_for_the_antivirus() {
        let d = tempfile::tempdir().unwrap();
        let (a, b, tries) = (d.path().join("a"), d.path().join("b"), Cell::new(0));
        fs::write(&a, "1").unwrap();
        let fails = |n: u32, kind| { let tries = &tries; tries.set(0); move |x: &Path, y: &Path| { tries.set(tries.get() + 1); if tries.get() <= n { Err(io::Error::from(kind)) } else { fs::rename(x, y) } } };
        assert!(move_with(&a, &b, fails(1, io::ErrorKind::NotFound)).unwrap_err().is("unexpected"));
        assert_eq!(tries.get(), 1);
        let e = move_with(&a, &b, fails(9, io::ErrorKind::PermissionDenied)).unwrap_err();
        assert_eq!((e.code.as_str(), e.params["path"].as_str(), tries.get()), ("fileBusy", a.to_str(), 9));
        move_with(&a, &b, fails(8, io::ErrorKind::ResourceBusy)).unwrap();
        assert!(b.exists() && !a.exists());
    }
    #[test]
    fn rename_to_another_disk_copies() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("a"), d.path().join("b"));
        fs::create_dir_all(a.join("x/y")).unwrap();
        fs::write(a.join("x/z"), "1").unwrap();
        move_with(&a, &b, |_, _| Err(io::ErrorKind::CrossesDevices.into())).unwrap();
        assert!(b.join("x/y").is_dir() && fs::read(b.join("x/z")).unwrap() == b"1" && !a.exists());
    }
}
