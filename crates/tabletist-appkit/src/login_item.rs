//! What System Settings' Login Items says of a LaunchAgent's file. It is
//! read, and nothing is registered, turned on or opened.

// `SMAppService` came with macOS 13, and Tabletist runs on 11. So no symbol
// of it is linked: the class and the method are looked for as it runs. The
// framework is on every macOS there is.
#![allow(unsafe_code)]

use std::path::Path;

use objc2::rc::autoreleasepool;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{msg_send, sel};
use objc2_core_foundation::CFURL;

// SAFETY: nothing is declared in it. It has the framework loaded, which has
// the class known by its name.
#[link(name = "ServiceManagement", kind = "framework")]
unsafe extern "C" {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginItem {
    Allowed,
    /// The person turned it off, or has yet to allow it.
    NeedsApproval,
    /// macOS is older than 13, or has not seen the file.
    Unknown,
}

/// Asks about the agent whose file is at `file`. It may wait on another
/// process, and has no time limit of its own.
pub fn login_item(file: &Path) -> LoginItem {
    autoreleasepool(|_| {
        let Some(class) = AnyClass::get(c"SMAppService") else {
            return LoginItem::Unknown;
        };
        if class.class_method(sel!(statusForLegacyURL:)).is_none() {
            return LoginItem::Unknown;
        }
        let Some(url) = CFURL::from_file_path(file) else {
            return LoginItem::Unknown;
        };
        let url: *const CFURL = &*url;
        // SAFETY: CFURL is toll-free bridged to NSURL, and `url` outlives
        // the borrow.
        let url = unsafe { &*url.cast::<AnyObject>() };
        // SAFETY: the class has the method, looked for above. It takes an
        // NSURL and answers an NSInteger, `SMAppServiceStatus`.
        let status: isize = unsafe { msg_send![class, statusForLegacyURL: url] };
        match status {
            1 => LoginItem::Allowed,
            2 => LoginItem::NeedsApproval,
            // Not registered (0), not found (3), or one that came since.
            _ => LoginItem::Unknown,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The call itself, on whatever macOS this is: it neither fails nor
    /// allows a file that is not there.
    #[test]
    fn a_file_that_is_not_there_is_not_allowed() {
        let none = Path::new("/nonexistent/dev.tabletist.none.plist");
        assert_eq!(login_item(none), LoginItem::Unknown);
    }

    /// Without this, a framework that is not loaded would look like a file
    /// that macOS has not seen.
    #[test]
    fn the_class_is_found_from_macos_13_on() {
        let version = std::process::Command::new("/usr/bin/sw_vers")
            .arg("-productVersion")
            .output()
            .unwrap();
        let version = String::from_utf8(version.stdout).unwrap();
        let major: u32 = version.split('.').next().unwrap().trim().parse().unwrap();
        let class = AnyClass::get(c"SMAppService");
        assert_eq!(class.is_some(), major >= 13, "{version}");
        if let Some(class) = class {
            assert!(class.class_method(sel!(statusForLegacyURL:)).is_some());
        }
    }
}
