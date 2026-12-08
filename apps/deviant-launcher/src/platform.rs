use std::ffi::{OsString, c_void};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::ptr;

use anyhow::{Result, bail, ensure};
use serde::Deserialize;
use windows::Win32::{
    Networking::WinHttp::*,
    Storage::FileSystem::GetDiskFreeSpaceExW,
    System::{Com::*, Registry::*},
    UI::{Shell::*, WindowsAndMessaging::*},
};
use windows::core::{HRESULT, PCWSTR, w};

pub fn game_lock() -> Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    let local = std::env::var_os("LOCALAPPDATA")
        .ok_or_else(|| anyhow::anyhow!("LOCALAPPDATA is unavailable"))?;
    let root = PathBuf::from(local).join("deVIant Launcher");
    std::fs::create_dir_all(&root)?;
    std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .share_mode(0)
        .open(root.join("game-active.lock"))
        .map_err(|error| anyhow::anyhow!("could not lock the game session: {error}"))
}

pub struct ChildGroup(windows::Win32::Foundation::HANDLE);

impl ChildGroup {
    pub fn attach(child: &std::process::Child) -> Result<Self> {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::{Foundation::HANDLE, System::JobObjects::*};
        // SAFETY: the job owns the handle and the spawned process is still open.
        unsafe {
            let group = Self(CreateJobObjectW(None, PCWSTR::null())?);
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                group.0,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as u32,
            )?;
            AssignProcessToJobObject(group.0, HANDLE(child.as_raw_handle()))?;
            Ok(group)
        }
    }

    pub fn cancel(&self) -> Result<()> {
        // SAFETY: only this job's processes can be terminated by the live handle.
        unsafe {
            windows::Win32::System::JobObjects::TerminateJobObject(self.0, 1223)?;
        }
        Ok(())
    }
}

impl Drop for ChildGroup {
    fn drop(&mut self) {
        // SAFETY: the instance owns this handle.
        let _ = unsafe { windows::Win32::Foundation::CloseHandle(self.0) };
    }
}

pub struct Volume {
    pub root: PathBuf,
    pub free: u64,
    pub system: bool,
}

pub fn local_date(time: std::time::SystemTime) -> String {
    use windows::Win32::{
        Foundation::{FILETIME, SYSTEMTIME},
        System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime},
    };
    let Ok(unix) = time.duration_since(std::time::UNIX_EPOCH) else {
        return "—".into();
    };
    let ticks =
        (unix.as_secs() + 11_644_473_600) * 10_000_000 + u64::from(unix.subsec_nanos()) / 100;
    let file_time = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut utc = SYSTEMTIME::default();
    let mut local = SYSTEMTIME::default();
    // SAFETY: all input and output structures are initialized and kept alive.
    unsafe {
        if FileTimeToSystemTime(&file_time, &mut utc).is_err() {
            return "—".into();
        }
        if SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).is_err() {
            local = utc;
        }
    }
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        local.wYear, local.wMonth, local.wDay, local.wHour, local.wMinute
    )
}

pub fn fixed_volumes() -> Vec<Volume> {
    use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    use windows::Win32::System::WindowsProgramming::DRIVE_FIXED;
    let system = std::env::var("SystemDrive").unwrap_or_default();
    // SAFETY: this is a parameterless legacy volume query.
    let mask = unsafe { GetLogicalDrives() };
    (b'A'..=b'Z')
        .filter_map(|letter| {
            let wide = [u16::from(letter), 58, 92, 0];
            // SAFETY: wide is the NUL-terminated drive root.
            if mask & (1 << (letter - b'A')) == 0
                || unsafe { GetDriveTypeW(PCWSTR(wide.as_ptr())) } != DRIVE_FIXED
            {
                return None;
            }
            let root = PathBuf::from(OsString::from_wide(&wide[..3]));
            Some(Volume {
                free: free_space(&root).ok()?,
                system: root.to_string_lossy()[..2].eq_ignore_ascii_case(&system),
                root,
            })
        })
        .collect()
}

pub struct SystemInfo {
    pub cores: Option<usize>,
    pub threads: u32,
    pub memory: Option<(u64, u64)>,
}

