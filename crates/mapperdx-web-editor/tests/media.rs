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
