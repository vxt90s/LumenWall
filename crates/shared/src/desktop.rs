use std::{
    io::Write,
    mem::size_of,
    os::windows::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
};

use anyhow::Context;
use serde::{Deserialize, Serialize};
use windows::{
    Win32::{
        Foundation::{LPARAM, RECT, WIN32_ERROR},
        Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW},
        System::Registry::{HKEY_CURRENT_USER, RegDeleteKeyValueW},
        UI::HiDpi::{
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
            GetDpiForMonitor, MDT_EFFECTIVE_DPI, SetProcessDpiAwarenessContext,
        },
    },
    core::{BOOL, w},
};

const RUN_KEY: windows::core::PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const TASK_NAME: &str = "\\LumenWall";
const APP_NAME: windows::core::PCWSTR = w!("LumenWall");
const LEGACY_APP_NAME: windows::core::PCWSTR = w!("LumenWall");

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Display {
    pub id: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub dpi: u32,
    pub primary: bool,
}

impl Display {
    pub fn label(&self) -> &str {
        self.id.rsplit('\\').next().unwrap_or(&self.id)
    }
}

pub fn dpi_awareness() {
    // SAFETY: Set DPI awareness before this process creates windows.
    unsafe {
        if SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2).is_err() {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE);
        }
    }
}

pub fn displays() -> Vec<Display> {
    unsafe extern "system" fn collect(
        monitor: HMONITOR,
        _: HDC,
        _: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        // SAFETY: EnumDisplayMonitors calls back with a live monitor and output vector.
        if unsafe { GetMonitorInfoW(monitor, &mut info.monitorInfo) }.as_bool() {
            let bounds = info.monitorInfo.rcMonitor;
            if bounds.right <= bounds.left || bounds.bottom <= bounds.top {
                return BOOL(1);
            }
            let (mut dx, mut dy) = (96, 96);
            let _ = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) };
            let name: Vec<_> = info
                .szDevice
                .into_iter()
                .take_while(|ch| *ch != 0)
                .collect();
            unsafe { &mut *(data.0 as *mut Vec<Display>) }.push(Display {
                id: String::from_utf16_lossy(&name),
                x: bounds.left,
                y: bounds.top,
                width: (bounds.right - bounds.left) as u32,
                height: (bounds.bottom - bounds.top) as u32,
                dpi: dx.max(96),
                primary: info.monitorInfo.dwFlags & 1 != 0,
            });
        }
        BOOL(1)
    }
    let mut displays = Vec::<Display>::new();
    // SAFETY: The callback ends before its output vector is dropped.
    let _ = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(collect),
            LPARAM(&mut displays as *mut _ as isize),
        )
    };
    displays.sort_by_key(|display| (!display.primary, display.x, display.y));
    displays
}

pub fn startup_enabled() -> bool {
    task_command(["/Query", "/TN", TASK_NAME]).is_ok_and(|output| output.status.success())
}

pub fn set_startup(exe: Option<&Path>) -> anyhow::Result<()> {
    if let Some(exe) = exe {
        let account = system_command("whoami.exe", ["/user", "/fo", "csv", "/nh"])?;
        let account = String::from_utf8_lossy(&account.stdout);
        let sid = account
            .trim()
            .rsplit(',')
            .next()
            .unwrap_or("")
            .trim_matches('"');
        anyhow::ensure!(
            sid.strip_prefix("S-1-").is_some_and(|id| {
                !id.is_empty() && id.chars().all(|c| c.is_ascii_digit() || c == '-')
            }),
            "Could not resolve the current Windows account for startup"
        );
        let validated_exe =
            crate::validate_local_file(exe, None).context("Invalid startup executable path")?;
        anyhow::ensure!(
            validated_exe
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("exe")),
            "Startup target must be an executable"
        );
        let exe = validated_exe
            .to_str()
            .context("Invalid startup executable path")?
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
            .replace('\'', "&apos;");
        let xml = format!(
            r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers><LogonTrigger><UserId>{sid}</UserId><Delay>PT20S</Delay></LogonTrigger></Triggers>
  <Principals><Principal id="User"><UserId>{sid}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>7</Priority>
  </Settings>
  <Actions Context="User"><Exec><Command>{exe}</Command></Exec></Actions>
</Task>"#
        );
        let mut task = tempfile::NamedTempFile::new()?;
        task.write_all(&[0xFF, 0xFE])?;
        let utf16: Vec<_> = xml.encode_utf16().flat_map(u16::to_le_bytes).collect();
        task.write_all(&utf16)?;
        task.flush()?;
        let task = task.into_temp_path();
        let path = task.to_str().context("Invalid task XML path")?;
        let output = task_command(["/Create", "/TN", TASK_NAME, "/XML", path, "/F"])?;
        if !output.status.success() {
            anyhow::bail!(
                "Could not register the LumenWall logon task: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        delete_startup_value(LEGACY_APP_NAME)?;
        delete_startup_value(APP_NAME)?;
    } else {
        if startup_enabled() {
            let output = task_command(["/Delete", "/TN", TASK_NAME, "/F"])?;
            if !output.status.success() {
                anyhow::bail!(
                    "Could not remove the LumenWall logon task: {}",
                    String::from_utf8_lossy(&output.stderr).trim()
                );
            }
        }
        delete_startup_value(APP_NAME)?;
        delete_startup_value(LEGACY_APP_NAME)?;
    }
    Ok(())
}

fn task_command<const N: usize>(args: [&str; N]) -> std::io::Result<std::process::Output> {
    system_command("schtasks.exe", args)
}

fn system_command<const N: usize>(
    name: &str,
    args: [&str; N],
) -> std::io::Result<std::process::Output> {
    let binary = crate::system_executable(name).map_err(std::io::Error::other)?;
    Command::new(binary)
        .args(args)
        .creation_flags(0x08000000)
        .stdin(Stdio::null())
        .output()
}

fn delete_startup_value(name: windows::core::PCWSTR) -> anyhow::Result<()> {
    // SAFETY: Deletes only the named startup value.
    let result = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, name) };
    if result != WIN32_ERROR(2) && result != WIN32_ERROR(3) {
        result.ok()?;
    }
    Ok(())
}
