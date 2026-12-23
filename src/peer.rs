use std::{
    mem,
    os::{fd::AsRawFd, unix::net::UnixStream},
    path::Path,
    ptr,
};

use anyhow::{Context, Result, ensure};
use core_foundation::{
    base::TCFType, data::CFData, dictionary::CFDictionary, number::CFNumber, string::CFString,
    url::CFURL,
};
use core_foundation_sys::base::CFRelease;
use security_framework_sys::code_signing::*;

unsafe extern "C" {
    fn SecCodeCopyDesignatedRequirement(
        code: SecStaticCodeRef,
        flags: SecCSFlags,
        requirement: *mut SecRequirementRef,
    ) -> i32;
}

struct Owned<T>(*mut T);

impl<T> Owned<T> {
    fn create(call: impl FnOnce(*mut *mut T) -> i32) -> Result<Self> {
        let mut object = ptr::null_mut();
        let status = call(&mut object);
        ensure!(
            status == 0 && !object.is_null(),
            "Could not read the code signature ({status})"
        );
        Ok(Self(object))
    }
}

impl<T> Drop for Owned<T> {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0.cast()) };
    }
}

pub struct PeerAuthenticator(Owned<OpaqueSecRequirementRef>);

// Security.framework code requirements are immutable CF objects.
unsafe impl Send for PeerAuthenticator {}
unsafe impl Sync for PeerAuthenticator {}

impl PeerAuthenticator {
    pub fn own_requirement() -> Result<Self> {
        let code = Owned::create(|out| unsafe { SecCodeCopySelf(0, out) })?;
        let requirement = Owned::create(|out| unsafe {
            SecCodeCopyDesignatedRequirement(code.0.cast(), 0, out)
        })?;
        Ok(Self(requirement))
    }

    pub fn check(&self, stream: &UnixStream) -> Result<libc::pid_t> {
        const SOL_LOCAL: libc::c_int = 0;
        const LOCAL_PEERTOKEN: libc::c_int = 6;
        let mut token = [0_u32; 8];
        let mut size = mem::size_of_val(&token) as libc::socklen_t;
        let status = unsafe {
            libc::getsockopt(
                stream.as_raw_fd(),
                SOL_LOCAL,
                LOCAL_PEERTOKEN,
                token.as_mut_ptr().cast(),
                &mut size,
            )
        };
        ensure!(
            status == 0 && size as usize == mem::size_of_val(&token),
            "The peer has no audit token"
        );
        let pid = token[5] as libc::pid_t;
        ensure!(
            token[1] == unsafe { libc::geteuid() } && pid > 0,
            "The peer was rejected"
        );
        let audit = CFData::from_buffer(unsafe {
            std::slice::from_raw_parts(token.as_ptr().cast(), mem::size_of_val(&token))
        });
        let name = unsafe { CFString::wrap_under_get_rule(kSecGuestAttributeAudit) };
        let attributes = CFDictionary::from_CFType_pairs(&[(name, audit)]);
        let guest = Owned::create(|out| unsafe {
            SecCodeCopyGuestWithAttributes(
                ptr::null_mut(),
                attributes.as_concrete_TypeRef(),
                0,
                out,
            )
        })?;
        let status = unsafe { SecCodeCheckValidity(guest.0, 0, self.0.0) };
        ensure!(status == 0, "The code signature of the peer was rejected");
        Ok(pid)
    }
}

pub fn parent_pid(pid: libc::pid_t) -> Result<libc::pid_t> {
    let mut info = mem::MaybeUninit::<libc::proc_bsdinfo>::uninit();
    let size = mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    let read = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            info.as_mut_ptr().cast(),
            size,
        )
    };
    ensure!(read == size, "Could not find the parent process");
    Ok(unsafe { info.assume_init() }.pbi_ppid as libc::pid_t)
}

const CHROME: &str = r#"anchor apple generic and certificate leaf[subject.OU] = "EQHXZ8M8AV" and identifier "com.google.Chrome""#;

pub fn verify_chrome(path: &Path) -> Result<()> {
    verify(path, true, CHROME).context("The code signature of Chrome was rejected")
}

/// Whether this running program is Google Chrome.
pub fn is_chrome(pid: libc::pid_t) -> bool {
    let check = || -> Result<()> {
        let name = unsafe { CFString::wrap_under_get_rule(kSecGuestAttributePid) };
        let attributes = CFDictionary::from_CFType_pairs(&[(name, CFNumber::from(pid))]);
        let guest = Owned::create(|out| unsafe {
            SecCodeCopyGuestWithAttributes(
                ptr::null_mut(),
                attributes.as_concrete_TypeRef(),
                0,
                out,
            )
        })?;
        let requirement = requirement(CHROME)?;
        let status = unsafe { SecCodeCheckValidity(guest.0, 0, requirement.0) };
        ensure!(status == 0, "The signature does not match ({status})");
        Ok(())
    };
    check().is_ok()
}

fn requirement(text: &str) -> Result<Owned<OpaqueSecRequirementRef>> {
    let text = CFString::new(text);
    Owned::create(|out| unsafe {
        SecRequirementCreateWithString(text.as_concrete_TypeRef(), 0, out)
    })
}

/// Checks that a program carries the signature of the given developer.
pub fn verify(path: &Path, bundle: bool, requirement: &str) -> Result<()> {
    let url =
        CFURL::from_path(path, bundle).ok_or_else(|| anyhow::anyhow!("Invalid program path"))?;
    let code = Owned::create(|out| unsafe {
        SecStaticCodeCreateWithPath(url.as_concrete_TypeRef(), 0, out)
    })?;
    let requirement = self::requirement(requirement)?;
    // Hashing every resource and nested framework takes about twelve seconds.
    // The signed main executable is what we start and what the kernel checks.
    let status =
        unsafe { SecStaticCodeCheckValidity(code.0, kSecCSDoNotValidateResources, requirement.0) };
    ensure!(status == 0, "The signature does not match ({status})");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chrome_requirement_rejects_other_programs() {
        assert!(verify_chrome(Path::new("/bin/ls")).is_err());
        assert!(verify_chrome(Path::new("/does/not/exist")).is_err());
    }

    #[test]
    fn authenticates_own_ad_hoc_binary() {
        let auth = PeerAuthenticator::own_requirement().unwrap();
        let (socket, _peer) = UnixStream::pair().unwrap();
        assert_eq!(auth.check(&socket).unwrap(), unsafe { libc::getpid() });
    }
}
