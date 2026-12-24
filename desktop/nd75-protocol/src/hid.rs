//! hidapi transport. Opens the control (0xFF13/0x01) and screen (0xFF68/0x61)
//! interfaces of 36b5:2ba7, matching usage page AND usage.
use crate::commands::{
    CONTROL_USAGE, CONTROL_USAGE_PAGE, PRODUCT_ID, SCREEN_USAGE, SCREEN_USAGE_PAGE, VENDOR_ID,
};
use crate::{Error, Packet, Result, Transport};
use hidapi::{DeviceInfo, HidApi, HidDevice, HidError};
use std::time::Duration;

/// One open HID interface.
pub struct HidTransport {
    dev: HidDevice,
}

fn map_err(e: HidError) -> Error {
    let msg = e.to_string();
    let lower = msg.to_lowercase();
    if lower.contains("permission denied")
        || lower.contains("eacces")
        || lower.contains("not permitted")
    {
        Error::Permission
    } else {
        Error::Io(msg)
    }
}

impl Transport for HidTransport {
    fn send_feature(&mut self, data: &Packet) -> Result<()> {
        let mut buf = [0u8; 65];
        buf[1..].copy_from_slice(data);
        self.dev.send_feature_report(&buf).map_err(map_err)
    }

    fn receive_feature(&mut self) -> Result<Packet> {
        let mut buf = [0u8; 65];
        let n = self.dev.get_feature_report(&mut buf).map_err(map_err)?;
        if n < 65 {
            return Err(Error::Unexpected(format!(
                "short feature report: {n} bytes"
            )));
        }
        let mut p = [0u8; 64];
        p.copy_from_slice(&buf[1..65]);
        Ok(p)
    }

    fn send_output(&mut self, data: &[u8]) -> Result<()> {
        let mut buf = Vec::with_capacity(data.len() + 1);
        buf.push(0);
        buf.extend_from_slice(data);
        self.dev.write(&buf).map(|_| ()).map_err(map_err)
    }

    fn read_input(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>> {
        let mut buf = vec![0u8; 4096];
        let ms = timeout.as_millis().min(i32::MAX as u128) as i32;
        let n = self.dev.read_timeout(&mut buf, ms).map_err(map_err)?;
        if n == 0 {
            return Ok(None);
        }
        buf.truncate(n);
        Ok(Some(buf))
    }
}

pub(crate) fn open(info: &DeviceInfo, api: &HidApi) -> Result<Box<dyn Transport>> {
    let dev = info.open_device(api).map_err(map_err)?;
    Ok(Box::new(HidTransport { dev }))
}

fn pick<'a>(infos: &[&'a DeviceInfo], page: u16, usage: u16) -> Option<&'a DeviceInfo> {
    infos
        .iter()
        .copied()
        .find(|d| d.usage_page() == page && d.usage() == usage)
        .or_else(|| infos.iter().copied().find(|d| d.usage_page() == page))
}

/// Whether an ND75 shows up on the USB bus right now.
pub fn is_present() -> bool {
    HidApi::new()
        .map(|api| {
            api.device_list()
                .any(|d| d.vendor_id() == VENDOR_ID && d.product_id() == PRODUCT_ID)
        })
        .unwrap_or(false)
}

/// (control, screen if found).
#[allow(clippy::type_complexity)]
pub fn open_nd75() -> crate::Result<(Box<dyn Transport>, Option<Box<dyn Transport>>)> {
    let api = HidApi::new().map_err(map_err)?;
    let infos: Vec<&DeviceInfo> = api
        .device_list()
        .filter(|d| d.vendor_id() == VENDOR_ID && d.product_id() == PRODUCT_ID)
        .collect();
    let control_info = pick(&infos, CONTROL_USAGE_PAGE, CONTROL_USAGE).ok_or(Error::NotFound)?;
    let control = control_info.open_device(&api).map_err(map_err)?;
    let screen = match pick(&infos, SCREEN_USAGE_PAGE, SCREEN_USAGE) {
        Some(info) => info.open_device(&api).ok(),
        None => None,
    };
    Ok((
        Box::new(HidTransport { dev: control }),
        screen.map(|dev| Box::new(HidTransport { dev }) as Box<dyn Transport>),
    ))
}
