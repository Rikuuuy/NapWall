//! Per-user registry values under HKEY_CURRENT_USER, and the running exe's path.
use std::path::PathBuf;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, WIN32_ERROR};
use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_ROUTINE_FLAGS, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_SZ, RegDeleteKeyValueW,
    RegGetValueW, RegSetKeyValueW,
};
use windows::core::HSTRING;

/// The full path of the running exe.
pub fn exe_path() -> windows::core::Result<PathBuf> {
    let mut buf = vec![0u16; 260];
    loop {
        let n = unsafe { GetModuleFileNameW(None, &mut buf) } as usize;
        if n == 0 {
            return Err(windows::core::Error::from_thread());
        }
        // A full buffer means the path was cut off.
        if n < buf.len() {
            return Ok(PathBuf::from(String::from_utf16_lossy(&buf[..n])));
        }
        buf.resize(buf.len() * 2, 0);
    }
}

/// A string value; `None` when the key or value does not exist.
pub fn read_string(subkey: &str, name: &str) -> windows::core::Result<Option<String>> {
    let Some(bytes) = read(subkey, name, RRF_RT_REG_SZ)? else { return Ok(None) };
    let wide: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let end = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
    Ok(Some(String::from_utf16_lossy(&wide[..end])))
}

/// A binary value; `None` when the key or value does not exist.
pub fn read_binary(subkey: &str, name: &str) -> windows::core::Result<Option<Vec<u8>>> {
    read(subkey, name, RRF_RT_REG_BINARY)
}

/// Writes a string value, creating the key if needed.
pub fn write_string(subkey: &str, name: &str, value: &str) -> windows::core::Result<()> {
    let data: Vec<u8> = value.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    let err = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(subkey),
            &HSTRING::from(name),
            REG_SZ.0,
            Some(data.as_ptr().cast()),
            data.len() as u32,
        )
    };
    check(err)
}

/// Deletes a value; a missing key or value is not an error.
pub fn delete_value(subkey: &str, name: &str) -> windows::core::Result<()> {
    let err = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(subkey), &HSTRING::from(name)) };
    if err == ERROR_FILE_NOT_FOUND { Ok(()) } else { check(err) }
}

/// Deletes a key and everything under it; a missing key is not an error.
#[cfg(test)]
pub fn delete_tree(subkey: &str) -> windows::core::Result<()> {
    use windows::Win32::System::Registry::RegDeleteTreeW;
    let err = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(subkey)) };
    if err == ERROR_FILE_NOT_FOUND { Ok(()) } else { check(err) }
}

fn read(subkey: &str, name: &str, flags: REG_ROUTINE_FLAGS) -> windows::core::Result<Option<Vec<u8>>> {
    let (subkey, name) = (HSTRING::from(subkey), HSTRING::from(name));
    let mut buf = vec![0u8; 512];
    loop {
        let mut size = buf.len() as u32;
        let err = unsafe {
            RegGetValueW(HKEY_CURRENT_USER, &subkey, &name, flags, None, Some(buf.as_mut_ptr().cast()), Some(&mut size))
        };
        if err == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if err == ERROR_MORE_DATA {
            buf.resize(size as usize, 0);
            continue;
        }
        check(err)?;
        buf.truncate(size as usize);
        return Ok(Some(buf));
    }
}

fn check(err: WIN32_ERROR) -> windows::core::Result<()> {
    if err.is_ok() { Ok(()) } else { Err(err.into()) }
}
