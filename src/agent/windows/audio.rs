use super::{
    apps::{Apartment, ComObject, Unknown},
    control::{ActionLog, DesktopGrant, outcome},
};
use crate::agent::tools::{ToolCancellation, ToolError, ToolResult};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    ffi::c_void,
    hash::{DefaultHasher, Hash, Hasher},
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree},
    core::{GUID, HRESULT, PWSTR},
};

const ENUMERATOR: GUID = GUID::from_u128(0xbcde0395_e52f_467c_8e3d_c4579291692e);
const IID_ENUMERATOR: GUID = GUID::from_u128(0xa95664d2_9614_4f35_a746_de8db63617e6);
const IID_ENDPOINT_VOLUME: GUID = GUID::from_u128(0x5cdf2c82_841e_4546_9722_0cf74078229a);
const RENDER: i32 = 0;
const MULTIMEDIA: i32 = 1;
const NO_ENDPOINT: HRESULT = 0x80070490u32 as i32;

// Prefixes of the public mmdeviceapi.h and endpointvolume.h interfaces.
#[repr(C)]
struct Enumerator {
    unknown: Unknown,
    enumerate: unsafe extern "system" fn(*mut c_void, i32, u32, *mut *mut c_void) -> HRESULT,
    default_endpoint: unsafe extern "system" fn(*mut c_void, i32, i32, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
struct Device {
    unknown: Unknown,
    activate: unsafe extern "system" fn(
        *mut c_void,
        *const GUID,
        u32,
        *const c_void,
        *mut *mut c_void,
    ) -> HRESULT,
    open_properties: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> HRESULT,
    id: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
}

#[repr(C)]
struct Volume {
    unknown: Unknown,
    register: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
    unregister: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
    channels: unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT,
    set_db: unsafe extern "system" fn(*mut c_void, f32, *const GUID) -> HRESULT,
    set_scalar: unsafe extern "system" fn(*mut c_void, f32, *const GUID) -> HRESULT,
    get_db: unsafe extern "system" fn(*mut c_void, *mut f32) -> HRESULT,
    get_scalar: unsafe extern "system" fn(*mut c_void, *mut f32) -> HRESULT,
    set_channel_db: unsafe extern "system" fn(*mut c_void, u32, f32, *const GUID) -> HRESULT,
    set_channel_scalar: unsafe extern "system" fn(*mut c_void, u32, f32, *const GUID) -> HRESULT,
    get_channel_db: unsafe extern "system" fn(*mut c_void, u32, *mut f32) -> HRESULT,
    get_channel_scalar: unsafe extern "system" fn(*mut c_void, u32, *mut f32) -> HRESULT,
    set_mute: unsafe extern "system" fn(*mut c_void, i32, *const GUID) -> HRESULT,
    get_mute: unsafe extern "system" fn(*mut c_void, *mut i32) -> HRESULT,
}

struct Endpoint {
    id: Vec<u16>,
    volume: ComObject<Volume>,
}

impl Endpoint {
    fn open() -> ToolResult<Self> {
        let mut object = null_mut();
        let status = unsafe {
            CoCreateInstance(
                &ENUMERATOR,
                null_mut(),
                CLSCTX_ALL,
                &IID_ENUMERATOR,
                &mut object,
            )
        };
        let enumerator = ComObject::<Enumerator>::from_out(status, object).ok_or(
            ToolError::WindowsApi("Could not open the Windows audio endpoint enumerator."),
        )?;
        let mut object = null_mut();
        let status = unsafe {
            (enumerator.table().default_endpoint)(enumerator.raw(), RENDER, MULTIMEDIA, &mut object)
        };
        let device =
            ComObject::<Device>::from_out(status, object).ok_or(if status == NO_ENDPOINT {
                ToolError::Unsupported("Windows has no default multimedia playback endpoint.")
            } else {
                ToolError::WindowsApi("Could not open the default multimedia playback endpoint.")
            })?;
        let mut raw_id = null_mut();
        let status = unsafe { (device.table().id)(device.raw(), &mut raw_id) };
        let id = if status >= 0 && !raw_id.is_null() {
            (0..512)
                .find(|&len| unsafe { *raw_id.add(len) } == 0)
                .filter(|&len| len > 0)
                .map(|len| unsafe { std::slice::from_raw_parts(raw_id, len) }.to_vec())
        } else {
            None
        };
        unsafe { CoTaskMemFree(raw_id.cast()) };
        let id = id.ok_or(ToolError::WindowsApi(
            "Could not identify the default playback endpoint.",
        ))?;
        let mut object = null_mut();
        let status = unsafe {
            (device.table().activate)(
                device.raw(),
                &IID_ENDPOINT_VOLUME,
                CLSCTX_ALL,
                null(),
                &mut object,
            )
        };
        let volume = ComObject::<Volume>::from_out(status, object).ok_or(ToolError::WindowsApi(
            "Could not activate master volume control.",
        ))?;
        Ok(Self { id, volume })
    }

    fn alias(&self) -> String {
        let mut hash = DefaultHasher::new();
        self.id.hash(&mut hash);
        format!("playback-{:016x}", hash.finish())
    }

    fn state(&self) -> ToolResult<AudioState> {
        let (mut scalar, mut mute) = (0.0, 0);
        let ok = unsafe {
            (self.volume.table().get_scalar)(self.volume.raw(), &mut scalar) >= 0
                && (self.volume.table().get_mute)(self.volume.raw(), &mut mute) >= 0
        };
        if !ok || !(0.0..=1.0).contains(&scalar) {
            return Err(ToolError::WindowsApi(
                "Could not read master volume and mute state.",
            ));
        }
        Ok(AudioState {
            percent: scalar * 100.0,
            mute: mute != 0,
        })
    }
}

struct AudioState {
    percent: f32,
    mute: bool,
}

impl AudioState {
    fn observed(&self, endpoint_id: &str) -> Value {
        json!({"endpoint_id":endpoint_id,"endpoint":"default_multimedia_playback",
            "percent":(self.percent * 100.0).round() / 100.0,"muted":self.mute})
    }
}

pub(in crate::agent) fn read(cancel: &ToolCancellation) -> ToolResult<Value> {
    cancel.check()?;
    let _apartment = Apartment::start().ok_or(ToolError::WindowsApi(
        "Could not initialize Windows Core Audio.",
    ))?;
    let endpoint = Endpoint::open()?;
    Ok(endpoint.state()?.observed(&endpoint.alias()))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::agent) struct LevelArgs {
    pub endpoint_id: String,
    pub percent: f32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::agent) struct MuteArgs {
    pub endpoint_id: String,
    pub muted: bool,
}

#[derive(Clone, Copy)]
pub(in crate::agent) enum Change {
    Level(f32),
    Mute(bool),
}

impl Change {
    fn matches(self, state: &AudioState) -> bool {
        match self {
            Self::Level(percent) => (state.percent - percent).abs() <= 0.5,
            Self::Mute(muted) => state.mute == muted,
        }
    }

    fn valid(self) -> bool {
        match self {
            Self::Level(percent) => (0.0..=100.0).contains(&percent),
            Self::Mute(_) => true,
        }
    }

    fn disruptive(self, before: &AudioState) -> bool {
        match self {
            Self::Level(level) => {
                level - before.percent > 15.0 || (level > 75.0 && level > before.percent)
            }
            Self::Mute(false) => before.percent > 50.0,
            Self::Mute(true) => false,
        }
    }
}

pub(in crate::agent) fn set(
    endpoint_id: &str,
    change: Change,
    name: &'static str,
    grant: &DesktopGrant,
    log: &ActionLog,
    cancel: &ToolCancellation,
) -> ToolResult<Value> {
    if !change.valid() {
        return Err(ToolError::Invalid(
            "Use a finite master volume percentage between 0 and 100.",
        ));
    }
    cancel.check()?;
    let _apartment = Apartment::start().ok_or(ToolError::WindowsApi(
        "Could not initialize Windows Core Audio.",
    ))?;
    let endpoint = Endpoint::open()?;
    if endpoint.alias() != endpoint_id {
        return Err(ToolError::StaleTarget);
    }
    let before = endpoint.state()?;
    let request = match change {
        Change::Level(percent) => json!({"endpoint_id":endpoint_id,"percent":percent}),
        Change::Mute(muted) => json!({"endpoint_id":endpoint_id,"muted":muted}),
    };
    if change.matches(&before) {
        return Ok(
            json!({"action":name,"validated_request":request,"permission":"granted",
            "attempted":false,"outcome":"already_satisfied","observed":before.observed(endpoint_id)}),
        );
    }
    let confirmed = change.disruptive(&before);
    if confirmed {
        let operation = match change {
            Change::Level(percent) => format!("Set master playback volume to {percent}%"),
            Change::Mute(_) => format!("Unmute master playback at {:.1}%", before.percent),
        };
        grant.confirm(format!("{operation} on {endpoint_id}"), cancel)?;
    }
    let current = Endpoint::open()?;
    if current.id != endpoint.id {
        return Err(ToolError::StaleTarget);
    }
    let state = current.state()?;
    if change.disruptive(&state)
        && (!confirmed
            || (matches!(change, Change::Mute(false)) && state.percent > before.percent + 0.5))
    {
        return Err(ToolError::StaleTarget);
    }
    log.admit(name, &request, cancel)?;
    let accepted = unsafe {
        match change {
            Change::Level(percent) => {
                (current.volume.table().set_scalar)(current.volume.raw(), percent / 100.0, null())
            }
            Change::Mute(muted) => {
                (current.volume.table().set_mute)(current.volume.raw(), i32::from(muted), null())
            }
        }
    } >= 0;
    let observed = current.state().ok();
    let still_default = Endpoint::open().is_ok_and(|active| active.id == current.id);
    let status = match (&observed, accepted, still_default) {
        (Some(state), true, true) if change.matches(state) => "verified",
        (_, false, _) => "failed",
        (_, true, _) if cancel.check().is_err() => "cancelled_unknown",
        (Some(_), true, true) => "partial",
        _ => "unknown",
    };
    log.record(name, status);
    Ok(outcome(
        name,
        request,
        accepted,
        status,
        json!({
            "still_default":still_default,"state":observed.map(|value| value.observed(endpoint_id))
        }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_bounds_and_verified_readback_distinguish_volume_and_mute() {
        let current = AudioState {
            percent: 65.0,
            mute: true,
        };
        assert!(!Change::Level(f32::NAN).valid());
        assert!(!Change::Level(101.0).valid());
        assert!(Change::Level(100.0).valid());
        assert!(!Change::Level(63.0).matches(&current));
        assert!(Change::Level(65.3).matches(&current));
        assert!(Change::Mute(true).matches(&current));
        assert!(!Change::Mute(false).matches(&current));
        assert!(Change::Mute(false).disruptive(&current));
        assert!(Change::Level(81.0).disruptive(&current));
        assert!(!Change::Level(55.0).disruptive(&current));
    }

    #[test]
    #[ignore = "requires an active multimedia playback endpoint"]
    fn windows_reads_real_default_playback_without_modifying_it() {
        let result = read(&ToolCancellation::default()).unwrap();
        assert!(
            result["endpoint_id"]
                .as_str()
                .unwrap()
                .starts_with("playback-")
        );
        assert!((0.0..=100.0).contains(&result["percent"].as_f64().unwrap()));
        assert!(result["muted"].is_boolean());
    }
}
