//! Kéo và thả với OLE: tệp và thư mục thả lên notch sẽ đi vào Shelf (spec
//! của Shelf 6.2, D83), và các thẻ trên Shelf có thể kéo ra bất kỳ đâu chấp
//! nhận tệp bằng đối tượng dữ liệu của chính Shell (6.3, D85). Chỉ hỗ trợ
//! `CF_HDROP`: văn bản, liên kết và tệp ảo (ảnh từ trình duyệt, tệp đính kèm)
//! đều bị từ chối.
//!
//! Chạy trên luồng UI, một STA mà `main.rs` mở bằng `OleInitialize`.
//! OLE gọi đích thả từ vòng lặp thông điệp, bên ngoài mọi lần mượn của app,
//! nên đích thả hỏi qua `with_app`; nếu app đang bị mượn, thao tác kéo bị từ
//! chối. Thao tác kéo ra ([`drag_out`]) chạy vòng lặp modal của `DoDragDrop`
//! từ một `Deferred`, bên ngoài lần mượn.

use crate::app::with_app;
use std::cell::{Cell, OnceCell, RefCell};
use std::sync::atomic::{AtomicIsize, AtomicU8, Ordering};
use windows::core::{implement, w, Interface, Result, HRESULT, HSTRING, PCSTR, PCWSTR};
use windows::Win32::Foundation::{
    GlobalFree, BOOL, DATA_S_SAMEFORMATETC, DRAGDROP_E_NOTREGISTERED, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS,
    DV_E_FORMATETC, E_NOTIMPL, HGLOBAL, HWND, OLE_E_ADVISENOTSUPPORTED, POINT, POINTL, S_OK,
};
use windows::Win32::Globalization::{WideCharToMultiByte, CP_ACP};
use windows::Win32::System::Com::{
    CoCreateInstance, CoTaskMemFree, IAdviseSink, IDataObject, IDataObject_Impl, IEnumFORMATETC, IEnumSTATDATA, CLSCTX_INPROC_SERVER,
    DATADIR_GET, DVASPECT_CONTENT, FORMATETC, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL,
};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE, GMEM_ZEROINIT};
use windows::Win32::System::Ole::{
    DoDragDrop, IDropSource, IDropSource_Impl, IDropTarget, IDropTarget_Impl, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop, CF_DIB,
    CF_HDROP, CF_TEXT, CF_UNICODETEXT, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, DROPEFFECT_NONE, MK_ALT,
};
use windows::Win32::System::SystemServices::{MK_LBUTTON, MK_RBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    BHID_DataObject, CLSID_DragDropHelper, DragQueryFileW, IDragSourceHelper, IDragSourceHelper2, IDropTargetHelper, IShellItemArray,
    SHCreateShellItemArrayFromIDLists, SHCreateStdEnumFmtEtc, SHParseDisplayName, DROPFILES, DSH_ALLOWDROPDESCRIPTIONTEXT, HDROP,
};

/// Số đường dẫn tối đa đọc từ một lần kéo (hàng nghìn đường dẫn đằng nào cũng không vừa).
const MAX_READ: u32 = 10_000;

/// Trạng thái thao tác kéo xuất phát từ chính Notch:
/// - `DRAG_NONE`: không có thao tác kéo nào từ Notch.
/// - `DRAG_BLOCKED`: đang kéo từ Shelf hoặc kéo văn bản từ Clipboard (luôn từ chối tự thả).
/// - `DRAG_CLIP_ARMING`: vừa bắt đầu kéo ảnh từ Clipboard ngay trên Notch (từ chối cho tới khi con trỏ rời Notch).
/// - `DRAG_CLIP_READY`: ảnh kéo từ Clipboard đã rời khỏi Notch, giờ cho phép kéo ngược lại vào Shelf.
const DRAG_NONE: u8 = 0;
const DRAG_BLOCKED: u8 = 1;
const DRAG_CLIP_ARMING: u8 = 2;
const DRAG_CLIP_READY: u8 = 3;

static DRAG_STATE: AtomicU8 = AtomicU8::new(DRAG_NONE);
static DRAG_OWNER_HWND: AtomicIsize = AtomicIsize::new(0);

