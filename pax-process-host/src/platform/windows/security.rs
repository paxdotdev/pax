use std::io;
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{null_mut, NonNull};
use windows_sys::Win32::Foundation::{
    LocalFree, ERROR_ALREADY_EXISTS, ERROR_INSUFFICIENT_BUFFER, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo,
    SDDL_REVISION_1, SE_FILE_OBJECT, SE_KERNEL_OBJECT, SE_OBJECT_TYPE,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, TokenUser, OWNER_SECURITY_INFORMATION, PSID, SECURITY_ATTRIBUTES,
    TOKEN_QUERY, TOKEN_USER,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateDirectoryW, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, READ_CONTROL,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

pub(crate) fn check(ok: i32) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

// Each caller transfers a newly created Win32 kernel handle, never a borrowed pseudo-handle.
pub(crate) unsafe fn owned(handle: HANDLE) -> io::Result<OwnedHandle> {
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        Err(io::Error::last_os_error())
    } else {
        Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
    }
}

struct LocalAllocation(NonNull<std::ffi::c_void>);

impl Drop for LocalAllocation {
    fn drop(&mut self) {
        unsafe {
            LocalFree(self.0.as_ptr());
        }
    }
}

unsafe fn sid_string(sid: PSID) -> io::Result<String> {
    let mut buffer = null_mut();
    unsafe {
        check(ConvertSidToStringSidW(sid, &mut buffer))?;
        let _memory = LocalAllocation(NonNull::new(buffer.cast()).unwrap());
        let mut length = 0;
        while *buffer.add(length) != 0 {
            length += 1;
        }
        Ok(String::from_utf16_lossy(std::slice::from_raw_parts(
            buffer, length,
        )))
    }
}

pub(crate) fn current_sid() -> io::Result<String> {
    let mut token = null_mut();
    unsafe {
        check(OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_QUERY,
            &mut token,
        ))?;
        let token = owned(token)?;
        let mut size = 0;
        GetTokenInformation(token.as_raw_handle(), TokenUser, null_mut(), 0, &mut size);
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(ERROR_INSUFFICIENT_BUFFER as i32) {
            return Err(error);
        }
        let mut aligned = vec![0usize; (size as usize).div_ceil(size_of::<usize>())];
        check(GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            aligned.as_mut_ptr().cast(),
            size,
            &mut size,
        ))?;
        let user = &*aligned.as_ptr().cast::<TOKEN_USER>();
        sid_string(user.User.Sid)
    }
}

pub(crate) fn verify_pipe_owner(handle: &OwnedHandle, user: &str) -> io::Result<()> {
    verify_owner(handle, SE_KERNEL_OBJECT, user)
}

fn verify_owner(handle: &OwnedHandle, kind: SE_OBJECT_TYPE, user: &str) -> io::Result<()> {
    let mut owner = null_mut();
    let mut descriptor = null_mut();
    unsafe {
        let status = GetSecurityInfo(
            handle.as_raw_handle(),
            kind,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            null_mut(),
            null_mut(),
            &mut descriptor,
        );
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status as i32));
        }
        let _memory = LocalAllocation(NonNull::new(descriptor).unwrap());
        if !owner.is_null() && sid_string(owner)? == user {
            return Ok(());
        }
    }
    Err(io::Error::new(
        io::ErrorKind::PermissionDenied,
        "The Pax Process Host resource belongs to another account",
    ))
}

pub(crate) fn with_private_pipe_acl<T>(
    user: &str,
    create: impl FnOnce(&SECURITY_ATTRIBUTES) -> io::Result<T>,
) -> io::Result<T> {
    with_private_acl(user, "", create)
}

pub(crate) fn create_state_directory(path: &Path) -> io::Result<()> {
    let user = current_sid()?;
    let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    with_private_acl(&user, "OICI", |acl| unsafe {
        if CreateDirectoryW(wide.as_ptr(), acl) != 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(ERROR_ALREADY_EXISTS as i32) {
            return Err(error);
        }
        let dir = std::fs::OpenOptions::new()
            .access_mode(READ_CONTROL | FILE_READ_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        let info = dir.metadata()?;
        if !info.is_dir() || info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Expected a local Pax Process Host state directory",
            ));
        }
        verify_owner(&dir.into(), SE_FILE_OBJECT, &user)
    })
}

fn with_private_acl<T>(
    user: &str,
    inheritance: &str,
    create: impl FnOnce(&SECURITY_ATTRIBUTES) -> io::Result<T>,
) -> io::Result<T> {
    let sddl: Vec<u16> =
        format!("O:{user}D:P(A;{inheritance};GA;;;{user})(A;{inheritance};GA;;;SY)")
            .encode_utf16()
            .chain([0])
            .collect();
    let mut descriptor = null_mut();
    unsafe {
        check(ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            null_mut(),
        ))?;
    }
    let _memory = LocalAllocation(NonNull::new(descriptor).unwrap());
    create(&SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor,
        bInheritHandle: 0,
    })
}
