use std::{cmp::Reverse, collections::BinaryHeap, fs, path::Path};

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentFile {
    name: String,
    path: std::path::PathBuf,
    modified_at: i64,
}

pub fn recent_files(folder: &Path) -> Result<Vec<RecentFile>, String> {
    const LIMIT: usize = 5;
    if !folder.is_absolute() {
        return Err("路径必须是本地绝对路径".into());
    }
    let read_error = |error| format!("无法读取文件夹：{error}");
    let mut newest = BinaryHeap::with_capacity(LIMIT + 1);
    for entry in fs::read_dir(folder).map_err(read_error)? {
        let entry = entry.map_err(read_error)?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if name.starts_with('.') || name.starts_with("~$") {
            continue;
        }
        let Ok(metadata) = entry.metadata() else { continue };
        if !metadata.is_file() || is_hidden(&metadata) {
            continue;
        }
        let Ok(modified) = metadata.modified() else { continue };
        newest.push(Reverse((modified, entry.path())));
        if newest.len() > LIMIT {
            newest.pop();
        }
    }
    Ok(newest
        .into_sorted_vec()
        .into_iter()
        .map(|Reverse((modified, path))| RecentFile {
            name: path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            path,
            modified_at: chrono::DateTime::<chrono::Utc>::from(modified).timestamp_millis(),
        })
        .collect())
}

#[cfg(windows)]
fn is_hidden(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
    metadata.file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0
}

#[cfg(not(windows))]
fn is_hidden(_metadata: &fs::Metadata) -> bool {
    false
}

pub fn open(target: &Path, kind: &str) -> Result<(), String> {
    if !target.is_absolute() {
        return Err("路径必须是本地绝对路径".into());
    }
    let metadata = std::fs::metadata(target).map_err(|error| format!("路径不可用：{error}"))?;
    match kind {
        "folder" if !metadata.is_dir() => return Err("该常用入口已不再是文件夹".into()),
        "file" if !metadata.is_file() => return Err("该常用入口已不再是文件".into()),
        "folder" | "file" => {}
        _ => return Err("不支持的常用入口类型".into()),
    }
    open_default(target)
}

#[cfg(windows)]
fn open_default(target: &Path) -> Result<(), String> {
    use std::{io, mem, os::windows::ffi::OsStrExt, ptr};
    use windows_sys::Win32::{
        Foundation::RPC_E_CHANGED_MODE,
        System::Com::{
            CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
        },
        UI::{
            Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW},
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    };

    struct ComInitialization(bool);
    impl Drop for ComInitialization {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    let hresult = unsafe {
        CoInitializeEx(
            ptr::null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        )
    };
    if hresult < 0 && hresult != RPC_E_CHANGED_MODE {
        return Err(format!(
            "Windows 打开服务初始化失败（0x{:08X}）",
            hresult as u32
        ));
    }
    let _com = ComInitialization(hresult >= 0);
    let file: Vec<u16> = target.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut execute: SHELLEXECUTEINFOW = unsafe { mem::zeroed() };
    execute.cbSize = mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    // Let Windows select the default verb. The worker has no message pump to finish DDE.
    execute.fMask = SEE_MASK_NOASYNC;
    execute.lpFile = file.as_ptr();
    execute.nShow = SW_SHOWNORMAL;
    if unsafe { ShellExecuteExW(&mut execute) } == 0 {
        let error = io::Error::last_os_error();
        return Err(format!("Windows 无法打开此路径：{error}"));
    }
    Ok(())
}

#[cfg(not(windows))]
fn open_default(_target: &Path) -> Result<(), String> {
    Err("常用本地文件入口目前仅支持 Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    #[test]
    fn recent_files_are_bounded_sorted_and_skip_non_documents() {
        let folder = std::env::temp_dir().join(format!("quick-recent-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&folder).unwrap();
        let subfolder = folder.join("子文件夹");
        fs::create_dir(&subfolder).unwrap();
        let names = ["底稿", "一月", "二月", "三月", "四月", "五月", "~$五月", ".隐藏"];
        for (index, name) in names.iter().enumerate() {
            let file = fs::File::create(folder.join(format!("{name}.xlsx"))).unwrap();
            let modified = UNIX_EPOCH + Duration::from_secs(1_700_000_000 + index as u64);
            file.set_times(fs::FileTimes::new().set_modified(modified)).unwrap();
        }

        let result = recent_files(&folder).unwrap();
        let empty = recent_files(&subfolder).unwrap();
        let missing = recent_files(&folder.join("不存在"));
        for name in names {
            fs::remove_file(folder.join(format!("{name}.xlsx"))).unwrap();
        }
        fs::remove_dir(&subfolder).unwrap();
        fs::remove_dir(&folder).unwrap();

        let listed = result.iter().map(|file| file.name.as_str()).collect::<Vec<_>>();
        assert_eq!(listed, ["五月.xlsx", "四月.xlsx", "三月.xlsx", "二月.xlsx", "一月.xlsx"]);
        assert_eq!(result[0].path, folder.join("五月.xlsx"));
        assert_eq!(result[0].modified_at, 1_700_000_005_000);
        assert!(empty.is_empty());
        assert!(missing.is_err());
        assert!(recent_files(Path::new("relative")).is_err());
    }
}