pub fn is_dragging_out() -> bool {
    matches!(DRAG_STATE.load(Ordering::Relaxed), DRAG_BLOCKED | DRAG_CLIP_ARMING)
}

fn hdrop_format() -> FORMATETC {
    FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    }
}

fn point(pt: &POINTL) -> POINT {
    POINT { x: pt.x, y: pt.y }
}

#[implement(IDropTarget)]
struct DropTarget {
    hwnd: HWND,
    /// Trình trợ giúp của Shell vẽ hình ảnh kéo qua trên notch.
    /// Chỉ được tạo ở lần kéo đầu tiên, không phải khi khởi động: nó tải một phần
    /// Shell và ai không bao giờ kéo thì không phải gánh chi phí đó (D86).
    helper: OnceCell<Option<IDropTargetHelper>>,
    /// App chấp nhận thứ đang kéo (chứa vừa trong Shelf).
    accept: Cell<bool>,
    /// App đã mở notch cho lần kéo này (cần báo cho app khi rời đi).
    entered: Cell<bool>,
}

impl DropTarget {
    fn helper(&self) -> Option<&IDropTargetHelper> {
        self.helper
            .get_or_init(
                || match unsafe { CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER) } {
                    Ok(h) => Some(h),
                    Err(e) => {
                        crate::pinfo!("drop target: no drag image helper ({e})");
                        None
                    }
                },
            )
            .as_ref()
    }

    /// Sao chép, hoặc liên kết với phím Alt, trong phạm vi nguồn cho phép. Không
    /// bao giờ "di chuyển": Shelf chỉ lưu đường dẫn, và "di chuyển" sẽ khiến
    /// nguồn xóa mất tệp.
    fn effect(&self, keys: MODIFIERKEYS_FLAGS, allowed: DROPEFFECT) -> DROPEFFECT {
        if !self.accept.get() {
            return DROPEFFECT_NONE;
        }
        let want = if keys.0 & MK_ALT != 0 { DROPEFFECT_LINK } else { DROPEFFECT_COPY };
        [want, DROPEFFECT_COPY, DROPEFFECT_LINK]
            .into_iter()
            .find(|e| allowed.0 & e.0 != 0)
            .unwrap_or(DROPEFFECT_NONE)
    }

    fn leave(&self) {
        self.accept.set(false);
        if self.entered.replace(false) {
            with_app(|a| a.drag_leave());
        }
    }
}

/// Đọc và ghi tham số vào/ra `pdweffect`.
fn allowed_effects(p: *mut DROPEFFECT) -> DROPEFFECT {
    if p.is_null() {
        DROPEFFECT_COPY | DROPEFFECT_LINK
    } else {
        unsafe { *p }
    }
}

fn set_effect(p: *mut DROPEFFECT, e: DROPEFFECT) {
    if !p.is_null() {
        unsafe { *p = e };
    }
}