pub fn system_info() -> SystemInfo {
    use windows::Win32::System::{
        SystemInformation::*,
        Threading::{ALL_PROCESSOR_GROUPS, GetActiveProcessorCount},
    };
    let mut ram = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    let mut length = 0u32;
    // SAFETY: both queries take a writable buffer or count with the documented structure.
    unsafe {
        let memory = GlobalMemoryStatusEx(&mut ram)
            .ok()
            .map(|()| (ram.ullTotalPhys, ram.ullAvailPhys));
        let _ = GetLogicalProcessorInformationEx(RelationProcessorCore, None, &mut length);
        let mut words = vec![0u64; (length as usize).div_ceil(8)];
        let cores = (!words.is_empty())
            .then(|| {
                GetLogicalProcessorInformationEx(
                    RelationProcessorCore,
                    Some(words.as_mut_ptr().cast()),
                    &mut length,
                )
                .ok()?;
                let bytes =
                    std::slice::from_raw_parts(words.as_ptr().cast::<u8>(), length as usize);
                let size_offset =
                    std::mem::offset_of!(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX, Size);
                let mut cursor = 0;
                let mut cores = 0;
                while cursor < bytes.len() {
                    let at = cursor + size_offset;
                    let size = u32::from_ne_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize;
                    if size < size_offset + 4 || cursor + size > bytes.len() {
                        return None;
                    }
                    cursor += size;
                    cores += 1;
                }
                Some(cores)
            })
            .flatten();
        SystemInfo {
            cores,
            threads: GetActiveProcessorCount(ALL_PROCESSOR_GROUPS),
            memory,
        }
    }
}

pub const REPOSITORY: &str = "https://github.com/DanShag/deVIant";
pub const RELEASES: &str = "https://github.com/DanShag/deVIant/releases";

pub fn free_space(path: &Path) -> Result<u64> {
    let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut available = 0;
    // SAFETY: the name is NUL terminated and the output is a writable u64.
    unsafe { GetDiskFreeSpaceExW(PCWSTR(path.as_ptr()), Some(&mut available), None, None)? };
    Ok(available)
}

pub fn cpu() -> Option<String> {
    let mut name = [0u16; 256];
    let mut bytes = size_of_val(&name) as u32;
    // SAFETY: the registry API writes at most the supplied buffer size.
    unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0"),
            w!("ProcessorNameString"),
            RRF_RT_REG_SZ,
            None,
            Some(name.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
        .ok()
        .ok()?;
    }
    Some(
        String::from_utf16_lossy(name.split(|&v| v == 0).next()?)
            .trim()
            .to_owned(),
    )
}

pub fn alert(message: &str) {
    let message: Vec<u16> = message.encode_utf16().chain([0]).collect();
    // SAFETY: the message and title are live NUL-terminated strings.
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(message.as_ptr()),
            w!("deVIant Launcher"),
            MB_OK | MB_ICONERROR,
        );
    }
}

#[derive(Clone, Copy)]
pub enum Dialog {
    Directory,
    Executable,
    Report,
}

pub fn pick(kind: Dialog, owner: isize) -> Result<Option<PathBuf>> {
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            // SAFETY: this guard exists only after successful STA initialization.
            unsafe { CoUninitialize() };
        }
    }
    // SAFETY: initialization and the modal file dialog run on the same thread.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok()?;
        let _apartment = Apartment;
        let dialog: IFileDialog = CoCreateInstance(
            if matches!(kind, Dialog::Report) {
                &FileSaveDialog
            } else {
                &FileOpenDialog
            },
            None,
            CLSCTX_INPROC_SERVER,
        )?;
        let common = FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR | FOS_PATHMUSTEXIST;
        match kind {
            Dialog::Directory => dialog.SetOptions(common | FOS_PICKFOLDERS)?,
            Dialog::Executable => dialog.SetOptions(common | FOS_FILEMUSTEXIST)?,
            Dialog::Report => {
                dialog.SetOptions(common | FOS_OVERWRITEPROMPT)?;
                dialog.SetFileName(w!("deviant-diagnostics.txt"))?;
                dialog.SetDefaultExtension(w!("txt"))?;
            }
        }
        let owner = (owner != 0).then_some(windows::Win32::Foundation::HWND(owner as *mut c_void));
        if let Err(error) = dialog.Show(owner) {
            if error.code() == HRESULT::from_win32(1223) {
                return Ok(None);
            }
            return Err(error.into());
        }
        let path = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let result = PathBuf::from(OsString::from_wide(path.as_wide()));
        CoTaskMemFree(Some(path.0.cast()));
        Ok(Some(result))
    }
}

