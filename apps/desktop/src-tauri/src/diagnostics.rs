pub use crate::diag_export::{export_for_http, is_scan_category};

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "status", rename_all = "lowercase")]
pub enum ExportChoice {
    Chosen { path: String },
    Cancelled,
}

const UNAVAILABLE: &str = "系统保存对话框不可用";
type ChoiceResult = Result<ExportChoice, &'static str>;

#[cfg(target_os = "macos")]
pub fn choose_export_path() -> ChoiceResult {
    const SCRIPT: &str = r#"try
    return POSIX path of (choose file name with prompt "导出诊断包" default name "gecheng-diagnostics.zip")
on error number -128
    return "-128"
end try"#;
    let output = std::process::Command::new("/usr/bin/osascript")
        .args(["-s", "h", "-e", SCRIPT])
        .output()
        .map_err(|_| UNAVAILABLE)?;
    parse_osascript(output.status.code(), &output.stdout)
}

#[cfg(target_os = "linux")]
pub fn choose_export_path() -> ChoiceResult {
    if ["DISPLAY", "WAYLAND_DISPLAY", "WAYLAND_SOCKET"]
        .iter()
        .all(|name| std::env::var_os(name).unwrap_or_default().is_empty())
    {
        return Err(UNAVAILABLE);
    }
    let output = std::process::Command::new("zenity")
        .args([
            "--file-selection",
            "--save",
            "--confirm-overwrite",
            "--filename=gecheng-diagnostics.zip",
        ])
        .output()
        .map_err(|_| UNAVAILABLE)?;
    parse_zenity(output.status.code(), &output.stdout)
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn choose_export_path() -> ChoiceResult {
    Err(UNAVAILABLE)
}

#[cfg(any(target_os = "macos", test))]
fn parse_osascript(code: Option<i32>, stdout: &[u8]) -> ChoiceResult {
    match code {
        Some(0) if stdout == b"-128\n" || stdout == b"-128" => Ok(ExportChoice::Cancelled),
        Some(0) => chosen_path(stdout),
        _ => Err(UNAVAILABLE),
    }
}

#[cfg(any(target_os = "linux", test))]
fn parse_zenity(code: Option<i32>, stdout: &[u8]) -> ChoiceResult {
    match code {
        // GTK 可能在用户取消时也输出警告，以 zenity 的退出码判断。
        Some(1) if std::str::from_utf8(stdout).is_ok_and(|s| s.trim().is_empty()) => {
            Ok(ExportChoice::Cancelled)
        }
        Some(0) => chosen_path(stdout),
        _ => Err(UNAVAILABLE),
    }
}

#[cfg(any(target_os = "macos", target_os = "linux", test))]
fn chosen_path(stdout: &[u8]) -> ChoiceResult {
    const INVALID: &str = "保存对话框未返回有效的绝对文件路径";
    let text = std::str::from_utf8(stdout).map_err(|_| INVALID)?;
    let path = text.strip_suffix('\n').unwrap_or(text);
    let file = std::path::Path::new(path);
    if !file.is_absolute()
        || file.file_name().is_none()
        || path.contains(['\0', '\r', '\n'])
        || path.ends_with('/')
        || file.is_dir()
    {
        return Err(INVALID);
    }
    Ok(ExportChoice::Chosen {
        path: path.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialog_preserves_absolute_path_and_spaces() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        for name in ["gecheng diagnostics.zip", "格城 诊断包.zip", "-128"] {
            let path = dir.path().join(name).to_string_lossy().into_owned();
            let line = format!("{path}\n");
            let expected = Ok(ExportChoice::Chosen { path });
            assert_eq!(parse_osascript(Some(0), line.as_bytes()), expected);
            assert_eq!(parse_zenity(Some(0), line.as_bytes()), expected);
        }
        Ok(())
    }

    #[test]
    fn dialog_rejects_directories_and_trailing_slashes() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let directory = dir.path().to_string_lossy();
        let trailing = format!("{directory}/gecheng-diagnostics.zip/\n");
        assert!(chosen_path(directory.as_bytes()).is_err());
        assert!(chosen_path(trailing.as_bytes()).is_err());
        Ok(())
    }

    #[test]
    fn dialog_distinguishes_cancel_from_failure() {
        for line in ["-128\n", "-128"] {
            assert_eq!(
                parse_osascript(Some(0), line.as_bytes()),
                Ok(ExportChoice::Cancelled)
            );
        }
        assert_eq!(parse_zenity(Some(1), b""), Ok(ExportChoice::Cancelled));
        assert!(parse_osascript(Some(1), b"").is_err());
        assert!(parse_zenity(Some(255), b"").is_err());
        assert!(parse_zenity(None, b"").is_err());
    }

    #[test]
    fn zenity_cancel_accepts_only_blank_output() {
        for line in ["\n", " \r\n\t", "\u{3000}"] {
            assert_eq!(
                parse_zenity(Some(1), line.as_bytes()),
                Ok(ExportChoice::Cancelled)
            );
            assert!(parse_zenity(Some(0), line.as_bytes()).is_err());
        }
        assert!(parse_zenity(Some(1), b"sample-setting-value").is_err());
        assert!(parse_zenity(Some(1), &[0xff]).is_err());
    }

    #[test]
    fn dialog_rejects_empty_relative_or_ambiguous_output() {
        for line in ["", "\n", "gecheng-diagnostics.zip", "/a\n/b\n", "/a\0b"] {
            assert!(chosen_path(line.as_bytes()).is_err());
        }
        assert!(chosen_path(&[0xff]).is_err());
    }
}
