//! Windows itself: icons, dialogs, notices, shutdown, sounds. On other systems only what the tests need.
#[cfg(windows)]
pub use imp::*;
#[cfg(not(windows))]
pub use other::*;

/// Frames of a one-row sheet as RGBA.
pub struct Sheet { pub size: u32, pub frames: Vec<Vec<u8>> }
impl Sheet {
    pub fn cut(rgba: &[u8], width: u32, size: u32) -> Self {
        let (w, s) = (width as usize, size as usize);
        Self { size, frames: (0..w / s).map(|f| (0..s).flat_map(|y| { let a = (y * w + f * s) * 4; rgba.get(a..a + s * 4).unwrap_or(&[]).to_vec() }).collect()).collect() }
    }
}

#[cfg(windows)]
mod imp {
    use super::Sheet;
    use std::{ffi::c_void, sync::OnceLock};
    use windows::{core::{w, BOOL, HSTRING, PCWSTR, PWSTR}, Data::Xml::Dom::XmlDocument, Foundation::TypedEventHandler, Win32::{Foundation::*, Globalization::*, Graphics::Gdi::*, Media::Audio::*, System::{Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE}, LibraryLoader::GetModuleHandleW, Shutdown::*}, UI::{Controls::*, HiDpi::*, Shell::*, WindowsAndMessaging::*}}, UI::Notifications::{ToastNotification, ToastNotificationManager}};

    pub const AUMID: PCWSTR = w!("app.eggnplay.desktop");
    fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }

    pub fn init() {
        // SAFETY: a constant string; called once before any window exists.
        unsafe { let _ = SetCurrentProcessExplicitAppUserModelID(AUMID); }
    }
    /// Gives each shortcut the id of the running app, so that Windows shows them as one. The installer asks for it.
    pub fn name_shortcuts(files: &[String]) -> windows::core::Result<()> {
        use windows::{core::Interface, Win32::{Storage::EnhancedStorage::PKEY_AppUserModel_ID, System::Com::{CoCreateInstance, IPersistFile, StructuredStorage::PROPVARIANT, CLSCTX_INPROC_SERVER, STGM_READWRITE}, System::Variant::VT_LPWSTR, UI::Shell::PropertiesSystem::IPropertyStore}};
        // SAFETY: plain COM calls on objects that live in this function; every string ends in zero.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            for f in files.iter().filter(|f| f.to_lowercase().ends_with(".lnk")) {
                let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?; let file: IPersistFile = link.cast()?; let name = wide(f); file.Load(PCWSTR(name.as_ptr()), STGM_READWRITE)?;
                let store: IPropertyStore = link.cast()?; let mut id = PROPVARIANT::default();
                { let v = &mut *id.Anonymous.Anonymous; v.vt = VT_LPWSTR; v.Anonymous.pwszVal = SHStrDupW(AUMID)?; } // Freed with `id`.
                store.SetValue(&PKEY_AppUserModel_ID, &id)?; store.Commit()?; file.Save(PCWSTR(name.as_ptr()), true)?;
            }
        }
        Ok(())
    }
    /// The person's languages in order. The language of Windows itself is only the second choice.
    pub fn languages() -> Vec<String> {
        if let Ok(l) = windows::System::UserProfile::GlobalizationPreferences::Languages() { let l: Vec<String> = l.into_iter().map(|x| x.to_string_lossy()).collect(); if !l.is_empty() { return l; } }
        let (mut n, mut len) = (0u32, 0u32);
        // SAFETY: first call asks for the size, second fills a buffer of that size.
        unsafe {
            if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut n, None, &mut len).is_err() { return vec![]; }
            let mut buf = vec![0u16; len as usize];
            if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut n, Some(PWSTR(buf.as_mut_ptr())), &mut len).is_err() { return vec![]; }
            buf.split(|c| *c == 0).filter(|s| !s.is_empty()).map(String::from_utf16_lossy).collect()
        }
    }
    pub fn reduced_motion() -> bool {
        let mut on = BOOL(1);
        // SAFETY: the pointer is to a BOOL, as this action requires.
        unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(std::ptr::from_mut(&mut on).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)).is_ok() && !on.as_bool() }
    }
    /// Opens a folder in Explorer, or one of the two fixed addresses in the browser.
    pub fn open(target: &str) -> bool {
        let t = wide(target);
        // SAFETY: strings end in zero and live during the call.
        unsafe {
            let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok(); let ok = ShellExecuteW(None, w!("open"), PCWSTR(t.as_ptr()), None, None, SW_SHOWNORMAL).0 as isize > 32;
            if com { CoUninitialize(); } ok
        }
    }
    pub fn play_wav(wav: &[u8]) {
        // SAFETY: synchronous, so the buffer outlives the sound.
        unsafe { let _ = PlaySoundW(PCWSTR(wav.as_ptr().cast()), None, SND_MEMORY | SND_SYNC | SND_NODEFAULT); }
    }
    pub fn tray_size() -> u32 {
        // SAFETY: no pointers.
        unsafe { u32::try_from(GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem())).unwrap_or(16) }
    }

    /// Buttons in order, with the one that Enter and Escape choose. Returns the index of the button.
    pub struct Ask<'a> { pub owner: isize, pub warning: bool, pub title: &'a str, pub message: &'a str, pub detail: &'a str, pub buttons: &'a [&'a str], pub default: usize, pub cancel: usize }
    pub fn ask(a: &Ask) -> usize {
        let (t, m, d, b) = (wide(a.title), wide(a.message), wide(a.detail), a.buttons.iter().map(|x| wide(x)).collect::<Vec<_>>());
        let buttons: Vec<_> = b.iter().zip(100..).map(|(x, id)| TASKDIALOG_BUTTON { nButtonID: id, pszButtonText: PCWSTR(x.as_ptr()) }).collect();
        let mut cfg = TASKDIALOGCONFIG { cbSize: size_of::<TASKDIALOGCONFIG>() as u32, hwndParent: HWND(a.owner as *mut c_void), dwFlags: TDF_ALLOW_DIALOG_CANCELLATION | TDF_POSITION_RELATIVE_TO_WINDOW | TDF_SIZE_TO_CONTENT, pszWindowTitle: PCWSTR(t.as_ptr()), pszMainInstruction: PCWSTR(m.as_ptr()), pszContent: PCWSTR(d.as_ptr()), cButtons: buttons.len() as u32, pButtons: buttons.as_ptr(), nDefaultButton: 100 + a.default as i32, ..Default::default() };
        cfg.Anonymous1.pszMainIcon = if a.warning { TD_WARNING_ICON } else { TD_INFORMATION_ICON };
        let mut hit = 0;
        // SAFETY: every string and the button list live until the dialog closes.
        unsafe { if TaskDialogIndirect(&cfg, Some(&mut hit), None, None).is_err() { return a.cancel; } }
        usize::try_from(hit - 100).ok().filter(|i| *i < b.len()).unwrap_or(a.cancel)
    }

    /// Silent notice. `click` runs when the person presses it.
    pub fn notify(title: &str, body: &str, click: impl Fn() + Send + 'static) {
        let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
        let show = || -> windows::core::Result<()> {
            let doc = XmlDocument::new()?;
            doc.LoadXml(&HSTRING::from(format!("<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual><audio silent=\"true\"/></toast>", esc(title), esc(body))))?;
            let toast = ToastNotification::CreateToastNotification(&doc)?;
            toast.Activated(&TypedEventHandler::new(move |_, _| { click(); Ok(()) }))?;
            // SAFETY: AUMID is a constant that ends in zero.
            ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(unsafe { AUMID.to_string()? }))?.Show(&toast)
        };
        let _ = show();
    }

    /// Icons for the taskbar button, made once. The animation reuses them, so no handles pile up.
    pub struct WindowIcons(Vec<HICON>);
    // SAFETY: icon handles may be used from any thread and are never changed.
    unsafe impl Send for WindowIcons {}
    unsafe impl Sync for WindowIcons {}
    impl WindowIcons {
        pub fn new(sheet: &Sheet) -> Self { Self(sheet.frames.iter().filter_map(|f| icon(f, sheet.size as i32)).collect()) }
        pub fn show(&self, hwnd: isize, i: usize) {
            let Some(h) = self.0.get(i) else { return };
            // SAFETY: a message with a valid icon. A window that is gone makes it fail without harm.
            unsafe { for kind in [ICON_SMALL, ICON_BIG] { let _ = PostMessageW(Some(HWND(hwnd as *mut c_void)), WM_SETICON, WPARAM(kind as usize), LPARAM(h.0 as isize)); } }
        }
    }
    impl Drop for WindowIcons { fn drop(&mut self) { for h in &self.0 { /* SAFETY: made by us, destroyed once. */ unsafe { let _ = DestroyIcon(*h); } } } }
    fn header(w: i32, h: i32) -> BITMAPINFO { BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() } }
    fn icon(rgba: &[u8], n: i32) -> Option<HICON> {
        if rgba.len() != (n * n * 4) as usize { return None; }
        // SAFETY: the section holds n*n pixels, which is exactly what is written; both bitmaps are freed after the icon copies them.
        unsafe {
            let mut bits: *mut c_void = std::ptr::null_mut(); let color = CreateDIBSection(None, &header(n, n), DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
            let out = std::slice::from_raw_parts_mut(bits.cast::<u8>(), rgba.len()); for (o, p) in out.chunks_exact_mut(4).zip(rgba.chunks_exact(4)) { o.copy_from_slice(&[p[2], p[1], p[0], p[3]]); }
            let mask = CreateBitmap(n, n, 1, 1, None); let i = CreateIconIndirect(&ICONINFO { fIcon: TRUE, hbmMask: mask, hbmColor: color, ..Default::default() }).ok(); let _ = DeleteObject(color.into()); let _ = DeleteObject(mask.into()); i
        }
    }

    // ---- A window of our own, always alive: Windows tells it when the PC is shutting down, and it shows the start animation. ----
    pub struct Guard { pub running: Box<dyn Fn() -> bool + Send + Sync>, pub reason: Box<dyn Fn() -> String + Send + Sync>, pub save: Box<dyn Fn() + Send + Sync> }
    static GUARD: OnceLock<Guard> = OnceLock::new();
    extern "system" fn guard_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if msg == WM_QUERYENDSESSION && GUARD.get().is_some_and(|g| (g.running)()) {
            let g = GUARD.get(); let text = wide(&g.map(|g| (g.reason)()).unwrap_or_default());
            // SAFETY: our own window, and a string that Windows copies.
            unsafe { let _ = ShutdownBlockReasonCreate(h, PCWSTR(text.as_ptr())); }
            if let Some(g) = g { (g.save)(); }
            return LRESULT(0);
        }
        // SAFETY: default handling of a message for our window.
        unsafe { DefWindowProcW(h, msg, wp, lp) }
    }
    pub fn guard_shutdown(g: Guard) {
        if GUARD.set(g).is_err() { return; }
        std::thread::spawn(|| {
            // SAFETY: class, window and loop belong to this thread. The class name and procedure are static.
            unsafe {
                let Ok(inst) = GetModuleHandleW(None) else { return }; let class = WNDCLASSW { lpfnWndProc: Some(guard_proc), hInstance: inst.into(), lpszClassName: w!("EggGuard"), ..Default::default() }; RegisterClassW(&class);
                // A message-only window would not hear about the shutdown, so this one is normal and never shown.
                if CreateWindowExW(WS_EX_TOOLWINDOW, class.lpszClassName, w!("Egg-N-Play"), WS_POPUP, 0, 0, 0, 0, None, None, Some(inst.into()), None).is_err() { return; }
                let mut m = MSG::default(); while GetMessageW(&mut m, None, 0, 0).as_bool() { DispatchMessageW(&m); }
            }
        });
    }

    // ---- Start animation, drawn without the browser engine so that it appears at once. ----
    pub struct Splash { pub card: crate::start::Card, pub still: bool, pub steps: Vec<(usize, u32)>, pub loop_from: usize }
    extern "system" fn plain_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        // SAFETY: default handling of a message for our window.
        unsafe { DefWindowProcW(h, msg, wp, lp) }
    }
    #[derive(Clone)]
    pub struct SplashHandle(std::sync::mpsc::Sender<()>);
    impl SplashHandle { pub fn close(&self) { let _ = self.0.send(()); } }
    struct Paint { s: Splash, k: i32, pix: Vec<u8>, born: std::time::Instant }
    impl Paint {
        fn frame(&mut self, i: usize) { let t = (!self.s.still).then(|| self.born.elapsed().as_millis() as i64); self.s.card.paint(&mut self.pix, i, t); }
        fn draw(&self, hwnd: HWND) {
            // SAFETY: the source holds w*h pixels; the device context is released in the same call.
            unsafe { let dc = GetDC(Some(hwnd)); SetStretchBltMode(dc, COLORONCOLOR); let (w, h) = (self.s.card.w, self.s.card.h); StretchDIBits(dc, 0, 0, w * self.k, h * self.k, 0, 0, w, h, Some(self.pix.as_ptr().cast()), &header(w, h), DIB_RGB_COLORS, SRCCOPY); ReleaseDC(Some(hwnd), dc); }
        }
    }
    pub fn splash(s: Splash) -> SplashHandle {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            // SAFETY: the window belongs to this thread and is destroyed at the end.
            unsafe {
                let k = (GetDpiForSystem() as f64 / 96.0).round().max(1.0) as i32; let (w, h) = (s.card.w * k, s.card.h * k);
                let Ok(inst) = GetModuleHandleW(None) else { return }; let class = WNDCLASSW { lpfnWndProc: Some(plain_proc), hInstance: inst.into(), hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), lpszClassName: w!("EggSplash"), ..Default::default() }; RegisterClassW(&class);
                let mut area = RECT::default(); let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(std::ptr::from_mut(&mut area).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
                let Ok(hwnd) = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_TOPMOST, class.lpszClassName, w!("Egg-N-Play"), WS_POPUP, area.left + (area.right - area.left - w) / 2, area.top + (area.bottom - area.top - h) / 2, w, h, None, None, Some(inst.into()), None) else { return };
                let mut p = Paint { pix: s.card.back.clone(), k, s, born: std::time::Instant::now() }; let mut i = 0; p.frame(p.s.steps.first().map_or(0, |x| x.0)); let _ = ShowWindow(hwnd, SW_SHOWNA);
                while let Some(&(f, ms)) = p.s.steps.get(i) {
                    p.frame(f); p.draw(hwnd); let end = std::time::Instant::now() + std::time::Duration::from_millis(u64::from(ms));
                    let mut m = MSG::default(); let mut closed = false; let mut painted = std::time::Instant::now();
                    while std::time::Instant::now() < end { while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() { if m.message == WM_PAINT { p.draw(hwnd); } DispatchMessageW(&m); } match rx.recv_timeout(std::time::Duration::from_millis(8)) { Ok(()) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => { closed = true; break; } Err(_) => {} }
                        // The letters move faster than the egg.
                        if !p.s.still && painted.elapsed().as_millis() >= 25 { painted = std::time::Instant::now(); p.frame(f); p.draw(hwnd); } }
                    if closed { break; }
                    i += 1; if i >= p.s.steps.len() { i = p.s.loop_from; }
                }
                let _ = DestroyWindow(hwnd);
            }
        });
        SplashHandle(tx)
    }
}