impl IDropTarget_Impl for DropTarget_Impl {
    fn DragEnter(
        &self,
        pdataobj: Option<&IDataObject>,
        grfkeystate: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> Result<()> {
        let paths = pdataobj.and_then(|d| unsafe { dropped_paths(d) }).unwrap_or_default();
        self.accept.set(false);
        self.entered.set(false);
        if !paths.is_empty() {
            // `None`: app đang bị mượn; từ chối mà không mở gì.
            if let Some(accept) = with_app(|a| a.drag_enter(&paths)) {
                self.entered.set(true);
                self.accept.set(accept);
            }
        }
        let effect = self.effect(grfkeystate, allowed_effects(pdweffect));
        set_effect(pdweffect, effect);
        if let (Some(h), Some(d)) = (self.helper(), pdataobj) {
            unsafe {
                let _ = h.DragEnter(self.hwnd, d, &point(pt), effect);
            }
        }
        Ok(())
    }

    fn DragOver(&self, grfkeystate: MODIFIERKEYS_FLAGS, pt: &POINTL, pdweffect: *mut DROPEFFECT) -> Result<()> {
        let effect = self.effect(grfkeystate, allowed_effects(pdweffect));
        set_effect(pdweffect, effect);
        if let Some(h) = self.helper.get().and_then(|h| h.as_ref()) {
            unsafe {
                let _ = h.DragOver(&point(pt), effect);
            }
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        if let Some(h) = self.helper.get().and_then(|h| h.as_ref()) {
            unsafe {
                let _ = h.DragLeave();
            }
        }
        let _ = DRAG_STATE.compare_exchange(DRAG_CLIP_ARMING, DRAG_CLIP_READY, Ordering::Relaxed, Ordering::Relaxed);
        self.leave();
        Ok(())
    }

    fn Drop(&self, pdataobj: Option<&IDataObject>, grfkeystate: MODIFIERKEYS_FLAGS, pt: &POINTL, pdweffect: *mut DROPEFFECT) -> Result<()> {
        let mut effect = self.effect(grfkeystate, allowed_effects(pdweffect));
        let paths = if effect == DROPEFFECT_NONE {
            Vec::new()
        } else {
            pdataobj.and_then(|d| unsafe { dropped_paths(d) }).unwrap_or_default()
        };
        if paths.is_empty() {
            effect = DROPEFFECT_NONE;
        }
        set_effect(pdweffect, effect);
        if let (Some(h), Some(d)) = (self.helper(), pdataobj) {
            unsafe {
                let _ = h.Drop(d, &point(pt), effect);
            }
        }
        if paths.is_empty() {
            self.leave();
        } else {
            self.accept.set(false);
            self.entered.set(false);
            with_app(|a| a.drop_in(paths));
        }
        Ok(())
    }
}

/// Các đường dẫn của một `CF_HDROP`, theo đúng thứ tự kéo; None nếu lần kéo
/// không mang theo tệp.
unsafe fn dropped_paths(data: &IDataObject) -> Option<Vec<String>> {
    if data.QueryGetData(&hdrop_format()) != S_OK {
        return None;
    }
    let mut medium = data.GetData(&hdrop_format()).ok()?;
    let mut out = Vec::new();
    if medium.tymed == TYMED_HGLOBAL.0 as u32 {
        let hdrop = HDROP(medium.u.hGlobal.0);
        let count = DragQueryFileW(hdrop, u32::MAX, None).min(MAX_READ);
        for i in 0..count {
            let len = DragQueryFileW(hdrop, i, None);
            if len == 0 {
                continue;
            }
            let mut buf = vec![0u16; len as usize + 1];
            let n = DragQueryFileW(hdrop, i, Some(&mut buf)) as usize;
            if n > 0 {
                out.push(String::from_utf16_lossy(&buf[..n.min(len as usize)]));
            }
        }
    }
    ReleaseStgMedium(&mut medium);
    Some(out)
}

/// Biến notch thành đích thả.
pub fn register(hwnd: HWND) -> windows::core::Result<()> {
    let target: IDropTarget = DropTarget {
        hwnd,
        helper: OnceCell::new(),
        accept: Cell::new(false),
        entered: Cell::new(false),
    }
    .into();
    // OLE giữ tham chiếu riêng của nó cho đến `RevokeDragDrop`.
    unsafe { RegisterDragDrop(hwnd, &target) }
}

pub fn revoke(hwnd: HWND) {
    if let Err(e) = unsafe { RevokeDragDrop(hwnd) } {
        if e.code() != DRAGDROP_E_NOTREGISTERED {
            crate::pwarn!("RevokeDragDrop failed: {e}");
        }
    }
}

// ---------------------------------------------------------------- kéo ra ngoài

#[implement(IDropSource)]
struct DropSource;

impl IDropSource_Impl for DropSource_Impl {
    fn QueryContinueDrag(&self, fescapepressed: BOOL, grfkeystate: MODIFIERKEYS_FLAGS) -> HRESULT {
        if DRAG_STATE.load(Ordering::Relaxed) == DRAG_CLIP_ARMING {
            let owner = DRAG_OWNER_HWND.load(Ordering::Relaxed);
            if owner != 0 {
                let mut pt = POINT::default();
                let left_owner = unsafe {
                    windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut pt).is_ok()
                        && windows::Win32::UI::WindowsAndMessaging::WindowFromPoint(pt) != HWND(owner as *mut _)
                };
                if left_owner {
                    let _ = DRAG_STATE.compare_exchange(DRAG_CLIP_ARMING, DRAG_CLIP_READY, Ordering::Relaxed, Ordering::Relaxed);
                }
            }
        }
        if fescapepressed.as_bool() || grfkeystate.contains(MK_RBUTTON) {
            DRAG_STATE.store(DRAG_NONE, Ordering::Relaxed);
            DRAG_OWNER_HWND.store(0, Ordering::Relaxed);
            DRAGDROP_S_CANCEL
        } else if !grfkeystate.contains(MK_LBUTTON) {
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }

    fn GiveFeedback(&self, _dweffect: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

/// Kết quả sau khi kéo ra ngoài.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DragOutcome {
    /// Đã thả vào một đích (`DRAGDROP_S_DROP`); không phải do nhấn Escape, chuột
    /// phải hay gặp lỗi.
    pub dropped: bool,
    /// Các đường dẫn thực sự đã đi ra (những đường dẫn Shell đọc được).
    pub parsed: Vec<String>,
}

/// PIDL từ `SHParseDisplayName`, được giải phóng bằng `CoTaskMemFree`.
struct Pidls(Vec<*mut ITEMIDLIST>);

impl Drop for Pidls {
    fn drop(&mut self) {
        for p in self.0.drain(..) {
            unsafe { CoTaskMemFree(Some(p as *const _)) };
        }
    }
}

/// Kéo các đường dẫn này ra bằng thao tác kéo OLE dạng modal (sao chép, di
/// chuyển hoặc liên kết, tùy đích chọn), dùng đối tượng dữ liệu của Shell:
/// đích nhận được y hệt như khi kéo từ Explorer, kèm ảnh xem trước và nhãn
/// "Copy to…"/"Move to…". Đường dẫn không còn tồn tại sẽ bị bỏ qua.
pub fn drag_out(paths: &[String]) -> windows::core::Result<DragOutcome> {
    unsafe {
        let mut pidls = Pidls(Vec::with_capacity(paths.len()));
        let mut parsed = Vec::with_capacity(paths.len());
        for p in paths {
            let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
            if SHParseDisplayName(&HSTRING::from(p.as_str()), None, &mut pidl, 0, None).is_ok() && !pidl.is_null() {
                pidls.0.push(pidl);
                parsed.push(p.clone());
            }
        }
        if pidls.0.is_empty() {
            return Ok(DragOutcome::default());
        }
        let list: Vec<*const ITEMIDLIST> = pidls.0.iter().map(|p| *p as *const ITEMIDLIST).collect();
        let items: IShellItemArray = SHCreateShellItemArrayFromIDLists(&list)?;
        drop(pidls);
        let data: IDataObject = items.BindToHandler(None, &BHID_DataObject)?;

        // Hình ảnh kéo chuẩn của Shell (ảnh thu nhỏ hoặc biểu tượng kèm số lượng),
        // với các nhãn của đích thả.
        match CoCreateInstance::<_, IDragSourceHelper>(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER) {
            Ok(helper) => {
                if let Ok(h2) = helper.cast::<IDragSourceHelper2>() {
                    let _ = h2.SetFlags(DSH_ALLOWDROPDESCRIPTIONTEXT.0 as u32);
                }
                let _ = helper.InitializeFromWindow(None, None, &data);
            }
            Err(e) => crate::pinfo!("drag out: no drag image helper ({e})"),
        }

        let source: IDropSource = DropSource.into();
        let mut effect = DROPEFFECT_NONE;
        let _guard = DraggingOutGuard::enter(DRAG_BLOCKED, HWND::default());
        // DRAGDROP_S_DROP và DRAGDROP_S_CANCEL đều là kết quả thành công.
        let hr = DoDragDrop(&data, &source, DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK, &mut effect);
        hr.ok()?;
        Ok(DragOutcome {
            dropped: hr == DRAGDROP_S_DROP,
            parsed,
        })
    }
}

struct DraggingOutGuard {
    prev_state: u8,
    prev_owner: isize,
}

impl DraggingOutGuard {
    fn enter(state: u8, owner: HWND) -> Self {
        Self {
            prev_state: DRAG_STATE.swap(state, Ordering::Relaxed),
            prev_owner: DRAG_OWNER_HWND.swap(owner.0 as isize, Ordering::Relaxed),
        }
    }
}

impl Drop for DraggingOutGuard {
    fn drop(&mut self) {
        DRAG_STATE.store(self.prev_state, Ordering::Relaxed);
        DRAG_OWNER_HWND.store(self.prev_owner, Ordering::Relaxed);
    }
}

fn format_etc(cf: u16) -> FORMATETC {
    FORMATETC {
        cfFormat: cf,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    }
}

fn register_format(name: PCWSTR) -> u16 {
    unsafe { RegisterClipboardFormatW(name) as u16 }
}

fn matches_hglobal_aspect(fmt: *const FORMATETC) -> bool {
    if fmt.is_null() {
        return false;
    }
    let f = unsafe { &*fmt };
    (f.dwAspect == 0 || f.dwAspect == DVASPECT_CONTENT.0) && (f.lindex == -1 || f.lindex == 0) && (f.tymed & TYMED_HGLOBAL.0 as u32) != 0
}

fn hglobal_from_bytes(bytes: &[u8]) -> Result<HGLOBAL> {
    unsafe {
        let alloc_len = bytes.len().max(1);
        let mem = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, alloc_len)?;
        if !bytes.is_empty() {
            let dst = GlobalLock(mem) as *mut u8;
            if dst.is_null() {
                let err = windows::core::Error::from_win32();
                let _ = GlobalFree(mem);
                return Err(err);
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), dst, bytes.len());
            let _ = GlobalUnlock(mem);
        }
        Ok(mem)
    }
}

fn wide_nul_bytes(text: &str) -> (Vec<u16>, Vec<u8>) {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    wide.push(0);
    let mut bytes = Vec::with_capacity(wide.len() * 2);
    for u in &wide {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    (wide, bytes)
}

fn ansi_bytes(wide: &[u16], fallback: &str) -> Vec<u8> {
    let needed = unsafe { WideCharToMultiByte(CP_ACP, 0, wide, None, PCSTR::null(), None) };
    if needed > 0 {
        let mut out = vec![0u8; needed as usize];
        let written = unsafe { WideCharToMultiByte(CP_ACP, 0, wide, Some(&mut out), PCSTR::null(), None) };
        if written > 0 {
            out.truncate(written as usize);
            if out.last() != Some(&0) {
                out.push(0);
            }
            return out;
        }
    }
    let mut out: Vec<u8> = fallback.bytes().collect();
    out.push(0);
    out
}

fn build_hdrop_bytes(path: &str) -> Vec<u8> {
    let header_size = std::mem::size_of::<DROPFILES>();
    let header = DROPFILES {
        pFiles: header_size as u32,
        pt: POINT::default(),
        fNC: BOOL(0),
        fWide: BOOL(1),
    };
    let mut out = vec![0u8; header_size];
    unsafe {
        std::ptr::copy_nonoverlapping(&header as *const DROPFILES as *const u8, out.as_mut_ptr(), header_size);
    }
    for u in path.encode_utf16() {
        out.extend_from_slice(&u.to_le_bytes());
    }
    out.extend_from_slice(&[0, 0, 0, 0]);
    out
}

#[implement(IDataObject)]
struct MemoryDataObject {
    entries: RefCell<Vec<(u16, Vec<u8>)>>,
}

impl MemoryDataObject {
    fn new(entries: Vec<(u16, Vec<u8>)>) -> Self {
        Self {
            entries: RefCell::new(entries),
        }
    }

    fn for_text(text: &str) -> Self {
        let (wide, wide_bytes) = wide_nul_bytes(text);
        let ansi = ansi_bytes(&wide, text);
        let mut entries = vec![(CF_UNICODETEXT.0, wide_bytes), (CF_TEXT.0, ansi)];
        let trimmed = text.trim();
        if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            let (url_wide, url_wide_bytes) = wide_nul_bytes(trimmed);
            let url_ansi = ansi_bytes(&url_wide, trimmed);
            let cf_url_w = register_format(w!("UniformResourceLocatorW"));
            let cf_url_a = register_format(w!("UniformResourceLocator"));
            if cf_url_w != 0 {
                entries.push((cf_url_w, url_wide_bytes));
            }
            if cf_url_a != 0 {
                entries.push((cf_url_a, url_ansi));
            }
        }
        let cf_pref = register_format(w!("Preferred DropEffect"));
        if cf_pref != 0 {
            entries.push((cf_pref, DROPEFFECT_COPY.0.to_le_bytes().to_vec()));
        }
        Self::new(entries)
    }

    fn for_image(path: &str, png: &[u8]) -> Self {
        let mut entries = vec![(CF_HDROP.0, build_hdrop_bytes(path))];
        let cf_png = register_format(w!("PNG"));
        if cf_png != 0 && !png.is_empty() {
            entries.push((cf_png, png.to_vec()));
        }
        if let Some(rgba) = crate::services::clipboard::decode_clip_png(png) {
            if let Some(dib) = crate::services::clipboard::encode_dib_bytes(&rgba) {
                entries.push((CF_DIB.0, dib));
            }
        }
        let cf_pref = register_format(w!("Preferred DropEffect"));
        if cf_pref != 0 {
            entries.push((cf_pref, DROPEFFECT_COPY.0.to_le_bytes().to_vec()));
        }
        Self::new(entries)
    }
}

impl IDataObject_Impl for MemoryDataObject_Impl {
    fn GetData(&self, pformatetcin: *const FORMATETC) -> Result<STGMEDIUM> {
        if !matches_hglobal_aspect(pformatetcin) {
            return Err(DV_E_FORMATETC.into());
        }
        let cf = unsafe { (*pformatetcin).cfFormat };
        let entries = self.entries.borrow();
        let Some((_, data)) = entries.iter().find(|(k, _)| *k == cf) else {
            return Err(DV_E_FORMATETC.into());
        };
        let hglobal = hglobal_from_bytes(data)?;
        Ok(STGMEDIUM {
            tymed: TYMED_HGLOBAL.0 as u32,
            u: STGMEDIUM_0 { hGlobal: hglobal },
            pUnkForRelease: std::mem::ManuallyDrop::new(None),
        })
    }

