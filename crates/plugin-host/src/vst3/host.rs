//! The COM objects the host gives VST3 plugins: who we are, message passing between a
//! plugin's two halves, a handler for parameter edits, and in-memory streams for settings.

use std::collections::HashMap;
use std::ffi::{CStr, CString, c_void};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use vst3::Steinberg::Vst::{
    IAttributeList, IAttributeListTrait, IComponentHandler, IComponentHandlerTrait,
    IHostApplication, IHostApplicationTrait, IMessage, IMessageTrait, ParamID, ParamValue,
    String128, TChar,
};
use vst3::Steinberg::{
    FIDString, IBStream, IBStream_::IStreamSeekMode_, IBStreamTrait, TUID, int32, int64,
    kInvalidArgument, kNoInterface, kResultFalse, kResultOk, tresult, uint32,
};
use vst3::{Class, ComWrapper, Interface};

/// Turns a raw COM `TUID` into the 16-byte form our interface IDs use.
fn tuid_bytes(tuid: &TUID) -> [u8; 16] {
    tuid.map(|byte| byte as u8)
}

/// Tells the plugin our name, and makes the message objects it uses to talk to itself.
pub(crate) struct HostApplication;

impl Class for HostApplication {
    type Interfaces = (IHostApplication,);
}

impl IHostApplicationTrait for HostApplication {
    unsafe fn getName(&self, name: *mut String128) -> tresult {
        if name.is_null() {
            return kInvalidArgument;
        }
        // SAFETY: the plugin passes a valid `String128` to write into.
        let name = unsafe { &mut *name };
        write_utf16("foss-daw", name);
        kResultOk
    }

    unsafe fn createInstance(
        &self,
        cid: *mut TUID,
        iid: *mut TUID,
        obj: *mut *mut c_void,
    ) -> tresult {
        if cid.is_null() || iid.is_null() || obj.is_null() {
            return kInvalidArgument;
        }
        // SAFETY: the pointers were checked, and the plugin passes valid IDs.
        let (cid, iid) = unsafe { (tuid_bytes(&*cid), tuid_bytes(&*iid)) };

        let created = if cid == IMessage::IID && iid == IMessage::IID {
            ComWrapper::new(HostMessage::default())
                .to_com_ptr::<IMessage>()
                .map(|p| p.into_raw() as *mut c_void)
        } else if cid == IAttributeList::IID && iid == IAttributeList::IID {
            ComWrapper::new(HostAttributes::default())
                .to_com_ptr::<IAttributeList>()
                .map(|p| p.into_raw() as *mut c_void)
        } else {
            None
        };
        // SAFETY: `obj` was checked above. The plugin now owns one reference.
        unsafe { *obj = created.unwrap_or(std::ptr::null_mut()) };
        if created.is_some() {
            kResultOk
        } else {
            kNoInterface
        }
    }
}

/// A message one half of a plugin sends to the other: an ID plus some attributes.
struct HostMessage {
    id: Mutex<Option<CString>>,
    attributes: ComWrapper<HostAttributes>,
}

impl Default for HostMessage {
    fn default() -> Self {
        Self {
            id: Mutex::new(None),
            attributes: ComWrapper::new(HostAttributes::default()),
        }
    }
}

impl Class for HostMessage {
    type Interfaces = (IMessage,);
}

impl IMessageTrait for HostMessage {
    unsafe fn getMessageID(&self) -> FIDString {
        let id = self.id.lock().unwrap();
        // The pointer stays valid until the ID is changed, as VST3 expects.
        id.as_ref().map_or(std::ptr::null(), |id| id.as_ptr())
    }

    unsafe fn setMessageID(&self, id: FIDString) {
        let id = (!id.is_null()).then(|| {
            // SAFETY: a non-null ID is a null-terminated string.
            unsafe { CStr::from_ptr(id) }.to_owned()
        });
        *self.id.lock().unwrap() = id;
    }

    unsafe fn getAttributes(&self) -> *mut IAttributeList {
        // VST3 hands this out without adding a reference: the message keeps it alive.
        self.attributes
            .as_com_ref::<IAttributeList>()
            .map_or(std::ptr::null_mut(), |r| r.as_ptr())
    }
}

enum Attribute {
    Int(i64),
    Float(f64),
    /// UTF-16, including the terminating 0.
    String(Vec<TChar>),
    Binary(Vec<u8>),
}

/// Named values attached to a message.
#[derive(Default)]
struct HostAttributes {
    values: Mutex<HashMap<CString, Attribute>>,
}

impl Class for HostAttributes {
    type Interfaces = (IAttributeList,);
}

/// An attribute name as a key. `None` for a null pointer.
unsafe fn key(id: *const std::ffi::c_char) -> Option<CString> {
    // SAFETY: a non-null ID is a null-terminated string.
    (!id.is_null()).then(|| unsafe { CStr::from_ptr(id) }.to_owned())
}

