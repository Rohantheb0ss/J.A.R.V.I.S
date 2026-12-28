//! Small RAII bindings for the Windows SDK's documented UI Automation interfaces.
use crate::agent::tools::{ToolError, ToolResult};
use std::{
    ffi::c_void,
    ptr::{NonNull, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::{HWND, RECT, SysFreeString, SysStringLen},
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
                CoUninitialize, SAFEARRAY,
            },
            Ole::{
                SafeArrayDestroy, SafeArrayGetDim, SafeArrayGetElement, SafeArrayGetLBound,
                SafeArrayGetUBound,
            },
        },
    },
    core::{BSTR, GUID, HRESULT},
};

const UI_AUTOMATION: GUID = GUID::from_u128(0xe22ad333_b25f_460c_83d0_0581107395c9);
const CLIENT: GUID = GUID::from_u128(0x34723aff_0c9d_49d0_9896_7ab52df8cd8a);

#[derive(Clone, Copy)]
pub(in crate::agent) enum Pattern {
    Invoke,
    Value,
    Toggle,
    Select,
    Expand,
    Scroll,
}

impl Pattern {
    const fn interface(self) -> (i32, GUID) {
        match self {
            Self::Invoke => (
                10000,
                GUID::from_u128(0xfb377fbe_8ea6_46d5_9c73_6499642d3059),
            ),
            Self::Value => (
                10002,
                GUID::from_u128(0xa94cd8b1_0844_4cd6_9d2d_640537ab39e9),
            ),
            Self::Toggle => (
                10015,
                GUID::from_u128(0x94cf8058_9b8d_4ab9_8bfd_4cd0a33c8c70),
            ),
            Self::Select => (
                10010,
                GUID::from_u128(0xa8efa66a_0fda_421a_9194_38021f3578ea),
            ),
            Self::Expand => (
                10005,
                GUID::from_u128(0x619be086_1f4e_4ee4_bafa_210128738730),
            ),
            Self::Scroll => (
                10004,
                GUID::from_u128(0x88f4d42a_e881_459d_a77c_73bbbb7e02dc),
            ),
        }
    }
}

// Indices are those of the SDK's C vtables in UIAutomationClient.h. Interface
// acquisition always uses the corresponding IID, never a caller-supplied type.
macro_rules! entry {
    ($object:expr, $slot:expr, $ty:ty) => {{
        let object = $object.0.as_ptr();
        let vtable = *object.cast::<*const *const c_void>();
        std::mem::transmute::<*const c_void, $ty>(*vtable.add($slot))
    }};
}

pub(in crate::agent) struct Object(NonNull<c_void>);

impl Object {
    fn query(raw: *mut c_void, status: HRESULT) -> ToolResult<Option<Self>> {
        checked(status)?;
        Ok(NonNull::new(raw).map(Self))
    }

    fn get<T: Default>(&self, index: usize) -> ToolResult<T> {
        let mut out = T::default();
        let status = unsafe {
            entry!(self, index, unsafe extern "system" fn(_, *mut T) -> HRESULT)(
                self.0.as_ptr(),
                &mut out,
            )
        };
        checked(status)?;
        Ok(out)
    }

    fn put_i32(&self, index: usize, value: i32) -> ToolResult<()> {
        checked(unsafe {
            entry!(self, index, unsafe extern "system" fn(_, i32) -> HRESULT)(
                self.0.as_ptr(),
                value,
            )
        })
    }

    pub(in crate::agent) fn command(&self, index: usize) -> ToolResult<()> {
        checked(unsafe {
            entry!(self, index, unsafe extern "system" fn(_) -> HRESULT)(self.0.as_ptr())
        })
    }