    fn GetDataHere(&self, _pformatetc: *const FORMATETC, _pmedium: *mut STGMEDIUM) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn QueryGetData(&self, pformatetc: *const FORMATETC) -> HRESULT {
        if !matches_hglobal_aspect(pformatetc) {
            return DV_E_FORMATETC;
        }
        let cf = unsafe { (*pformatetc).cfFormat };
        if self.entries.borrow().iter().any(|(k, _)| *k == cf) {
            S_OK
        } else {
            DV_E_FORMATETC
        }
    }

    fn GetCanonicalFormatEtc(&self, _pformatectin: *const FORMATETC, pformatetcout: *mut FORMATETC) -> HRESULT {
        if !pformatetcout.is_null() {
            unsafe { (*pformatetcout).ptd = std::ptr::null_mut() };
        }
        DATA_S_SAMEFORMATETC
    }

    fn SetData(&self, pformatetc: *const FORMATETC, pmedium: *const STGMEDIUM, frelease: BOOL) -> Result<()> {
        if pformatetc.is_null() || pmedium.is_null() {
            return Err(DV_E_FORMATETC.into());
        }
        let fmt = unsafe { &*pformatetc };
        let med = unsafe { &*pmedium };
        if med.tymed != TYMED_HGLOBAL.0 as u32 {
            return Err(E_NOTIMPL.into());
        }
        let bytes = unsafe {
            let h = med.u.hGlobal;
            let len = GlobalSize(h);
            let ptr = GlobalLock(h) as *const u8;
            if ptr.is_null() {
                return Err(windows::core::Error::from_win32());
            }
            let copied = std::slice::from_raw_parts(ptr, len).to_vec();
            let _ = GlobalUnlock(h);
            copied
        };
        let mut entries = self.entries.borrow_mut();
        if let Some((_, existing)) = entries.iter_mut().find(|(k, _)| *k == fmt.cfFormat) {
            *existing = bytes;
        } else {
            entries.push((fmt.cfFormat, bytes));
        }
        if frelease.as_bool() {
            unsafe {
                let mut m = med.clone();
                ReleaseStgMedium(&mut m);
            }
        }
        Ok(())
    }

