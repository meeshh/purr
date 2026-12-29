//! Which processes are recording from a microphone, from Core Audio's process objects (macOS 14 and later).
//! On older systems the property doesn't exist, every call fails and the list is empty.

use std::ffi::c_void;

#[repr(C)]
struct AudioObjectPropertyAddress {
    selector: u32,
    scope: u32,
    element: u32,
}

#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectGetPropertyDataSize(
        object: u32,
        address: *const AudioObjectPropertyAddress,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: *mut u32,
    ) -> i32;
    fn AudioObjectGetPropertyData(
        object: u32,
        address: *const AudioObjectPropertyAddress,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: *mut u32,
        data: *mut c_void,
    ) -> i32;
}

const SYSTEM_OBJECT: u32 = 1;
const SCOPE_GLOBAL: u32 = u32::from_be_bytes(*b"glob");
const ELEMENT_MAIN: u32 = 0;
const PROCESS_OBJECT_LIST: u32 = u32::from_be_bytes(*b"prs#");
const PROCESS_PID: u32 = u32::from_be_bytes(*b"ppid");
const PROCESS_IS_RUNNING_INPUT: u32 = u32::from_be_bytes(*b"piri");

fn address(selector: u32) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress { selector, scope: SCOPE_GLOBAL, element: ELEMENT_MAIN }
}

/// One `T` property of `object`, or `None` if Core Audio refuses.
fn property<T: Default + Copy>(object: u32, selector: u32) -> Option<T> {
    let addr = address(selector);
    let mut value = T::default();
    let mut size = std::mem::size_of::<T>() as u32;
    // SAFETY: `addr` and `size` are valid, and `value` is writable for the `size` bytes passed.
    let status = unsafe {
        AudioObjectGetPropertyData(object, &raw const addr, 0, std::ptr::null(), &raw mut size, (&raw mut value).cast::<c_void>())
    };
    (status == 0).then_some(value)
}

/// The Core Audio ids of every process that has audio open.
fn process_objects() -> Vec<u32> {
    let addr = address(PROCESS_OBJECT_LIST);
    let mut size = 0u32;
    // SAFETY: `addr` and `size` are valid; the call only writes the byte size into `size`.
    let status = unsafe { AudioObjectGetPropertyDataSize(SYSTEM_OBJECT, &raw const addr, 0, std::ptr::null(), &raw mut size) };
    if status != 0 || size == 0 {
        return Vec::new();
    }
    let mut ids = vec![0u32; size as usize / std::mem::size_of::<u32>()];
    // SAFETY: `ids` is writable for `size` bytes, and Core Audio writes back how many it used.
    let status = unsafe {
        AudioObjectGetPropertyData(SYSTEM_OBJECT, &raw const addr, 0, std::ptr::null(), &raw mut size, ids.as_mut_ptr().cast::<c_void>())
    };
    if status != 0 {
        return Vec::new();
    }
    ids.truncate(size as usize / std::mem::size_of::<u32>());
    ids
}

/// The pids of the processes recording from a microphone right now.
pub fn mic_pids() -> Vec<libc::pid_t> {
    process_objects()
        .into_iter()
        .filter(|&o| property::<u32>(o, PROCESS_IS_RUNNING_INPUT).is_some_and(|running| running != 0))
        .filter_map(|o| property::<i32>(o, PROCESS_PID))
        .collect()
}