#[cfg(not(windows))]
mod other {
    use super::Sheet;
    pub fn init() {}
    pub fn languages() -> Vec<String> { std::env::var("LANGUAGE").or_else(|_| std::env::var("LANG")).map(|l| l.split(':').map(|x| x.split('.').next().unwrap_or("").replace('_', "-")).collect()).unwrap_or_default() }
    pub fn reduced_motion() -> bool { false }
    pub fn open(_: &str) -> bool { true }
    pub fn play_wav(_: &[u8]) {}
    pub fn tray_size() -> u32 { 32 }
    pub struct Ask<'a> { pub owner: isize, pub warning: bool, pub title: &'a str, pub message: &'a str, pub detail: &'a str, pub buttons: &'a [&'a str], pub default: usize, pub cancel: usize }
    /// Tests answer through a file. Without it nothing destructive is ever chosen.
    pub fn ask(a: &Ask) -> usize { let _ = (a.owner, a.warning, a.title, a.message, a.detail, a.buttons, a.default); std::env::var("EGG_ANSWER").ok().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|s| s.trim().parse().ok()).unwrap_or(a.cancel) }
    pub fn notify(_: &str, _: &str, _: impl Fn() + Send + 'static) {}
    pub struct WindowIcons;
    impl WindowIcons { pub fn new(_: &Sheet) -> Self { Self } pub fn show(&self, _: isize, _: usize) {} }
    pub struct Guard { pub running: Box<dyn Fn() -> bool + Send + Sync>, pub reason: Box<dyn Fn() -> String + Send + Sync>, pub save: Box<dyn Fn() + Send + Sync> }
    pub fn guard_shutdown(g: Guard) { let _ = (g.running, g.reason, g.save); }
}