    fn EnumFormatEtc(&self, dwdirection: u32) -> Result<IEnumFORMATETC> {
        if dwdirection == DATADIR_GET.0 as u32 {
            let formats: Vec<FORMATETC> = self.entries.borrow().iter().map(|(cf, _)| format_etc(*cf)).collect();
            unsafe { SHCreateStdEnumFmtEtc(&formats) }
        } else {
            Err(E_NOTIMPL.into())
        }
    }

    fn DAdvise(&self, _pformatetc: *const FORMATETC, _advf: u32, _padvsink: Option<&IAdviseSink>) -> Result<u32> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn DUnadvise(&self, _dwconnection: u32) -> Result<()> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn EnumDAdvise(&self) -> Result<IEnumSTATDATA> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }
}

/// Kéo một đoạn văn bản hoặc liên kết URL ra ngoài sang trình duyệt / trình
/// soạn thảo bằng thao tác kéo OLE đa định dạng (`CF_UNICODETEXT`, `CF_TEXT`,
/// `UniformResourceLocatorW/A` khi là URL và `Preferred DropEffect`).
pub fn drag_out_text(text: &str) -> Result<bool> {
    if text.is_empty() {
        return Ok(false);
    }
    let data: IDataObject = MemoryDataObject::for_text(text).into();
    let source: IDropSource = DropSource.into();
    let mut effect = DROPEFFECT_NONE;
    let _guard = DraggingOutGuard::enter(DRAG_BLOCKED, HWND::default());
    let hr = unsafe { DoDragDrop(&data, &source, DROPEFFECT_COPY, &mut effect) };
    hr.ok()?;
    Ok(hr == DRAGDROP_S_DROP && effect != DROPEFFECT_NONE)
}

