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
use std::cell::{Cell, OnceCell};
use std::sync::atomic::{AtomicBool, Ordering};
use windows::core::{implement, Interface, Result, HRESULT, HSTRING};
use windows::Win32::Foundation::{
    GlobalFree, BOOL, DATA_S_SAMEFORMATETC, DRAGDROP_E_NOTREGISTERED, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS,
    DV_E_FORMATETC, E_NOTIMPL, HWND, OLE_E_ADVISENOTSUPPORTED, POINT, POINTL, S_OK,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoTaskMemFree, IAdviseSink, IDataObject, IDataObject_Impl, IEnumFORMATETC, IEnumSTATDATA, CLSCTX_INPROC_SERVER,
    DATADIR_GET, DVASPECT_CONTENT, FORMATETC, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::{
    DoDragDrop, IDropSource, IDropSource_Impl, IDropTarget, IDropTarget_Impl, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop, CF_HDROP,
    CF_UNICODETEXT, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, DROPEFFECT_NONE, MK_ALT,
};
use windows::Win32::System::SystemServices::{MK_LBUTTON, MK_RBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    BHID_DataObject, CLSID_DragDropHelper, DragQueryFileW, IDragSourceHelper, IDragSourceHelper2, IDropTargetHelper, IShellItemArray,
    SHCreateShellItemArrayFromIDLists, SHCreateStdEnumFmtEtc, SHParseDisplayName, DSH_ALLOWDROPDESCRIPTIONTEXT, HDROP,
};

/// Số đường dẫn tối đa đọc từ một lần kéo (hàng nghìn đường dẫn đằng nào cũng không vừa).
const MAX_READ: u32 = 10_000;

/// Khi chính Shelf đang kéo thứ gì ra ngoài (notch từ chối thao tác kéo của chính mình).
static DRAGGING_OUT: AtomicBool = AtomicBool::new(false);

pub fn is_dragging_out() -> bool {
    DRAGGING_OUT.load(Ordering::Relaxed)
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
        if fescapepressed.as_bool() || grfkeystate.contains(MK_RBUTTON) {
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
        let was = DRAGGING_OUT.swap(true, Ordering::Relaxed);
        // DRAGDROP_S_DROP và DRAGDROP_S_CANCEL đều là kết quả thành công.
        let hr = DoDragDrop(&data, &source, DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK, &mut effect);
        DRAGGING_OUT.store(was, Ordering::Relaxed);
        hr.ok()?;
        Ok(DragOutcome {
            dropped: hr == DRAGDROP_S_DROP,
            parsed,
        })
    }
}

struct DraggingOutGuard {
    prev: bool,
}

impl DraggingOutGuard {
    fn enter() -> Self {
        Self {
            prev: DRAGGING_OUT.swap(true, Ordering::Relaxed),
        }
    }
}

impl Drop for DraggingOutGuard {
    fn drop(&mut self) {
        DRAGGING_OUT.store(self.prev, Ordering::Relaxed);
    }
}

fn unicode_text_format() -> FORMATETC {
    FORMATETC {
        cfFormat: CF_UNICODETEXT.0,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    }
}

fn matches_unicode_text(fmt: *const FORMATETC) -> bool {
    if fmt.is_null() {
        return false;
    }
    let f = unsafe { &*fmt };
    f.cfFormat == CF_UNICODETEXT.0 && f.dwAspect == DVASPECT_CONTENT.0 && f.lindex == -1 && (f.tymed & TYMED_HGLOBAL.0 as u32) != 0
}

#[implement(IDataObject)]
struct TextDataObject {
    wide: Vec<u16>,
}

impl TextDataObject {
    fn new(text: &str) -> Self {
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        wide.push(0);
        Self { wide }
    }
}

impl IDataObject_Impl for TextDataObject_Impl {
    fn GetData(&self, pformatetcin: *const FORMATETC) -> Result<STGMEDIUM> {
        if !matches_unicode_text(pformatetcin) {
            return Err(DV_E_FORMATETC.into());
        }
        let bytes = self.wide.len() * std::mem::size_of::<u16>();
        unsafe {
            let mem = GlobalAlloc(GMEM_MOVEABLE, bytes)?;
            let dst = GlobalLock(mem) as *mut u16;
            if dst.is_null() {
                let err = windows::core::Error::from_win32();
                let _ = GlobalFree(mem);
                return Err(err);
            }
            std::ptr::copy_nonoverlapping(self.wide.as_ptr(), dst, self.wide.len());
            let _ = GlobalUnlock(mem);
            Ok(STGMEDIUM {
                tymed: TYMED_HGLOBAL.0 as u32,
                u: STGMEDIUM_0 { hGlobal: mem },
                pUnkForRelease: std::mem::ManuallyDrop::new(None),
            })
        }
    }

    fn GetDataHere(&self, _pformatetc: *const FORMATETC, _pmedium: *mut STGMEDIUM) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn QueryGetData(&self, pformatetc: *const FORMATETC) -> HRESULT {
        if matches_unicode_text(pformatetc) {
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

    fn SetData(&self, _pformatetc: *const FORMATETC, _pmedium: *const STGMEDIUM, _frelease: BOOL) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn EnumFormatEtc(&self, dwdirection: u32) -> Result<IEnumFORMATETC> {
        if dwdirection == DATADIR_GET.0 as u32 {
            unsafe { SHCreateStdEnumFmtEtc(&[unicode_text_format()]) }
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

/// Kéo một đoạn văn bản thuần (`CF_UNICODETEXT`) ra ngoài sang trình duyệt
/// hoặc trình soạn thảo bằng thao tác kéo OLE dạng modal.
pub fn drag_out_text(text: &str) -> Result<bool> {
    if text.is_empty() {
        return Ok(false);
    }
    let data: IDataObject = TextDataObject::new(text).into();
    let source: IDropSource = DropSource.into();
    let mut effect = DROPEFFECT_NONE;
    let _guard = DraggingOutGuard::enter();
    let hr = unsafe { DoDragDrop(&data, &source, DROPEFFECT_COPY, &mut effect) };
    hr.ok()?;
    Ok(hr == DRAGDROP_S_DROP && effect != DROPEFFECT_NONE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Memory::GlobalSize;

    #[test]
    fn text_data_object_serves_unicode_text() {
        let sample = "Xin chào NotchNeik!";
        let data: IDataObject = TextDataObject::new(sample).into();
        let fmt = unicode_text_format();
        unsafe {
            assert_eq!(data.QueryGetData(&fmt), S_OK);
            let bad = FORMATETC {
                cfFormat: CF_HDROP.0,
                ..fmt
            };
            assert_eq!(data.QueryGetData(&bad), DV_E_FORMATETC);

            let mut medium = data.GetData(&fmt).unwrap();
            assert_eq!(medium.tymed, TYMED_HGLOBAL.0 as u32);
            let hglobal = medium.u.hGlobal;
            let size = GlobalSize(hglobal);
            let ptr = GlobalLock(hglobal) as *const u16;
            assert!(!ptr.is_null());
            let units = std::slice::from_raw_parts(ptr, size / 2);
            let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
            let text = String::from_utf16_lossy(&units[..end]);
            let _ = GlobalUnlock(hglobal);
            ReleaseStgMedium(&mut medium);
            assert_eq!(text, sample);

            let enum_fmt = data.EnumFormatEtc(DATADIR_GET.0 as u32).unwrap();
            let mut got = [FORMATETC::default(); 1];
            let mut fetched = 0u32;
            let hr = enum_fmt.Next(&mut got, Some(&mut fetched));
            assert!(hr.is_ok());
            assert_eq!(fetched, 1);
            assert_eq!(got[0].cfFormat, CF_UNICODETEXT.0);
        }
    }
}
