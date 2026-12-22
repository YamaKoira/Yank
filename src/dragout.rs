//! Dragging a file out of Yank into another program (Explorer, Discord, a
//! browser...), the way Explorer does it.

use std::cell::Cell;
use std::path::Path;

use windows::core::{implement, HRESULT, HSTRING};
use windows::Win32::Foundation::{
    BOOL, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, HWND, S_OK,
};
use windows::Win32::System::Com::IDataObject;
use windows::Win32::System::Ole::{
    IDropSource, IDropSource_Impl, OleInitialize, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE,
};
use windows::Win32::System::SystemServices::{MK_LBUTTON, MK_RBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::{
    BHID_DataObject, IShellItem, SHCreateItemFromParsingName, SHDoDragDrop,
};

thread_local! {
    static OLE: Cell<bool> = const { Cell::new(false) };
}

/// Tells Windows when the drag ends: button released = drop, Esc or the
/// right button = cancel.
#[implement(IDropSource)]
struct Source;

impl IDropSource_Impl for Source_Impl {
    fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        if escape.as_bool() || keys.0 & MK_RBUTTON.0 != 0 {
            DRAGDROP_S_CANCEL
        } else if keys.0 & MK_LBUTTON.0 == 0 {
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }

    fn GiveFeedback(&self, _effect: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

/// Drag `file` with the mouse button that's down now. Returns when it's
/// let go: true if something took the file. Always a copy, so the original
/// stays where it is. The thread's messages keep being handled meanwhile.
pub fn drag(hwnd: HWND, file: &Path) -> Result<bool, String> {
    // Windows' shell only takes full paths with backslashes.
    let file = std::path::absolute(file).map_err(|e| e.to_string())?;
    unsafe {
        // Once, at the first drag. It stays on: a program can still be
        // reading from us after the drop.
        if !OLE.with(Cell::get) {
            OleInitialize(None).map_err(|e| format!("OLE: {e}"))?;
            OLE.with(|o| o.set(true));
        }
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(file.as_os_str()), None)
            .map_err(|e| format!("{}: {e}", file.display()))?;
        let data: IDataObject =
            item.BindToHandler(None, &BHID_DataObject).map_err(|e| format!("drag data: {e}"))?;
        let source: IDropSource = Source.into();
        // The shell's version of DoDragDrop also hangs a picture on the cursor.
        let effect = SHDoDragDrop(hwnd, &data, &source, DROPEFFECT_COPY)
            .map_err(|e| format!("drag: {e}"))?;
        Ok(effect != DROPEFFECT_NONE)
    }
}