/// Kéo một ảnh ra ngoài ứng dụng khác (`CF_HDROP`, `PNG`, `CF_DIB` và
/// `Preferred DropEffect = COPY`) để tương thích Explorer, trình duyệt, Paint, Word.
/// Sau khi con trỏ rời cửa sổ notch, người dùng có thể kéo ngược lại vào notch
/// để thả lên Kệ tệp.
pub fn drag_out_image(owner: HWND, path: &str, png: &[u8]) -> Result<bool> {
    if path.is_empty() && png.is_empty() {
        return Ok(false);
    }
    let data: IDataObject = MemoryDataObject::for_image(path, png).into();
    unsafe {
        if let Ok(helper) = CoCreateInstance::<_, IDragSourceHelper>(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER) {
            if let Ok(h2) = helper.cast::<IDragSourceHelper2>() {
                let _ = h2.SetFlags(DSH_ALLOWDROPDESCRIPTIONTEXT.0 as u32);
            }
            let _ = helper.InitializeFromWindow(None, None, &data);
        }
    }
    let source: IDropSource = DropSource.into();
    let mut effect = DROPEFFECT_NONE;
    let _guard = DraggingOutGuard::enter(DRAG_CLIP_ARMING, owner);
    let hr = unsafe { DoDragDrop(&data, &source, DROPEFFECT_COPY, &mut effect) };
    hr.ok()?;
    Ok(hr == DRAGDROP_S_DROP && effect != DROPEFFECT_NONE)
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe fn read_hglobal_bytes(data: &IDataObject, fmt: &FORMATETC) -> Vec<u8> {
        let mut medium = data.GetData(fmt).unwrap();
        assert_eq!(medium.tymed, TYMED_HGLOBAL.0 as u32);
        let hglobal = medium.u.hGlobal;
        let size = GlobalSize(hglobal);
        let ptr = GlobalLock(hglobal) as *const u8;
        assert!(!ptr.is_null());
        let bytes = std::slice::from_raw_parts(ptr, size).to_vec();
        let _ = GlobalUnlock(hglobal);
        ReleaseStgMedium(&mut medium);
        bytes
    }

    #[test]
    fn text_data_object_serves_unicode_ansi_url_and_lindex_zero() {
        let sample = "https://example.com/xin-chao";
        let data: IDataObject = MemoryDataObject::for_text(sample).into();
        let mut fmt_u = format_etc(CF_UNICODETEXT.0);
        fmt_u.lindex = 0; // Some drop targets pass lindex = 0 instead of -1.
        unsafe {
            assert_eq!(data.QueryGetData(&fmt_u), S_OK);
            let bad = format_etc(CF_HDROP.0);
            assert_eq!(data.QueryGetData(&bad), DV_E_FORMATETC);

            let bytes = read_hglobal_bytes(&data, &fmt_u);
            let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
            let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
            assert_eq!(String::from_utf16_lossy(&units[..end]), sample);

            let fmt_a = format_etc(CF_TEXT.0);
            assert_eq!(data.QueryGetData(&fmt_a), S_OK);
            let ansi = read_hglobal_bytes(&data, &fmt_a);
            let a_end = ansi.iter().position(|&b| b == 0).unwrap_or(ansi.len());
            assert_eq!(&ansi[..a_end], sample.as_bytes());

            let cf_url_w = register_format(w!("UniformResourceLocatorW"));
            assert_eq!(data.QueryGetData(&format_etc(cf_url_w)), S_OK);

            let cf_pref = register_format(w!("Preferred DropEffect"));
            let pref = read_hglobal_bytes(&data, &format_etc(cf_pref));
            assert_eq!(u32::from_le_bytes(pref[..4].try_into().unwrap()), DROPEFFECT_COPY.0);

            let enum_fmt = data.EnumFormatEtc(DATADIR_GET.0 as u32).unwrap();
            let mut got = [FORMATETC::default(); 8];
            let mut fetched = 0u32;
            let _ = enum_fmt.Next(&mut got, Some(&mut fetched));
            assert!(fetched >= 4);
            assert!(got[..fetched as usize].iter().any(|f| f.cfFormat == CF_UNICODETEXT.0));
            assert!(got[..fetched as usize].iter().any(|f| f.cfFormat == CF_TEXT.0));
        }
    }

    #[test]
    fn image_data_object_serves_hdrop_png_and_dib() {
        let mut rgba = image::RgbaImage::new(2, 2);
        rgba.put_pixel(0, 0, image::Rgba([255, 0, 0, 255]));
        rgba.put_pixel(1, 0, image::Rgba([0, 255, 0, 255]));
        rgba.put_pixel(0, 1, image::Rgba([0, 0, 255, 255]));
        rgba.put_pixel(1, 1, image::Rgba([255, 255, 255, 255]));
        let png = crate::services::clipboard::encode_clip_png(&rgba).unwrap();
        let path = r"C:\Temp\clip_1.png";
        let data: IDataObject = MemoryDataObject::for_image(path, &png).into();
        unsafe {
            let hdrop_bytes = read_hglobal_bytes(&data, &format_etc(CF_HDROP.0));
            let hdr_len = std::mem::size_of::<DROPFILES>();
            assert!(hdrop_bytes.len() > hdr_len + 4);
            let units: Vec<u16> = hdrop_bytes[hdr_len..]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes(*c))
                .collect();
            let end = units.iter().position(|&u| u == 0).unwrap();
            assert_eq!(String::from_utf16_lossy(&units[..end]), path);

            let cf_png = register_format(w!("PNG"));
            let got_png = read_hglobal_bytes(&data, &format_etc(cf_png));
            assert_eq!(got_png, png);

            let dib_bytes = read_hglobal_bytes(&data, &format_etc(CF_DIB.0));
            let decoded = crate::services::clipboard::decode_dib(&dib_bytes).unwrap();
            assert_eq!(decoded.dimensions(), (2, 2));
            assert_eq!(decoded.get_pixel(0, 0).0, [255, 0, 0, 255]);
            assert_eq!(decoded.get_pixel(1, 1).0, [255, 255, 255, 255]);
        }
    }

    #[test]
    fn drag_state_blocks_self_until_clip_image_exits_notch() {
        let prev = DRAG_STATE.load(Ordering::Relaxed);
        DRAG_STATE.store(DRAG_NONE, Ordering::Relaxed);
        assert!(!is_dragging_out());
        DRAG_STATE.store(DRAG_BLOCKED, Ordering::Relaxed);
        assert!(is_dragging_out());
        DRAG_STATE.store(DRAG_CLIP_ARMING, Ordering::Relaxed);
        assert!(is_dragging_out());
        DRAG_STATE.store(DRAG_CLIP_READY, Ordering::Relaxed);
        assert!(!is_dragging_out());
        DRAG_STATE.store(prev, Ordering::Relaxed);
    }
}
