//! Whether any program listens to the default microphone: VCX's dictation, Handy, a call.

use std::ffi::c_void;

const SYSTEM_OBJECT: u32 = 1;
const DEFAULT_INPUT: u32 = u32::from_be_bytes(*b"dIn ");
const RUNNING_SOMEWHERE: u32 = u32::from_be_bytes(*b"gone");
const GLOBAL: u32 = u32::from_be_bytes(*b"glob");

#[repr(C)]
struct Address {
    selector: u32,
    scope: u32,
    element: u32,
}

#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectGetPropertyData(object: u32, address: *const Address, qualifier_size: u32, qualifier: *const c_void, size: *mut u32, data: *mut c_void) -> i32;
}

fn read(object: u32, selector: u32) -> Option<u32> {
    let address = Address { selector, scope: GLOBAL, element: 0 };
    let (mut value, mut size) = (0u32, size_of::<u32>() as u32);
    // SAFETY: both properties are one u32, and `value` is one, live for the whole call.
    let status = unsafe { AudioObjectGetPropertyData(object, &raw const address, 0, std::ptr::null(), &raw mut size, (&raw mut value).cast()) };
    (status == 0).then_some(value)
}

pub fn listening() -> bool {
    read(SYSTEM_OBJECT, DEFAULT_INPUT).and_then(|device| read(device, RUNNING_SOMEWHERE)).is_some_and(|running| running != 0)
}