impl HostAttributes {
    fn set(&self, id: *const std::ffi::c_char, value: Attribute) -> tresult {
        // SAFETY: the plugin passes a valid string or null.
        let Some(key) = (unsafe { key(id) }) else {
            return kInvalidArgument;
        };
        self.values.lock().unwrap().insert(key, value);
        kResultOk
    }

    /// Runs `read` on the attribute named `id`, if there is one.
    fn get(&self, id: *const std::ffi::c_char, read: impl FnOnce(&Attribute) -> bool) -> tresult {
        // SAFETY: the plugin passes a valid string or null.
        let Some(key) = (unsafe { key(id) }) else {
            return kInvalidArgument;
        };
        match self.values.lock().unwrap().get(&key) {
            Some(value) if read(value) => kResultOk,
            _ => kResultFalse,
        }
    }
}

impl IAttributeListTrait for HostAttributes {
    unsafe fn setInt(&self, id: *const std::ffi::c_char, value: int64) -> tresult {
        self.set(id, Attribute::Int(value))
    }

    unsafe fn getInt(&self, id: *const std::ffi::c_char, value: *mut int64) -> tresult {
        self.get(id, |attribute| match attribute {
            Attribute::Int(v) if !value.is_null() => {
                // SAFETY: checked for null; the plugin passes somewhere to write.
                unsafe { *value = *v };
                true
            }
            _ => false,
        })
    }

    unsafe fn setFloat(&self, id: *const std::ffi::c_char, value: f64) -> tresult {
        self.set(id, Attribute::Float(value))
    }

    unsafe fn getFloat(&self, id: *const std::ffi::c_char, value: *mut f64) -> tresult {
        self.get(id, |attribute| match attribute {
            Attribute::Float(v) if !value.is_null() => {
                // SAFETY: checked for null; the plugin passes somewhere to write.
                unsafe { *value = *v };
                true
            }
            _ => false,
        })
    }

    unsafe fn setString(&self, id: *const std::ffi::c_char, string: *const TChar) -> tresult {
        if string.is_null() {
            return kInvalidArgument;
        }
        let mut chars = Vec::new();
        // SAFETY: the plugin passes a 0-terminated UTF-16 string.
        unsafe {
            let mut i = 0;
            loop {
                let c = *string.add(i);
                chars.push(c);
                if c == 0 {
                    break;
                }
                i += 1;
            }
        }
        self.set(id, Attribute::String(chars))
    }

    unsafe fn getString(
        &self,
        id: *const std::ffi::c_char,
        string: *mut TChar,
        size_in_bytes: uint32,
    ) -> tresult {
        self.get(id, |attribute| match attribute {
            Attribute::String(chars) if !string.is_null() => {
                let room = size_in_bytes as usize / size_of::<TChar>();
                if room == 0 {
                    return false;
                }
                let count = chars.len().min(room);
                // SAFETY: the plugin's buffer has room for `room` characters.
                unsafe {
                    std::ptr::copy_nonoverlapping(chars.as_ptr(), string, count);
                    *string.add(count - 1) = 0; // always terminated, even if cut short
                }
                true
            }
            _ => false,
        })
    }

    unsafe fn setBinary(
        &self,
        id: *const std::ffi::c_char,
        data: *const c_void,
        size_in_bytes: uint32,
    ) -> tresult {
        let bytes = if data.is_null() || size_in_bytes == 0 {
            Vec::new()
        } else {
            // SAFETY: the plugin passes `size_in_bytes` readable bytes.
            unsafe { std::slice::from_raw_parts(data as *const u8, size_in_bytes as usize) }
                .to_vec()
        };
        self.set(id, Attribute::Binary(bytes))
    }

    unsafe fn getBinary(
        &self,
        id: *const std::ffi::c_char,
        data: *mut *const c_void,
        size_in_bytes: *mut uint32,
    ) -> tresult {
        self.get(id, |attribute| match attribute {
            Attribute::Binary(bytes) if !data.is_null() && !size_in_bytes.is_null() => {
                // The pointer stays valid until the attribute is changed, as VST3 expects.
                // SAFETY: both pointers were checked for null.
                unsafe {
                    *data = bytes.as_ptr() as *const c_void;
                    *size_in_bytes = bytes.len() as uint32;
                }
                true
            }
            _ => false,
        })
    }
}

/// Hears about parameter edits made in the plugin's editor, and passes them on to the
/// audio side, which is what actually changes the sound in VST3.
pub(crate) struct ComponentHandler {
    /// Edits waiting for the audio thread. A lock-free queue, like the engine's commands.
    edits: Mutex<rtrb::Producer<(ParamID, ParamValue)>>,
    /// The plugin's settings changed since they were last saved or loaded.
    pub(crate) state_changed: AtomicBool,
    /// Restart requests (`RestartFlags`) waiting for the main thread.
    pub(crate) restart_flags: AtomicI32,
}

impl ComponentHandler {
    pub(crate) fn new(edits: rtrb::Producer<(ParamID, ParamValue)>) -> Self {
        Self {
            edits: Mutex::new(edits),
            state_changed: AtomicBool::new(false),
            restart_flags: AtomicI32::new(0),
        }
    }
}

