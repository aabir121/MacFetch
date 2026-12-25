use serde::{Deserialize, Serialize};
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};

#[derive(Deserialize)]
struct NativeRequest {
    #[serde(rename = "type")]
    msg_type: Option<String>,
    url: Option<String>,
    filename: Option<String>,
}

#[derive(Serialize)]
struct NativeResponse {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

#[derive(Serialize)]
struct NativeHostManifest {
    name: &'static str,
    description: &'static str,
    path: String,
    #[serde(rename = "type")]
    host_type: &'static str,
    allowed_origins: Vec<String>,
}

fn read_message() -> io::Result<Option<NativeRequest>> {
    let mut len_buf = [0u8; 4];
    match io::stdin().read_exact(&mut len_buf) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = u32::from_le_bytes(len_buf) as usize;
    let mut payload = vec![0u8; len];
    io::stdin().read_exact(&mut payload)?;
    let msg = serde_json::from_slice(&payload)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    Ok(Some(msg))
}

fn write_message(resp: &NativeResponse) -> io::Result<()> {
    let bytes = serde_json::to_vec(resp)?;
    let len = (bytes.len() as u32).to_le_bytes();
    let mut out = io::stdout().lock();
    out.write_all(&len)?;
    out.write_all(&bytes)?;
    out.flush()
}

fn write_manifest(install_dir: &str) -> io::Result<()> {
    let dir = PathBuf::from(install_dir);
    let host_exe = dir.join("winfetch-native-host.exe");
    let manifest_path = dir.join("com.macfetch.native.json");

    // Keep default development extension ID from NativeHost/com.macfetch.native.json;
    // users loading an unpacked extension can replace it or add their own ID.
    let manifest = NativeHostManifest {
        name: "com.macfetch.native",
        description: "WinFetch Chrome Native Messaging host",
        path: host_exe.to_string_lossy().into_owned(),
        host_type: "stdio",
        allowed_origins: vec![
            "chrome-extension://ojlhnfdbkeokolnkbobkoigegeaiaape/".to_string(),
            "chrome-extension://__EXTENSION_ID__/".to_string(),
        ],
    };

    let json = serde_json::to_string_pretty(&manifest)
        .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
    std::fs::write(manifest_path, json)
}

fn is_supported_url(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://") || url.starts_with("magnet:")
}

fn build_target_url(url: &str, filename: Option<&str>) -> String {
    let mut target = format!("macfetch://add?url={}", urlencoding::encode(url));
    if let Some(filename) = filename.filter(|s| !s.is_empty()) {
        target.push_str("&filename=");
        target.push_str(&urlencoding::encode(filename));
    }
    target
}

fn launch_target(target: &str) {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for candidate in ["WinFetch.exe", "winfetch.exe"] {
                let app_exe = dir.join(candidate);
                if app_exe.exists() {
                    let _ = Command::new(app_exe)
                        .arg(target)
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn();
                    return;
                }
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = Command::new("cmd")
            .arg("/C")
            .arg("start")
            .arg("")
            .arg(target)
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }

    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("/usr/bin/open")
            .args(["-g", target])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() >= 3 && args[1] == "--write-manifest" {
        if let Err(err) = write_manifest(&args[2]) {
            eprintln!("failed to write manifest: {err}");
            std::process::exit(1);
        }
        return;
    }

    while let Ok(Some(msg)) = read_message() {
        let url = msg.url.unwrap_or_default();
        let valid_type = matches!(msg.msg_type.as_deref(), Some("download") | Some("torrent"));
        let valid = valid_type && is_supported_url(&url);

        if !valid {
            let _ = write_message(&NativeResponse {
                ok: false,
                error: Some("invalid download URL".to_string()),
            });
            continue;
        }

        let target = build_target_url(&url, msg.filename.as_deref());
        launch_target(&target);
        let _ = write_message(&NativeResponse {
            ok: true,
            error: None,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_http_https_and_magnet_urls() {
        assert!(is_supported_url("https://example.com/file.torrent"));
        assert!(is_supported_url("http://example.com/file.zip"));
        assert!(is_supported_url("magnet:?xt=urn:btih:abc&dn=example"));
        assert!(!is_supported_url("ftp://example.com/file"));
        assert!(!is_supported_url(""));
    }

    #[test]
    fn builds_deep_link_with_encoded_magnet_and_filename() {
        let target = build_target_url(
            "magnet:?xt=urn:btih:abc&dn=My File",
            Some("My File.torrent"),
        );
        assert!(target.starts_with("macfetch://add?url=magnet%3A%3Fxt%3Durn%3Abtih%3Aabc"));
        assert!(target.contains("&filename=My%20File.torrent"));
    }
}
