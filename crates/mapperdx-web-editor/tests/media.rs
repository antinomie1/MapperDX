use mapperdx_web_editor::web_editor_rpc;
use serde_json::{Value, json};

fn rpc(method: &str, args: Value) -> Value {
    serde_json::from_str(&web_editor_rpc(method, &args.to_string())).unwrap()
}

#[test]
fn load_maidata_resets_stale_media_and_allows_shorter_track() {
    rpc(
        "web.loadMaidata",
        json!({
            "name": "maidata.txt",
            "text": "&inote_5=(120){4}\n1,2,3,4,\nE\n",
            "resetMedia": true
        }),
    );
    let long = rpc(
        "web.setMediaMeta",
        json!({
            "bgmName": "old_track.mp3",
            "audioDurationSec": 120.0,
            "coverName": "old_bg.png"
        }),
    );
    assert_eq!(long["durationSec"], json!(120.0));

    // 覆盖为更短的新音频时，durationSec 应同步缩短而不是沿用旧最大值
    let shorter = rpc(
        "web.setMediaMeta",
        json!({
            "bgmName": "new_track.mp3",
            "audioDurationSec": 45.0
        }),
    );
    assert_eq!(shorter["durationSec"], json!(45.0));

    // 加载新谱面文件夹（resetMedia=true）应彻底清空旧音频、封面与音频时长
    let reloaded = rpc(
        "web.loadMaidata",
        json!({
            "name": "maidata.txt",
            "text": "&inote_5=(120){4}\n1,2,\nE\n",
            "resetMedia": true
        }),
    );
    assert_eq!(reloaded["bgmPath"], Value::Null);
    assert_eq!(reloaded["coverPath"], Value::Null);
    assert!(reloaded["snapshot"]["durationSec"].as_f64().unwrap() < 10.0);

    // 仅清空媒体元数据时也应归零
    rpc(
        "web.setMediaMeta",
        json!({ "bgmName": "tmp.ogg", "audioDurationSec": 30.0, "coverName": "tmp.jpg" }),
    );
    let cleared = rpc(
        "web.setMediaMeta",
        json!({ "clearBgm": true, "clearCover": true }),
    );
    assert!(cleared["durationSec"].as_f64().unwrap() < 10.0);
    let init = rpc("app.init", json!({}));
    assert_eq!(init["bgmPath"], Value::Null);
    assert_eq!(init["coverPath"], Value::Null);
}

#[test]
fn load_maidata_auto_enables_alpha_when_detected() {
    let mut settings = rpc("app.init", json!({}))["settings"].clone();
    settings["enable_alpha_syntax"] = json!(false);
    settings["player"]["enable_alpha_effects"] = json!(false);
    rpc("settings.patch", json!({ "settings": settings }));

    // 纯标准谱面保持关闭
    let plain = rpc(
        "web.loadMaidata",
        json!({
            "name": "maidata.txt",
            "text": "&inote_4=(120){4}\n1,2,3,4,\nE\n",
            "resetMedia": true
        }),
    );
    assert_eq!(plain["settings"]["enable_alpha_syntax"], json!(false));

    // 加载首个非空难度即含 Alpha 语法的谱面时，自动开启 Alpha 模式
    let alpha_doc = rpc(
        "web.loadMaidata",
        json!({
            "name": "maidata.txt",
            "text": "&inote_4=(120){4}\n1,2,3,4,\nE\n&inote_5=(120){4}\n<SHATTER*0.5>\n1d,2,\nE\n",
            "resetMedia": true
        }),
    );
    assert_eq!(alpha_doc["settings"]["enable_alpha_syntax"], json!(true));
    assert_eq!(
        alpha_doc["settings"]["player"]["enable_alpha_effects"],
        json!(true)
    );
    assert!(
        alpha_doc["snapshot"]["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .all(|d| !d["message"].as_str().unwrap_or("").contains("未开启 Alpha")),
        "自动开启 Alpha 后不应残留未开启警告"
    );

    // 切到标准难度再手动关闭后，切回 Alpha 难度仍会自动开启
    settings["enable_alpha_syntax"] = json!(false);
    settings["player"]["enable_alpha_effects"] = json!(false);
    rpc("settings.patch", json!({ "settings": settings }));
    let switched_plain = rpc("chart.setDifficulty", json!({ "slot": 4 }));
    assert_eq!(switched_plain["settings"], Value::Null);
    let switched_alpha = rpc("chart.setDifficulty", json!({ "slot": 5 }));
    assert_eq!(switched_alpha["settings"]["enable_alpha_syntax"], json!(true));
}
