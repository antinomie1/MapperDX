use mapperdx_web_editor::{web_editor_rpc, web_editor_sfx_events};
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

#[test]
fn web_editor_sfx_events_are_deduplicated() {
    rpc("app.init", json!({}));
    rpc(
        "chart.update",
        json!({ "text": "(120){4}\n1/3/5/7,B1f/B5f,1-3[4:1]*-5[4:1],,\nE\n" }),
    );
    let events: Vec<(f64, String, f64)> = serde_json::from_str(&web_editor_sfx_events()).unwrap();
    let t0_answer = events
        .iter()
        .filter(|(t, k, _)| t.abs() < 1e-6 && k == "answer")
        .count();
    let t0_tap = events
        .iter()
        .filter(|(t, k, _)| t.abs() < 1e-6 && k == "tap")
        .count();
    let t05_hanabi = events
        .iter()
        .filter(|(t, k, _)| (*t - 0.5).abs() < 1e-6 && k == "hanabi")
        .count();
    let t15_slide = events
        .iter()
        .filter(|(t, k, _)| (*t - 1.5).abs() < 1e-6 && k == "slide")
        .count();
    assert_eq!(t0_answer, 1);
    assert_eq!(t0_tap, 1);
    assert_eq!(t05_hanabi, 1);
    assert_eq!(t15_slide, 1);
}
