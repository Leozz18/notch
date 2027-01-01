//! Volume generale di Windows. Segue da solo il dispositivo predefinito.

use crate::{Event, Ui};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;
use windows::core::{PCWSTR, Result, implement};

#[implement(IAudioEndpointVolumeCallback)]
struct OnVolume(Ui);

impl IAudioEndpointVolumeCallback_Impl for OnVolume_Impl {
    fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        self.0.send(Event::Volume);
        Ok(())
    }
}

#[implement(IMMNotificationClient)]
struct OnDevice(Ui);

impl IMMNotificationClient_Impl for OnDevice_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _: &PCWSTR) -> Result<()> {
        if flow == eRender && role == eMultimedia {
            self.0.send(Event::AudioDevice);
        }
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

pub struct Volume {
    devices: IMMDeviceEnumerator,
    current: Option<(IAudioEndpointVolume, IAudioEndpointVolumeCallback)>,
    ui: Ui,
}

impl Volume {
    pub fn new(ui: Ui) -> Result<Self> {
        unsafe {
            let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let watch: IMMNotificationClient = OnDevice(ui.clone()).into();
            devices.RegisterEndpointNotificationCallback(&watch)?;
            // Resta registrato per tutta la vita del programma.
            std::mem::forget(watch);
            let mut v = Self { devices, current: None, ui };
            v.rebind();
            Ok(v)
        }
    }

    pub fn rebind(&mut self) {
        unsafe {
            if let Some((v, cb)) = self.current.take() {
                let _ = v.UnregisterControlChangeNotify(&cb);
            }
            self.current = (|| -> Result<_> {
                let dev = self.devices.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
                let v: IAudioEndpointVolume = dev.Activate(CLSCTX_ALL, None)?;
                let cb: IAudioEndpointVolumeCallback = OnVolume(self.ui.clone()).into();
                v.RegisterControlChangeNotify(&cb)?;
                Ok((v, cb))
            })()
            .ok();
        }
    }

    /// Volume scelto e muto.
    pub fn get(&self) -> (f32, bool) {
        self.current.as_ref().map_or((0.0, false), |(v, _)| unsafe {
            (v.GetMasterVolumeLevelScalar().unwrap_or(0.0), v.GetMute().is_ok_and(|m| m.as_bool()))
        })
    }

    pub fn mute(&self, on: bool) {
        if let Some((v, _)) = &self.current {
            let _ = unsafe { v.SetMute(on, std::ptr::null()) };
        }
    }

    pub fn set(&self, x: f32) {
        if let Some((v, _)) = &self.current {
            unsafe {
                let _ = v.SetMasterVolumeLevelScalar(x.clamp(0.0, 1.0), std::ptr::null());
                if x > 0.0 {
                    let _ = v.SetMute(false, std::ptr::null());
                }
            }
        }
    }
}
