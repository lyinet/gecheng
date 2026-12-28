//! 格城壳层 IPC 接线用例（v0.0.0.4 真机「点击无反应」回归）。
//!
//! 根因：`.manage()` 托管的是 `Arc<ManagedSim>`，命令却按 `State<ManagedSim>` 取状态，
//! 运行时报 `state not managed`，前端所有 invoke 失败。`service.rs` 的用例绕过了
//! Tauri 壳层，浏览器 E2E 走 MockSimBridge，两边都测不到这条路径。
//!
//! 这里用与正式启动同一个 `build_app` 构建 MockRuntime 应用，逐条走真实 IPC：
//! 取快照 → 切倍速 → 铺一格道路，断言国库确实扣款。

use gecheng_desktop_lib::build_app;
use serde_json::{json, Value};
use tauri::ipc::{CallbackFn, InvokeBody, InvokeResponseBody};
use tauri::test::{get_ipc_response, mock_builder, mock_context, noop_assets, INVOKE_KEY};
use tauri::webview::InvokeRequest;
use tauri::{WebviewWindow, WebviewWindowBuilder};

fn invoke_raw(
    webview: &WebviewWindow<tauri::test::MockRuntime>,
    cmd: &str,
    body: Value,
) -> Result<InvokeResponseBody, Value> {
    let request = InvokeRequest {
        cmd: cmd.into(),
        callback: CallbackFn(0),
        error: CallbackFn(1),
        url: "tauri://localhost".parse().expect("测试 URL 合法"),
        body: InvokeBody::Json(body),
        headers: Default::default(),
        invoke_key: INVOKE_KEY.to_string(),
    };
    get_ipc_response(webview, request)
}

fn invoke(webview: &WebviewWindow<tauri::test::MockRuntime>, cmd: &str, body: Value) -> Value {
    match invoke_raw(webview, cmd, body) {
        Ok(resp) => resp.deserialize::<Value>().expect("响应可反序列化"),
        Err(err) => panic!("IPC 命令 {cmd} 失败：{err}"),
    }
}

#[test]
fn packaged_command_wiring_reaches_sim_state() {
    let app = build_app(mock_builder())
        .build(mock_context(noop_assets()))
        .expect("构建 MockRuntime 应用");
    let webview = WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .expect("创建 main 窗口");

    // 首屏全量快照（v0.0.0.4 真机上就是这一步失败，HUD 停在 ¥--）
    let snapshot = invoke(&webview, "sim_get_full_snapshot", json!({}));
    let treasury_before = snapshot["hud"]["treasury_cents"]
        .as_i64()
        .expect("快照含国库余额");
    assert!(treasury_before > 0, "开局国库应为正");

    assert_eq!(snapshot["hud"]["power_outage"], false);
    assert_eq!(snapshot["hud"]["water_outage"], false);
    let inspection = invoke(&webview, "sim_inspect_tile", json!({ "index": 4095 }));
    assert_eq!(inspection["index"], 4095);
    assert_eq!(inspection["power"], Value::Null);
    assert_eq!(inspection.get("water"), Some(&Value::Null));
    let err = invoke_raw(&webview, "sim_inspect_tile", json!({ "index": -1 })).unwrap_err();
    assert_eq!(err["code"], "invalid_argument");
    let city_epoch = snapshot["city_epoch"].as_u64().unwrap() as u32;
    let state_seq = snapshot["state_seq"].as_u64().unwrap();
    for layer in ["power", "water", "pollution", "land_value"] {
        let overlay = invoke_raw(&webview, "sim_get_overlay", json!({ "layer": layer })).unwrap();
        let InvokeResponseBody::Raw(bytes) = overlay else {
            panic!("图层应通过原始二进制响应返回");
        };
        assert_eq!(bytes.len(), 4108);
        assert_eq!(&bytes[..4], &city_epoch.to_le_bytes());
        match layer {
            "power" | "water" => {
                assert!(bytes[4..].iter().all(|&byte| byte == 0));
            }
            "pollution" | "land_value" => {
                assert_eq!(&bytes[4..12], &state_seq.to_le_bytes());
            }
            _ => unreachable!(),
        }
    }

    // 顶栏倍速
    let frame = invoke(&webview, "sim_set_speed", json!({ "speed": "x2" }));
    assert_eq!(frame["hud"]["speed"], "x2");
    let frame = invoke(&webview, "sim_set_speed", json!({ "speed": "paused" }));
    assert_eq!(frame["hud"]["speed"], "paused");

    // 地图上落一格道路
    let result = invoke(
        &webview,
        "sim_dispatch",
        json!({ "command": {
            "type": "PlaceRoadPath",
            "start": { "x": 10, "y": 10 },
            "end": { "x": 10, "y": 10 },
            "bend": "horizontal_first"
        }}),
    );
    assert_eq!(result["ok"], true, "铺路应成功：{result}");
    assert_eq!(result["accepted_tiles"].as_array().map(Vec::len), Some(1));

    let after = invoke(&webview, "sim_get_full_snapshot", json!({}));
    let treasury_after = after["hud"]["treasury_cents"].as_i64().expect("国库余额");
    assert!(treasury_after < treasury_before, "铺路后国库应扣款");
}
