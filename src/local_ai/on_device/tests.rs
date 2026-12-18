use std::sync::atomic::AtomicBool;

use super::*;
use crate::local_ai::catalogue::{MIX_RULES, SPEECH_TO_TEXT, TEXT_ENCODER};

fn music() -> Vec<Offered> {
    ["mixes", "music_search"]
        .into_iter()
        .map(|feature| Offered {
            feature,
            models: vec![TEXT_ENCODER, MIX_RULES],
        })
        .collect()
}

#[test]
fn a_device_gets_each_model_once_and_only_the_files_offered() {
    let offered = music();
    let ids: Vec<&str> = models(&offered).iter().map(|m| m.id).collect();
    assert_eq!(ids, ["text-encoder-1", "mix-rules-1"]);
    assert_eq!(
        file(&offered, "mix-rules-1.bpk").map(|f| f.bytes),
        Some(MIX_RULES.files[0].bytes)
    );
    assert!(file(&offered, "text-encoder-1-tokenizer.json").is_some());
    // Another model of the catalogue, a path, and anything while nothing's offered: none.
    assert_eq!(file(&offered, SPEECH_TO_TEXT.files[0].name), None);
    assert_eq!(file(&offered, "../text-encoder-1.bpk"), None);
    assert_eq!(file(&[], "mix-rules-1.bpk"), None);
}

#[test]
fn the_version_changes_with_anything_a_device_kept_depends_on() {
    let offered = music();
    let on = version(true, &offered, "");
    assert_eq!(on.len(), 16);
    assert_eq!(on, version(true, &offered, ""), "the same for the same");
    assert_ne!(on, version(false, &offered, ""));
    assert_ne!(on, version(true, &offered[..1], ""));
    assert_ne!(on, version(true, &[], ""));
    assert_ne!(on, version(true, &offered, "libraries:1"));
}

#[tokio::test]
async fn the_event_comes_once_it_is_on_and_stays_after_it_goes_off() {
    let pool = crate::db::open_in_memory().await;
    let folder = Path::new("/path/to/no/models");
    let shown = AtomicBool::new(false);
    assert_eq!(event(&pool, "", folder, &shown).await.unwrap(), None);
    let set = |value: &'static str| {
        let pool = pool.clone();
        async move {
            sqlx::query(
                "INSERT INTO settings (name, value, updated_at) VALUES (?, ?, 0)
                 ON CONFLICT (name) DO UPDATE SET value = excluded.value",
            )
            .bind(SETTING)
            .bind(value)
            .execute(&pool)
            .await
            .unwrap();
        }
    };
    set("on").await;
    let on = event(&pool, "", folder, &shown).await.unwrap().unwrap();
    assert_eq!(
        on,
        serde_json::json!({ "version": version(true, &[], "") }).to_string()
    );
    let other = event(&pool, "libraries:2", folder, &shown).await.unwrap();
    assert_ne!(other.as_deref(), Some(on.as_str()));
    set("off").await;
    let off = event(&pool, "", folder, &shown).await.unwrap().unwrap();
    assert_ne!(off, on);
    // A stream opened while it's off hears nothing.
    let fresh = AtomicBool::new(false);
    assert_eq!(event(&pool, "", folder, &fresh).await.unwrap(), None);
}
