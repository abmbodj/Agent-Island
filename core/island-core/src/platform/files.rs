#[cfg(test)]
mod tests {
    use super::identity;

    #[test]
    fn replacement_file_has_a_different_identity() {
        let dir = std::env::temp_dir().join(format!("island-file-id-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("index");
        let replacement = dir.join("replacement");
        std::fs::write(&path, b"old").unwrap();
        std::fs::write(&replacement, b"new").unwrap();
        let first = identity(&path, &std::fs::metadata(&path).unwrap()).unwrap();
        std::fs::remove_file(&path).unwrap();
        std::fs::rename(&replacement, &path).unwrap();
        let second = identity(&path, &std::fs::metadata(&path).unwrap()).unwrap();
        assert_ne!(first, second);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
#[cfg(unix)]
mod native {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use std::path::Path;

    pub(crate) fn identity(_path: &Path, metadata: &std::fs::Metadata) -> std::io::Result<(u64, u64)> {
        Ok((metadata.dev(), metadata.ino()))
    }

    pub(crate) fn protect_socket(path: &Path) -> std::io::Result<()> {
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        Ok(())
    }

    pub(crate) fn mark_executable(path: &Path) -> std::io::Result<()> {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
    }
}

#[cfg(windows)]
mod native {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;
    use std::path::Path;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileInformationByHandle(handle: *mut c_void, info: *mut c_void) -> i32;
    }

    pub(crate) fn identity(path: &Path, _metadata: &std::fs::Metadata) -> std::io::Result<(u64, u64)> {
        let file = std::fs::File::open(path)?;
        // BY_HANDLE_FILE_INFORMATION is thirteen DWORDs, including volume serial and file index.
        let mut info = [0u32; 13];
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr().cast()) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok((info[7] as u64, ((info[11] as u64) << 32) | info[12] as u64))
    }

    pub(crate) fn protect_socket(_path: &Path) -> std::io::Result<()> {
        Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "Windows socket access control is not yet implemented"))
    }

    pub(crate) fn mark_executable(path: &Path) -> std::io::Result<()> {
        std::fs::metadata(path).map(|_| ())
    }
}

pub(crate) use native::{identity, mark_executable, protect_socket};
