//! Whether fingers are on the touchpad. What it scrolls arrives as turns of a wheel, which do not say when they are lifted; the
//! touchpad itself does, in the form Windows asks of every precision touchpad.
use std::cell::RefCell;
use std::collections::HashMap;
use windows::Win32::Devices::HumanInterfaceDevice::*;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::*;

/// A digitizer, a touchpad among those, and a finger that touches it.
const DIGITIZER: u16 = 0x0d;
const TOUCHPAD: u16 = 0x05;
const TIP: u16 = 0x42;

/// `WM_INPUT` comes to this window for each of its reports from now on, or to nobody.
pub fn listen(to: Option<isize>) {
    let (flags, target) = to.map_or((RIDEV_REMOVE, HWND::default()), |h| (RIDEV_INPUTSINK, HWND(h as _)));
    let d = RAWINPUTDEVICE { usUsagePage: DIGITIZER, usUsage: TOUCHPAD, dwFlags: flags, hwndTarget: target };
    let _ = unsafe { RegisterRawInputDevices(&[d], size_of::<RAWINPUTDEVICE>() as u32) };
}

thread_local! {
    /// How to read the reports of each touchpad.
    static KINDS: RefCell<HashMap<isize, Vec<u64>>> = Default::default();
}
/// Whether a finger is on it, going by what came with a `WM_INPUT`.
pub fn touched(l: isize) -> Option<bool> {
    unsafe {
        let (h, head) = (HRAWINPUT(l as _), size_of::<RAWINPUTHEADER>() as u32);
        let mut n = 0;
        GetRawInputData(h, RID_INPUT, None, &mut n, head);
        // As it has to be aligned for what is in it.
        let mut all = vec![0u64; (n as usize).div_ceil(8)];
        if n == 0 || GetRawInputData(h, RID_INPUT, Some(all.as_mut_ptr() as _), &mut n, head) != n {
            return None;
        }
        let r = &*(all.as_ptr() as *const RAWINPUT);
        if r.header.dwType != RIM_TYPEHID.0 {
            return None;
        }
        let (size, count) = (r.data.hid.dwSizeHid as usize, r.data.hid.dwCount as usize);
        let from = r.data.hid.bRawData.as_ptr() as usize - all.as_ptr() as usize;
        let bytes = std::slice::from_raw_parts_mut(all.as_mut_ptr() as *mut u8, n as usize);
        let last = bytes.get_mut(from + size * count.checked_sub(1)?..from + size * count)?;
        KINDS.with_borrow_mut(|k| {
            let kind = k.entry(r.header.hDevice.0 as isize).or_insert_with(|| {
                let mut n = 0;
                GetRawInputDeviceInfoW(Some(r.header.hDevice), RIDI_PREPARSEDDATA, None, &mut n);
                let mut v = vec![0u64; (n as usize).div_ceil(8)];
                GetRawInputDeviceInfoW(Some(r.header.hDevice), RIDI_PREPARSEDDATA, Some(v.as_mut_ptr() as _), &mut n);
                v
            });
            if kind.is_empty() {
                return None;
            }
            let (mut on, mut n) = ([0u16; 16], 16);
            let how = PHIDP_PREPARSED_DATA(kind.as_ptr() as isize);
            HidP_GetUsages(HidP_Input, DIGITIZER, None, on.as_mut_ptr(), &mut n, how, last).is_ok().then(|| on[..n as usize].contains(&TIP))
        })
    }
}
