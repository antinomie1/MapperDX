use mapperdx_web_editor::web_editor_rpc;
use serde_json::{Value, json};

fn rpc(method: &str, args: Value) -> Value {
    serde_json::from_str(&web_editor_rpc(method, &args.to_string())).unwrap()
}

#[test]
fn alpha_muri_follows_auto_check_and_manual_reruns() {
    let mut settings = rpc("app.init", json!({}))["settings"].clone();
    settings["enable_alpha_syntax"] = json!(true);
    settings["player"]["show_muri_overlay"] = json!(true);
    rpc("settings.patch", json!({ "settings": settings }));

    let chart = json!({ "text": "(120){4}\n1dh[2:1],1d,,\nE\n" });
    let auto = rpc("chart.update", chart.clone());
    assert_eq!(auto["muri"]["summary"]["overlap"], 1);
    assert_eq!(auto["diagnostics"][0]["source"], "muri");

    settings["auto_muri_analysis"] = json!(false);
    rpc("settings.patch", json!({ "settings": settings }));
    assert_eq!(rpc("chart.update", chart)["muri"]["items"], json!([]));
    let manual = rpc("muri.run", json!({}));
    assert_eq!(manual["snapshot"]["muri"], auto["muri"]);
    assert_eq!(manual["snapshot"]["diagnostics"], auto["diagnostics"]);
}