pub fn open_folder(path: &Path) -> Result<()> {
    ensure!(path.is_dir(), "folder does not exist: {}", path.display());
    let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: all arguments are valid for the duration of ShellExecuteW.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(path.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    ensure!(
        result.0 as usize > 32,
        "Explorer could not open the folder (code {})",
        result.0 as usize
    );
    Ok(())
}

#[derive(Deserialize)]
struct GitHubRelease {
    tag_name: String,
    prerelease: bool,
    draft: bool,
}

pub struct Release {
    pub tag: String,
    pub prerelease: bool,
    pub newer: Option<bool>,
}

pub fn check_releases() -> Result<Option<Release>> {
    struct Internet(*mut c_void);
    impl Internet {
        fn new(raw: *mut c_void) -> Result<Self> {
            if raw.is_null() {
                return Err(std::io::Error::last_os_error().into());
            }
            Ok(Self(raw))
        }
    }
    impl Drop for Internet {
        fn drop(&mut self) {
            // SAFETY: each guard owns exactly one live WinHTTP handle.
            let _ = unsafe { WinHttpCloseHandle(self.0) };
        }
    }

    // SAFETY: all WinHTTP handles are kept live and buffers match the supplied sizes.
    let body = unsafe {
        let session = Internet::new(WinHttpOpen(
            w!("deVIant Launcher"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            None,
            None,
            0,
        ))?;
        WinHttpSetTimeouts(session.0, 5_000, 5_000, 5_000, 5_000)?;
        let connection = Internet::new(WinHttpConnect(session.0, w!("api.github.com"), 443, 0))?;
        let request = Internet::new(WinHttpOpenRequest(
            connection.0,
            w!("GET"),
            w!("/repos/DanShag/deVIant/releases?per_page=5"),
            None,
            None,
            ptr::null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        let features =
            (WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION)
                .to_ne_bytes();
        WinHttpSetOption(
            Some(request.0),
            WINHTTP_OPTION_DISABLE_FEATURE,
            Some(&features),
        )?;
        let headers: Vec<u16> = "Accept: application/vnd.github+json\r\n"
            .encode_utf16()
            .collect();
        WinHttpSendRequest(request.0, Some(&headers), None, 0, 0, 0)?;
        WinHttpReceiveResponse(request.0, ptr::null_mut())?;
        let mut status = 0u32;
        let mut size = size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            None,
            Some((&raw mut status).cast()),
            &mut size,
            ptr::null_mut(),
        )?;
        ensure!(status == 200, "GitHub Releases returned HTTP {status}");
        let mut body = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            let mut size = 0;
            WinHttpReadData(
                request.0,
                chunk.as_mut_ptr().cast(),
                chunk.len() as u32,
                &mut size,
            )?;
            if size == 0 {
                break;
            }
            if body.len() + size as usize > 1024 * 1024 {
                bail!("GitHub Releases response exceeds 1 MiB");
            }
            body.extend_from_slice(&chunk[..size as usize]);
        }
        body
    };
    let releases: Vec<GitHubRelease> = serde_json::from_slice(&body)?;
    Ok(releases.into_iter().find(|r| !r.draft).map(|release| {
        let newer = semver::Version::parse(release.tag_name.trim_start_matches('v'))
            .ok()
            .zip(semver::Version::parse(env!("CARGO_PKG_VERSION")).ok())
            .map(|(remote, local)| remote > local);
        Release {
            tag: release.tag_name,
            prerelease: release.prerelease,
            newer,
        }
    }))
}
