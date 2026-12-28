//! What isn't kept: places and shapes that can't be, and more than there's room for.

use super::*;

#[tokio::test]
async fn bad_places_and_shapes_are_refused_one_by_one() {
    let (app, token, ..) = book().await;
    let at = |block: i64, offset: i64| json!({"block": block, "offset": offset});
    let h = || highlight(1, 1_000);
    let b = || bookmark(1, 1_000);
    let mut plain = h();
    plain.as_object_mut().unwrap().remove("text");
    let bad = vec![
        // Ranges: back to front, empty, before the start, past what a chapter has.
        with(h(), "end", at(1, 1)),
        with(h(), "end", at(1, 2)),
        with(h(), "end", at(0, 90)),
        with(h(), "start", at(-1, 0)),
        with(h(), "start", at(1, -1)),
        with(h(), "end", at(20_000, 0)),
        with(h(), "end", at(1, (8 << 20) + 1)),
        with(h(), "end", json!({"block": 1})),
        with(h(), "end", Value::Null),
        with(h(), "start", Value::Null),
        with(b(), "start", Value::Null),
        // More words than the range holds.
        with(h(), "end", at(1, 13)),
        with(h(), "text", json!("")),
        plain,
        // Chapters the book hasn't.
        with(h(), "href", json!("chapters/c002.json")),
        with(h(), "href", json!("p000.jpg")),
        with(h(), "href", json!("../manifest.json")),
        // What a mark of its kind doesn't have, or there's none of.
        with(h(), "colour", json!("#ffff00")),
        with(h(), "colour", Value::Null),
        with(h(), "kind", json!("scribble")),
        with(b(), "note", json!("a note")),
        with(b(), "colour", json!("yellow")),
        with(b(), "end", at(0, 3)),
        with(b(), "kind", Value::Null),
        with(b(), "updated", json!(-1)),
        with(b(), "updated", Value::Null),
        with(b(), "edition", json!(1)),
        // Too long.
        with(h(), "note", json!("é".repeat(4_001))),
        with(h(), "before", json!("x".repeat(201))),
        with(h(), "after", json!("x".repeat(201))),
        with(with(h(), "text", json!("x".repeat(4_001))), "end", at(2, 0)),
    ];
    let count = bad.len();
    let mut batch = bad.clone();
    batch.push(bookmark(2, 1_000));
    batch.push(with(b(), "id", json!("not a uuid")));
    batch.push(json!("not a mark"));
    let results = sent(&app, &token, batch).await;
    for (sent, result) in bad.iter().zip(&results) {
        assert_eq!(result["status"], "invalid", "{sent}: {result}");
        assert_eq!(
            (&result["id"], &result["mark"]),
            (&json!(id(1)), &Value::Null)
        );
        assert!(result["error"].is_string());
    }
    // One that's right is kept among them, and one without an id is told by its place.
    assert_eq!(results[count]["status"], "saved");
    for result in &results[count + 1..] {
        assert_eq!(
            (&result["status"], &result["id"]),
            (&json!("invalid"), &Value::Null)
        );
    }
    assert_eq!(ids(&since(&app, &token, None).await.0), [id(2)]);
}

#[tokio::test]
async fn offsets_and_lengths_count_unicode_scalar_values() {
    let (app, token, ..) = book().await;
    // One letter to a reader; two scalar values, three UTF-16 units and six bytes.
    let mark = |end: i64| {
        let mark = with(highlight(1, 1_000), "text", json!("\u{1d4d0}\u{301}"));
        with(mark, "end", json!({"block": 1, "offset": end}))
    };
    assert_eq!(one(&app, &token, mark(3)).await["status"], "invalid");
    assert_eq!(one(&app, &token, mark(4)).await["status"], "saved");
    let long = with(
        highlight(2, 1_000),
        "note",
        json!("\u{1d4d0}".repeat(4_000)),
    );
    assert_eq!(one(&app, &token, long).await["status"], "saved");
    // Italic marks count in the range and aren't in the words, so it can be the longer of the two.
    let italic = with(highlight(3, 1_000), "text", json!("a very delicate"));
    let italic = with(italic, "start", json!({"block": 1, "offset": 15}));
    let italic = with(italic, "end", json!({"block": 1, "offset": 32}));
    assert_eq!(one(&app, &token, italic).await["status"], "saved");
}

#[tokio::test]
async fn an_edition_and_a_person_have_only_so_many_marks() {
    let (app, token, pool, ..) = book().await;
    fill(&pool, 1, 1, MOST_IN_EDITION - 1, None).await;
    let results = sent(&app, &token, vec![bookmark(1, 1_000), bookmark(2, 1_000)]).await;
    assert_eq!(
        (&results[0]["status"], &results[1]["status"]),
        (&json!("saved"), &json!("full"))
    );
    // One that's there can still be changed, and one deleted makes room.
    assert_eq!(
        one(&app, &token, bookmark(1, 2_000)).await["status"],
        "saved"
    );
    one(&app, &token, deletion(1, 3_000)).await;
    assert_eq!(
        one(&app, &token, bookmark(2, 1_000)).await["status"],
        "saved"
    );
    // Bringing a deleted one back counts as another.
    assert_eq!(
        one(&app, &token, bookmark(1, 4_000)).await["status"],
        "full"
    );
    // As many as a person has in all, in other books.
    sqlx::raw_sql(
        "DELETE FROM book_marks;
         INSERT INTO book_editions (id, library_id, rel_path, format, size, modified_at,
             first_seen_generation, seen_generation, read_version, work_id, title)
             SELECT 2, library_id, 'b.epub', format, 1, 1, 1, 1, 1, work_id, 'B'
             FROM book_editions WHERE id = 1;",
    )
    .execute(&pool)
    .await
    .unwrap();
    fill(&pool, 2, 1, MOST_MARKS, None).await;
    let refused = one(&app, &token, bookmark(1, 1_000)).await;
    assert_eq!(
        (&refused["status"], &refused["mark"]),
        (&json!("full"), &Value::Null)
    );
}

#[tokio::test]
async fn a_batch_is_bounded() {
    let (app, token, ..) = book().await;
    let most: Vec<Value> = (0..100).map(|n| bookmark(n, 1_000)).collect();
    assert_eq!(sent(&app, &token, most).await.len(), 100);
    let over: Vec<Value> = (0..101).map(|n| bookmark(n, 1_000)).collect();
    let (status, _) = send(&app, &token, "POST", MARKS, json!({"marks": over})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let large = with(highlight(1, 2_000), "note", json!("x".repeat(1 << 20)));
    let (status, _) = send(&app, &token, "POST", MARKS, json!({"marks": [large]})).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    let (status, _) = send(&app, &token, "POST", MARKS, json!({"marks": "none"})).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}