impl Class for ComponentHandler {
    type Interfaces = (IComponentHandler,);
}

impl IComponentHandlerTrait for ComponentHandler {
    unsafe fn beginEdit(&self, _id: ParamID) -> tresult {
        kResultOk
    }

    unsafe fn performEdit(&self, id: ParamID, value: ParamValue) -> tresult {
        self.state_changed.store(true, Ordering::Release);
        // If the audio side is far behind, dropping an edit is better than blocking.
        match self.edits.lock().unwrap().push((id, value)) {
            Ok(()) => kResultOk,
            Err(_) => kResultFalse,
        }
    }

    unsafe fn endEdit(&self, _id: ParamID) -> tresult {
        kResultOk
    }

    unsafe fn restartComponent(&self, flags: int32) -> tresult {
        self.restart_flags.fetch_or(flags, Ordering::AcqRel);
        kResultOk
    }
}

/// A stream of bytes in memory, which plugins read their settings from and write them to.
#[derive(Default)]
pub(crate) struct MemoryStream {
    /// The bytes, and the read/write position.
    inner: Mutex<(Vec<u8>, usize)>,
}

impl MemoryStream {
    pub(crate) fn from_bytes(bytes: &[u8]) -> ComWrapper<Self> {
        ComWrapper::new(Self {
            inner: Mutex::new((bytes.to_vec(), 0)),
        })
    }

    pub(crate) fn bytes(&self) -> Vec<u8> {
        self.inner.lock().unwrap().0.clone()
    }

    /// Back to the start, so the same bytes can be read again.
    pub(crate) fn rewind(&self) {
        self.inner.lock().unwrap().1 = 0;
    }
}

impl Class for MemoryStream {
    type Interfaces = (IBStream,);
}

impl IBStreamTrait for MemoryStream {
    unsafe fn read(&self, buffer: *mut c_void, num_bytes: int32, num_read: *mut int32) -> tresult {
        if buffer.is_null() || num_bytes < 0 {
            return kInvalidArgument;
        }
        let mut inner = self.inner.lock().unwrap();
        let (data, position) = &mut *inner;
        let count = (num_bytes as usize).min(data.len().saturating_sub(*position));
        // SAFETY: the plugin's buffer has room for `num_bytes` bytes, and `count` is no more.
        unsafe {
            std::ptr::copy_nonoverlapping(data.as_ptr().add(*position), buffer as *mut u8, count)
        };
        *position += count;
        if !num_read.is_null() {
            // SAFETY: checked for null.
            unsafe { *num_read = count as int32 };
        }
        kResultOk
    }

    unsafe fn write(
        &self,
        buffer: *mut c_void,
        num_bytes: int32,
        num_written: *mut int32,
    ) -> tresult {
        if buffer.is_null() || num_bytes < 0 {
            return kInvalidArgument;
        }
        let mut inner = self.inner.lock().unwrap();
        let (data, position) = &mut *inner;
        // SAFETY: the plugin passes `num_bytes` readable bytes.
        let bytes = unsafe { std::slice::from_raw_parts(buffer as *const u8, num_bytes as usize) };
        let end = *position + bytes.len();
        if data.len() < end {
            data.resize(end, 0);
        }
        data[*position..end].copy_from_slice(bytes);
        *position = end;
        if !num_written.is_null() {
            // SAFETY: checked for null.
            unsafe { *num_written = num_bytes };
        }
        kResultOk
    }

    unsafe fn seek(&self, pos: int64, mode: int32, result: *mut int64) -> tresult {
        let mut inner = self.inner.lock().unwrap();
        let (data, position) = &mut *inner;
        let base = match mode as u32 {
            IStreamSeekMode_::kIBSeekSet => 0,
            IStreamSeekMode_::kIBSeekCur => *position as i64,
            IStreamSeekMode_::kIBSeekEnd => data.len() as i64,
            _ => return kInvalidArgument,
        };
        let target = base + pos;
        if target < 0 {
            return kInvalidArgument;
        }
        *position = target as usize;
        if !result.is_null() {
            // SAFETY: checked for null.
            unsafe { *result = target };
        }
        kResultOk
    }

    unsafe fn tell(&self, pos: *mut int64) -> tresult {
        if pos.is_null() {
            return kInvalidArgument;
        }
        // SAFETY: checked for null.
        unsafe { *pos = self.inner.lock().unwrap().1 as int64 };
        kResultOk
    }
}

/// Writes `text` into a fixed VST3 UTF-16 buffer, cut short if needed, always 0-terminated.
fn write_utf16(text: &str, buffer: &mut [TChar]) {
    let room = buffer.len().saturating_sub(1);
    let mut length = 0;
    for (slot, c) in buffer.iter_mut().zip(text.encode_utf16().take(room)) {
        *slot = c;
        length += 1;
    }
    if let Some(end) = buffer.get_mut(length) {
        *end = 0;
    }
}