    pub(in crate::agent) fn text(&self, index: usize, max: usize) -> ToolResult<String> {
        let value: BSTR = self.get(index)?;
        if value.is_null() {
            return Ok(String::new());
        }
        let count = (unsafe { SysStringLen(value) } as usize).min(max);
        let text = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(value, count) });
        unsafe { SysFreeString(value) };
        Ok(text)
    }

    pub(in crate::agent) fn state(&self, slot: usize) -> ToolResult<i32> {
        self.get(slot)
    }

    pub(in crate::agent) fn set_value(&self, value: &str) -> ToolResult<()> {
        let wide: Vec<_> = value.encode_utf16().chain([0]).collect();
        checked(unsafe {
            entry!(self, 3, unsafe extern "system" fn(_, *const u16) -> HRESULT)(
                self.0.as_ptr(),
                wide.as_ptr(),
            )
        })
    }

    pub(super) fn scroll(&self, amount: i32) -> ToolResult<()> {
        self.scroll_by(2, amount)
    }

    pub(in crate::agent) fn scroll_by(&self, horizontal: i32, vertical: i32) -> ToolResult<()> {
        checked(unsafe {
            entry!(self, 3, unsafe extern "system" fn(_, i32, i32) -> HRESULT)(
                self.0.as_ptr(),
                horizontal,
                vertical,
            )
        })
    }

    pub(super) fn percent(&self) -> ToolResult<f64> {
        self.scroll_position(false)
    }

    pub(in crate::agent) fn scroll_position(&self, horizontal: bool) -> ToolResult<f64> {
        self.get(if horizontal { 5 } else { 6 })
    }

    pub(super) fn pattern(&self, pattern: Pattern) -> Option<Self> {
        self.query_pattern(pattern).ok().flatten()
    }

    pub(in crate::agent) fn query_pattern(&self, pattern: Pattern) -> ToolResult<Option<Self>> {
        let (id, iid) = pattern.interface();
        let mut ptr = null_mut();
        let status = unsafe {
            // IUIAutomationElement::GetCurrentPatternAs
            entry!(
                self,
                14,
                unsafe extern "system" fn(_, i32, *const GUID, *mut *mut c_void) -> HRESULT
            )(self.0.as_ptr(), id, &iid, &mut ptr)
        };
        if matches!(status as u32, 0x80004002 | 0x80040204) {
            return Ok(None);
        }
        Self::query(ptr, status)
    }

    pub(in crate::agent) fn handle(&self) -> ToolResult<HWND> {
        self.get(36)
    }
    pub(in crate::agent) fn pid(&self) -> ToolResult<i32> {
        self.get(20)
    }
    pub(in crate::agent) fn role(&self) -> ToolResult<i32> {
        self.get(21)
    }
    pub(in crate::agent) fn name(&self) -> ToolResult<String> {
        self.text(23, 150)
    }
    pub(in crate::agent) fn automation_id(&self) -> ToolResult<String> {
        self.text(29, 96)
    }
    pub(in crate::agent) fn is_control(&self) -> ToolResult<bool> {
        self.state(33).map(|value| value != 0)
    }
    pub(in crate::agent) fn focused(&self) -> ToolResult<bool> {
        self.state(26).map(|v| v != 0)
    }
    pub(in crate::agent) fn enabled(&self) -> ToolResult<bool> {
        self.state(28).map(|v| v != 0)
    }
    pub(in crate::agent) fn password(&self) -> ToolResult<bool> {
        self.state(35).map(|v| v != 0)
    }
    pub(in crate::agent) fn offscreen(&self) -> ToolResult<bool> {
        self.state(38).map(|v| v != 0)
    }
    pub(in crate::agent) fn bounds(&self) -> ToolResult<RECT> {
        self.get(43)
    }

    pub(in crate::agent) fn runtime_id(&self) -> ToolResult<Vec<i32>> {
        let array: *mut SAFEARRAY = self.get(4)?;
        if array.is_null() {
            return Err(ToolError::StaleTarget);
        }
        let result = (|| {
            if unsafe { SafeArrayGetDim(array) } != 1 {
                return Err(ToolError::StaleTarget);
            }
            let mut lower = 0i32;
            let mut upper = 0i32;
            checked(unsafe { SafeArrayGetLBound(array, 1, &mut lower) })?;
            checked(unsafe { SafeArrayGetUBound(array, 1, &mut upper) })?;
            if upper < lower || upper.saturating_sub(lower) >= 32 {
                return Err(ToolError::StaleTarget);
            }
            (lower..=upper)
                .map(|index| {
                    let mut element = 0;
                    checked(unsafe {
                        SafeArrayGetElement(array, &index, (&raw mut element).cast())
                    })?;
                    Ok(element)
                })
                .collect()
        })();
        unsafe { SafeArrayDestroy(array) };
        result
    }

    pub(in crate::agent) fn neighbor(
        &self,
        element: &Self,
        child: bool,
    ) -> ToolResult<Option<Self>> {
        let mut ptr = null_mut();
        let index = if child { 4 } else { 6 };
        let status = unsafe {
            entry!(
                self,
                index,
                unsafe extern "system" fn(_, *mut c_void, *mut *mut c_void) -> HRESULT
            )(self.0.as_ptr(), element.0.as_ptr(), &mut ptr)
        };
        Self::query(ptr, status)
    }
}

