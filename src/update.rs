//! Looks for a newer release on GitHub when MabiCD starts and offers to download it.
//! This is the only time MabiCD uses the network.
use crate::win::{self, wide};
use std::{ffi::c_void, ptr};
use windows_sys::Win32::{Networking::WinHttp::*, UI::WindowsAndMessaging::*};

const HOST: &str = "api.github.com";
const LATEST: &str = "/repos/Chymous/MabiCD/releases/latest";
pub const RELEASES_PAGE: &str = "https://github.com/Chymous/MabiCD/releases/latest";

/// Checks in the background, so starting up never waits for the network.
pub fn check_in_background() {
    if cfg!(feature = "dev") {
        return;
    }
    std::thread::spawn(|| {
        let Some(body) = get(HOST, LATEST) else { return };
        let Ok(json) = serde_json::from_slice::<serde_json::Value>(&body) else { return };
        let Some(tag) = json["tag_name"].as_str() else { return };
        let current = env!("CARGO_PKG_VERSION");
        if !is_newer(tag, current) {
            return;
        }
        let latest = tag.trim_start_matches(['v', 'V']);
        // Yes downloads the release's zip straight away; without one, it opens the release page.
        let zip = json["assets"].as_array().and_then(|a| {
            a.iter().filter_map(|x| x["browser_download_url"].as_str()).find(|u| u.to_ascii_lowercase().ends_with(".zip"))
        });
        let page = zip.or(json["html_url"].as_str()).unwrap_or(RELEASES_PAGE).to_string();
        let text = format!(
            "MabiCD {latest} is available. You have {current}.\n\nWould you like to download it now?"
        );
        let answer = unsafe {
            MessageBoxW(
                ptr::null_mut(),
                wide(&text).as_ptr(),
                wide("MabiCD update").as_ptr(),
                MB_YESNO | MB_ICONINFORMATION | MB_TOPMOST | MB_SETFOREGROUND,
            )
        };
        if answer == IDYES {
            win::open(&page);
        }
    });
}

/// True if `tag` (like "v1.0.1") is a later version than `current` (like "1.0.0").
fn is_newer(tag: &str, current: &str) -> bool {
    let parse = |s: &str| -> Option<Vec<u64>> {
        let s = s.trim().trim_start_matches(['v', 'V']);
        // "1.2.0-beta" counts as 1.2.0.
        let s = s.split(['-', '+']).next()?;
        s.split('.').map(|p| p.parse().ok()).collect()
    };
    match (parse(tag), parse(current)) {
        (Some(mut a), Some(mut b)) => {
            let n = a.len().max(b.len());
            a.resize(n, 0);
            b.resize(n, 0);
            a > b
        }
        _ => false,
    }
}

/// A plain HTTPS GET with WinHTTP. None on any failure or a status other than 200.
fn get(host: &str, path: &str) -> Option<Vec<u8>> {
    struct Handle(*mut c_void);
    impl Drop for Handle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { WinHttpCloseHandle(self.0) };
            }
        }
    }
    let ok = |h: *mut c_void| (!h.is_null()).then_some(Handle(h));
    unsafe {
        let agent = wide(concat!("MabiCD/", env!("CARGO_PKG_VERSION")));
        let session = ok(WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, ptr::null(), ptr::null(), 0))?;
        WinHttpSetTimeouts(session.0, 5000, 5000, 5000, 10000);
        let connect = ok(WinHttpConnect(session.0, wide(host).as_ptr(), INTERNET_DEFAULT_HTTPS_PORT as u16, 0))?;
        let request = ok(WinHttpOpenRequest(
            connect.0,
            wide("GET").as_ptr(),
            wide(path).as_ptr(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        let headers = wide("Accept: application/vnd.github+json\r\n");
        if WinHttpSendRequest(request.0, headers.as_ptr(), (headers.len() - 1) as u32, ptr::null(), 0, 0, 0) == 0
            || WinHttpReceiveResponse(request.0, ptr::null_mut()) == 0
        {
            return None;
        }
        let mut status = 0u32;
        let mut size = 4u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            ptr::null(),
            (&mut status as *mut u32).cast(),
            &mut size,
            ptr::null_mut(),
        );
        if status != 200 {
            return None;
        }
        let mut body = Vec::new();
        loop {
            let mut avail = 0u32;
            if WinHttpQueryDataAvailable(request.0, &mut avail) == 0 {
                return None;
            }
            if avail == 0 {
                break;
            }
            let start = body.len();
            body.resize(start + avail as usize, 0);
            let mut read = 0u32;
            if WinHttpReadData(request.0, body[start..].as_mut_ptr().cast(), avail, &mut read) == 0 {
                return None;
            }
            body.truncate(start + read as usize);
            // A release description is small; anything huge is not what we asked for.
            if body.len() > 4 << 20 {
                return None;
            }
        }
        Some(body)
    }
}

#[cfg(test)]
mod tests {
    use super::is_newer;

    #[test]
    fn versions() {
        assert!(is_newer("v1.0.1", "1.0.0"));
        assert!(is_newer("1.1", "1.0.9"));
        assert!(is_newer("v2.0.0", "1.9.9"));
        assert!(!is_newer("v1.0.0", "1.0.0"));
        assert!(!is_newer("v1.0", "1.0.0"));
        assert!(!is_newer("v0.9.0", "1.0.0"));
        assert!(!is_newer("nonsense", "1.0.0"));
    }

    /// Needs the internet: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn reads_the_latest_release() {
        let body = super::get(super::HOST, super::LATEST).expect("no answer from GitHub");
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert!(json["tag_name"].as_str().is_some(), "{json}");
    }
}
