//! Who this process runs as, and what a pipe made for that user alone is made with.

use std::ffi::c_void;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{
    EqualSid, GetTokenInformation, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES, TOKEN_QUERY,
    TOKEN_USER, TokenUser,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use crate::check;

/// Memory Windows allocated for the caller to free with `LocalFree`.
pub(crate) struct Local(pub(crate) *mut c_void);

impl Drop for Local {
    fn drop(&mut self) {
        // SAFETY: every `Local` holds what a call documented to allocate with `LocalAlloc`
        // gave, or null, which `LocalFree` takes, and nothing else frees it.
        unsafe { LocalFree(self.0) };
    }
}

/// The user this process runs as.
pub(crate) struct User {
    /// A `TOKEN_USER` and, after it, the SID it points at. As `u64`s, for its alignment;
    /// never changed or resized, so that the pointer holds.
    token_user: Vec<u64>,
}

impl User {
    pub(crate) fn current() -> io::Result<User> {
        let mut token = null_mut();
        // SAFETY: the pseudo-handle of this process needs no closing, and `token` is a place
        // to write a handle.
        check(unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) })?;
        // SAFETY: the call succeeded, so `token` is an open handle, and it is this one's to
        // close.
        let token = unsafe { OwnedHandle::from_raw_handle(token) };
        let mut size = 0;
        // SAFETY: given no buffer and a size of zero, the call writes only the size it needs.
        // It fails, as it is documented to; a failure of another kind leaves a size too small
        // for the call below, which reports it.
        unsafe {
            GetTokenInformation(token.as_raw_handle(), TokenUser, null_mut(), 0, &mut size);
        }
        let needed = (size as usize).max(size_of::<TOKEN_USER>());
        let mut token_user = vec![0u64; needed.div_ceil(size_of::<u64>())];
        // SAFETY: the buffer has room for `needed` bytes and is aligned for a `TOKEN_USER`,
        // whose alignment is a pointer's.
        check(unsafe {
            GetTokenInformation(
                token.as_raw_handle(),
                TokenUser,
                token_user.as_mut_ptr().cast(),
                needed as u32,
                &mut size,
            )
        })?;
        Ok(User { token_user })
    }

    /// The user's SID, valid for as long as `self` is.
    pub(crate) fn sid(&self) -> PSID {
        // SAFETY: `current` had the buffer filled with a `TOKEN_USER`, for which it is large
        // enough and aligned.
        unsafe { (*self.token_user.as_ptr().cast::<TOKEN_USER>()).User.Sid }
    }

    /// Whether `sid` is this user's.
    ///
    /// # Safety
    ///
    /// `sid` points at a valid SID.
    pub(crate) unsafe fn is(&self, sid: PSID) -> bool {
        // SAFETY: the caller vouches for `sid`, and `self` holds the other.
        unsafe { EqualSid(self.sid(), sid) != 0 }
    }

    /// The SID in its written form, `S-1-5-…`.
    pub(crate) fn sid_text(&self) -> io::Result<String> {
        let mut text = null_mut();
        // SAFETY: the SID is valid while `self` is, and `text` is a place to write a pointer.
        check(unsafe { ConvertSidToStringSidW(self.sid(), &mut text) })?;
        let _freed = Local(text.cast());
        // SAFETY: the call succeeded, so `text` points at characters that end in a NUL and
        // that nothing frees before `_freed` is dropped.
        let characters = unsafe {
            let length = (0..).take_while(|&at| *text.add(at) != 0).count();
            std::slice::from_raw_parts(text, length)
        };
        Ok(String::from_utf16_lossy(characters))
    }
}

/// The security descriptor of a pipe only the current user can open: that user its owner, and
/// an access list of one entry, which gives that user everything and inherits nothing.
pub(crate) struct OnlyThisUser(Local);

// SAFETY: the descriptor is never written once made, so any thread may read it or free it.
unsafe impl Send for OnlyThisUser {}
// SAFETY: as above.
unsafe impl Sync for OnlyThisUser {}

impl OnlyThisUser {
    pub(crate) fn new() -> io::Result<OnlyThisUser> {
        let sid = User::current()?.sid_text()?;
        let text: Vec<u16> = format!("O:{sid}D:P(A;;GA;;;{sid})")
            .encode_utf16()
            .chain([0])
            .collect();
        let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: `text` ends in a NUL and outlives the call, `descriptor` is a place to
        // write a pointer, and the call takes null for the size not asked for.
        check(unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                text.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                null_mut(),
            )
        })?;
        Ok(OnlyThisUser(Local(descriptor)))
    }

    /// Attributes for making a handle no child process inherits, valid for as long as `self`
    /// is.
    pub(crate) fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.0.0,
            bInheritHandle: 0,
        }
    }
}