impl Drop for Object {
    fn drop(&mut self) {
        unsafe { entry!(self, 2, unsafe extern "system" fn(_) -> u32)(self.0.as_ptr()) };
    }
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

pub(in crate::agent) struct Client {
    object: Object,
    _apartment: Apartment,
}

impl Client {
    pub(in crate::agent) fn open() -> ToolResult<Self> {
        checked(unsafe { CoInitializeEx(null_mut(), COINIT_MULTITHREADED as u32) })?;
        let apartment = Apartment;
        let mut ptr = null_mut();
        let status = unsafe {
            CoCreateInstance(
                &UI_AUTOMATION,
                null_mut(),
                CLSCTX_INPROC_SERVER,
                &CLIENT,
                &mut ptr,
            )
        };
        let object = Object::query(ptr, status)?
            .ok_or(ToolError::WindowsApi("UI Automation returned no client."))?;
        object.put_i32(59, 0)?; // AutoSetFocus
        object.put_i32(61, 500)?; // ConnectionTimeout
        object.put_i32(63, 500)?; // TransactionTimeout
        Ok(Self {
            object,
            _apartment: apartment,
        })
    }

    pub(in crate::agent) fn window(&self, hwnd: HWND) -> ToolResult<Object> {
        let object = &self.object;
        let mut ptr = null_mut();
        let status = unsafe {
            entry!(
                object,
                6,
                unsafe extern "system" fn(_, HWND, *mut *mut c_void) -> HRESULT
            )(object.0.as_ptr(), hwnd, &mut ptr)
        };
        Object::query(ptr, status)?.ok_or(ToolError::StaleTarget)
    }

    #[cfg(feature = "desktop")]
    pub(in crate::agent) fn point(
        &self,
        point: windows_sys::Win32::Foundation::POINT,
    ) -> ToolResult<Object> {
        use windows_sys::Win32::Foundation::POINT;
        let object = &self.object;
        let mut ptr = null_mut();
        // IUIAutomation::ElementFromPoint, immediately after ElementFromHandle.
        let status = unsafe {
            entry!(
                object,
                7,
                unsafe extern "system" fn(_, POINT, *mut *mut c_void) -> HRESULT
            )(object.0.as_ptr(), point, &mut ptr)
        };
        Object::query(ptr, status)?.ok_or(ToolError::StaleTarget)
    }

    pub(in crate::agent) fn walker(&self) -> ToolResult<Object> {
        self.view_walker(14)
    }

    // Query the provider, independently of the depth and node budget used for
    // conversational metadata. Do not retrieve any matching field's value.
    pub(in crate::agent) fn has_password(&self, root: &Object) -> ToolResult<bool> {
        use windows_sys::Win32::System::Variant::{VARIANT, VT_BOOL};
        let mut value = VARIANT::default();
        let client = &self.object;
        let mut condition = null_mut();
        let status = unsafe {
            value.Anonymous.Anonymous.vt = VT_BOOL;
            value.Anonymous.Anonymous.Anonymous.boolVal = -1;
            // CreatePropertyCondition(UIA_IsPasswordPropertyId, VARIANT_TRUE)
            entry!(
                client,
                23,
                unsafe extern "system" fn(_, i32, VARIANT, *mut *mut c_void) -> HRESULT
            )(client.0.as_ptr(), 30019, value, &mut condition)
        };
        let condition = Object::query(condition, status)?.ok_or(ToolError::StaleTarget)?;
        let mut found = null_mut();
        let status = unsafe {
            // IUIAutomationElement::FindFirst(TreeScope_Subtree, ...)
            entry!(
                root,
                5,
                unsafe extern "system" fn(_, i32, *mut c_void, *mut *mut c_void) -> HRESULT
            )(root.0.as_ptr(), 7, condition.0.as_ptr(), &mut found)
        };
        Ok(Object::query(found, status)?.is_some())
    }

    pub(in crate::agent) fn raw_walker(&self) -> ToolResult<Object> {
        self.view_walker(16)
    }

    fn view_walker(&self, slot: usize) -> ToolResult<Object> {
        Object::query(self.object.get(slot)?, 0)?.ok_or(ToolError::WindowsApi(
            "UI Automation returned no tree walker.",
        ))
    }
}

fn checked(status: HRESULT) -> ToolResult<()> {
    if status == 0x80040201_u32 as i32 {
        Err(ToolError::StaleTarget)
    } else if status == 0x80131505_u32 as i32 || status == 0x800705B4_u32 as i32 {
        Err(ToolError::Timeout)
    } else if status < 0 {
        Err(ToolError::WindowsStatus(
            "UI Automation call failed",
            status,
        ))
    } else {
        Ok(())
    }
}
