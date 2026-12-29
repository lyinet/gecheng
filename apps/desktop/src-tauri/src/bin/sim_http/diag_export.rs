use std::path::Path;

use gecheng_desktop_lib::diagnostics::{
    choose_export_path, export_for_http, is_scan_category, ExportChoice,
};
use serde_json::{json, Value};

use super::{http_ai_dir, http_save_dir, with_service, ServerState, DISPLAY_VERSION};

pub(super) fn handle(state: &ServerState, body: &[u8]) -> (u16, Value) {
    respond(body, choose_export_path, |target| {
        let city = with_service(state, |service| {
            service
                .full_snapshot(DISPLAY_VERSION)
                .map(|snapshot| snapshot.city_name)
        })
        .map_err(|_| "无法读取城市快照")?;
        export_for_http(http_ai_dir(), http_save_dir(), target, &city)
    })
}

fn respond(
    body: &[u8],
    choose: impl FnOnce() -> Result<ExportChoice, &'static str>,
    export: impl FnOnce(&Path) -> Result<u64, &'static str>,
) -> (u16, Value) {
    // 浏览器不能指定本机文件，选中的路径只在本进程使用。
    if serde_json::from_slice::<Value>(body).ok() != Some(json!({})) {
        return invalid_request();
    }
    let path = match choose() {
        Ok(ExportChoice::Cancelled) => return (200, json!({ "status": "cancelled" })),
        Ok(ExportChoice::Chosen { path }) => path,
        Err(_) => {
            return (
                500,
                json!({ "code": "diag_dialog_unavailable", "message": "系统保存对话框不可用" }),
            );
        }
    };
    let target = Path::new(&path);
    if !target.is_absolute() || target.file_name().is_none() {
        return invalid_request();
    }
    match export(target) {
        Ok(bytes) => (200, json!({ "status": "saved", "bytes": bytes })),
        Err("诊断包目标目录不可用") => invalid_request(),
        Err(message) if is_scan_category(message) => (
            422,
            json!({ "code": "diag_scan_aborted", "message": "诊断包扫描中止" }),
        ),
        Err(_) => (
            500,
            json!({ "code": "diag_export_failed", "message": "诊断包导出失败" }),
        ),
    }
}

fn invalid_request() -> (u16, Value) {
    (
        400,
        json!({ "code": "invalid_argument", "message": "诊断包导出请求无效" }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chosen() -> Result<ExportChoice, &'static str> {
        Ok(ExportChoice::Chosen {
            path: std::env::temp_dir()
                .join("gecheng-diagnostics.zip")
                .to_string_lossy()
                .into_owned(),
        })
    }

    #[test]
    fn http_export_returns_only_status_and_bytes() {
        let response = respond(b"{}", chosen, |target| {
            assert_eq!(target, std::env::temp_dir().join("gecheng-diagnostics.zip"));
            Ok(1024)
        });
        assert_eq!(response, (200, json!({ "status": "saved", "bytes": 1024 })));
    }

    #[test]
    fn http_cancel_and_dialog_failure_skip_export() {
        let mut called = false;
        let mut export = |_: &Path| {
            called = true;
            Ok(1024)
        };
        assert_eq!(
            respond(b"{}", || Ok(ExportChoice::Cancelled), &mut export),
            (200, json!({ "status": "cancelled" }))
        );
        assert_eq!(
            respond(b"{}", || Err("sample-setting-value"), &mut export),
            (
                500,
                json!({ "code": "diag_dialog_unavailable", "message": "系统保存对话框不可用" })
            )
        );
        assert!(!called);
    }

    #[test]
    fn http_export_hides_scan_category_and_backend_errors() {
        assert_eq!(
            respond(b"{}", chosen, |_| Err("城市名")),
            (
                422,
                json!({ "code": "diag_scan_aborted", "message": "诊断包扫描中止" })
            )
        );
        assert_eq!(
            respond(b"{}", chosen, |_| Err("sample-setting-value")),
            (
                500,
                json!({ "code": "diag_export_failed", "message": "诊断包导出失败" })
            )
        );
    }

    #[test]
    fn http_export_rejects_empty_or_invalid_json_before_dialog() {
        for body in ["", "  ", "{", "null", "[]"] {
            let mut prompted = false;
            let mut exported = false;
            let response = respond(
                body.as_bytes(),
                || {
                    prompted = true;
                    chosen()
                },
                |_| {
                    exported = true;
                    Ok(1024)
                },
            );
            assert_eq!(
                response,
                (
                    400,
                    json!({ "code": "invalid_argument", "message": "诊断包导出请求无效" })
                )
            );
            assert!(!prompted);
            assert!(!exported);
        }
    }

    #[test]
    fn http_export_rejects_supplied_or_relative_paths() {
        let invalid = (
            400,
            json!({ "code": "invalid_argument", "message": "诊断包导出请求无效" }),
        );
        let mut prompted = false;
        let response = respond(
            br#"{"target_path":"gecheng-diagnostics.zip"}"#,
            || {
                prompted = true;
                chosen()
            },
            |_| Ok(1024),
        );
        assert_eq!(response, invalid);
        assert!(!prompted);
        assert_eq!(
            respond(
                b"{}",
                || Ok(ExportChoice::Chosen {
                    path: "gecheng-diagnostics.zip".to_owned()
                }),
                |_| Ok(1024)
            ),
            invalid
        );
    }
}
