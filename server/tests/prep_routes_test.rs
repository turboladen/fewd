// HTTP-level tests for prep sessions, task completion and a meal's prep state.

use axum::body::{to_bytes, Body};
use axum::http::{Request, StatusCode};
use axum::Router;
use fewd_lib::routes::api_routes;
use fewd_lib::services::recipe_service::RecipeService;
use fewd_lib::AppState;
use migration::MigratorTrait;
use sea_orm::{Database, DatabaseConnection};
use serde_json::{json, Value};
use tower::ServiceExt;

async fn setup_db() -> DatabaseConnection {
    let db = Database::connect("sqlite::memory:")
        .await
        .expect("in-memory sqlite connects");
    migration::Migrator::up(&db, None)
        .await
        .expect("migrations run on empty DB");
    db
}

fn app(db: &DatabaseConnection) -> Router {
    Router::new()
        .nest("/api", api_routes())
        .with_state(AppState { db: db.clone() })
}

async fn send(
    db: &DatabaseConnection,
    method: &str,
    uri: &str,
    content_type: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(content_type) = content_type {
        builder = builder.header("content-type", content_type);
    }
    let body = body.map_or_else(Body::empty, |b| Body::from(b.to_string()));
    let response = app(db)
        .oneshot(builder.body(body).expect("request builds"))
        .await
        .expect("router responds");
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body reads");
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn json_call(
    db: &DatabaseConnection,
    method: &str,
    uri: &str,
    body: Value,
) -> (StatusCode, Value) {
    send(db, method, uri, Some("application/json"), Some(body)).await
}

async fn get(db: &DatabaseConnection, uri: &str) -> (StatusCode, Value) {
    send(db, "GET", uri, None, None).await
}

// Creates a person and a recipe, then a dinner on 2026-01-05 that serves the
// recipe to the person. Returns (meal id, person id, recipe id).
async fn seed_meal(db: &DatabaseConnection) -> (String, String, String) {
    let (status, person) = json_call(
        db,
        "POST",
        "/api/people",
        json!({
            "name": "Alice", "birthdate": "2015-04-01", "dietary_goals": null,
            "dislikes": [], "favorites": [], "notes": null,
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{person}");
    let person_id = person["id"].as_str().expect("person id").to_string();

    let recipe = RecipeService::create(
        db,
        serde_json::from_value(json!({
            "name": "Lasagna", "description": null, "source": "manual",
            "source_url": null, "parent_recipe_id": null, "prep_time": null,
            "cook_time": null, "total_time": null, "servings": 4,
            "portion_size": null, "instructions": "Bake", "ingredients": [],
            "nutrition_per_serving": null, "tags": [], "notes": null,
            "icon": null, "keeps_days": null, "freezer_friendly": null,
            "make_ahead_notes": null,
        }))
        .expect("recipe dto"),
    )
    .await
    .expect("seed recipe");

    let (status, meal) = json_call(
        db,
        "POST",
        "/api/meals",
        json!({
            "date": "2026-01-05", "meal_type": "Dinner", "order_index": 2,
            "servings": [{
                "food_type": "recipe", "person_id": person_id,
                "recipe_id": recipe.id, "servings_count": 1.0, "notes": null,
            }],
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{meal}");
    (
        meal["id"].as_str().expect("meal id").to_string(),
        person_id,
        recipe.id,
    )
}

async fn create_session(db: &DatabaseConnection, body: Value) -> Value {
    let (status, session) = json_call(db, "POST", "/api/prep-sessions", body).await;
    assert_eq!(status, StatusCode::CREATED, "{session}");
    session
}

fn task_body(text: &str, meal_id: &str) -> Value {
    json!({ "text": text, "meal_ids": [meal_id] })
}

#[tokio::test]
async fn create_then_get_returns_the_session_with_its_tasks() {
    let db = setup_db().await;
    let (meal_id, _, _) = seed_meal(&db).await;
    let created = create_session(
        &db,
        json!({
            "date": "2026-01-04", "title": "Sunday prep", "notes": "Start early",
            "tasks": [task_body("Brown the beef", &meal_id)],
        }),
    )
    .await;
    assert_eq!(created["title"], "Sunday prep");
    assert_eq!(created["tasks"][0]["text"], "Brown the beef");

    let uri = format!("/api/prep-sessions/{}", created["id"].as_str().unwrap());
    let (status, fetched) = get(&db, &uri).await;
    assert_eq!(status, StatusCode::OK, "{fetched}");
    assert_eq!(fetched, created);
}

#[tokio::test]
async fn list_returns_the_sessions_in_the_inclusive_range() {
    let db = setup_db().await;
    for (date, title) in [
        ("2026-01-03", "Before"),
        ("2026-01-04", "In"),
        ("2026-01-09", "After"),
    ] {
        create_session(&db, json!({ "date": date, "title": title })).await;
    }

    let (status, body) = get(&db, "/api/prep-sessions?start=2026-01-04&end=2026-01-08").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let titles: Vec<&str> = body
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, ["In"]);
}

#[tokio::test]
async fn list_rejects_a_bad_or_missing_range_naming_the_parameter() {
    let db = setup_db().await;
    for (uri, param) in [
        ("/api/prep-sessions?end=2026-01-08", "start"),
        ("/api/prep-sessions?start=2026-01-04", "end"),
        ("/api/prep-sessions?start=nope&end=2026-01-08", "start"),
        ("/api/prep-sessions?start=2026-01-04&end=2026-13-40", "end"),
    ] {
        let (status, body) = get(&db, uri).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{uri}: {body}");
        assert!(
            body["message"].as_str().unwrap_or_default().contains(param),
            "{uri}: {body}"
        );
    }
    let (status, body) = get(&db, "/api/prep-sessions?start=2026-01-09&end=2026-01-04").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
}

#[tokio::test]
async fn create_with_a_blank_title_answers_400() {
    let db = setup_db().await;
    let (status, body) = json_call(
        &db,
        "POST",
        "/api/prep-sessions",
        json!({ "date": "2026-01-04", "title": "  " }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
}

#[tokio::test]
async fn completing_a_task_makes_the_meal_prepped() {
    let db = setup_db().await;
    let (meal_id, person_id, _) = seed_meal(&db).await;
    let session = create_session(
        &db,
        json!({
            "date": "2026-01-04", "title": "Prep",
            "tasks": [task_body("Make sauce", &meal_id)],
        }),
    )
    .await;
    let task_id = session["tasks"][0]["id"].as_str().unwrap();

    let (status, task) = json_call(
        &db,
        "PUT",
        &format!("/api/prep-tasks/{task_id}/complete"),
        json!({ "completed": true }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{task}");
    assert!(task["completed_at"].is_string(), "{task}");

    let (status, prep) = get(&db, &format!("/api/meals/{meal_id}/prep")).await;
    assert_eq!(status, StatusCode::OK, "{prep}");
    assert_eq!(prep[0]["person_id"], person_id);
    assert_eq!(prep[0]["state"], "prepped");

    let (_, task) = json_call(
        &db,
        "PUT",
        &format!("/api/prep-tasks/{task_id}/complete"),
        json!({ "completed": false }),
    )
    .await;
    assert!(task["completed_at"].is_null(), "{task}");
}

#[tokio::test]
async fn meal_prep_reports_not_prepped_with_the_outstanding_task() {
    let db = setup_db().await;
    let (meal_id, _, _) = seed_meal(&db).await;
    create_session(
        &db,
        json!({
            "date": "2026-01-04", "title": "Prep",
            "tasks": [task_body("Make sauce", &meal_id)],
        }),
    )
    .await;

    let (status, prep) = get(&db, &format!("/api/meals/{meal_id}/prep")).await;
    assert_eq!(status, StatusCode::OK, "{prep}");
    assert_eq!(prep[0]["state"], "not_prepped");
    assert_eq!(prep[0]["outstanding"][0]["text"], "Make sauce");
}

#[tokio::test]
async fn skipping_through_put_stamps_skipped_at() {
    let db = setup_db().await;
    let session = create_session(&db, json!({ "date": "2026-01-04", "title": "Prep" })).await;
    let uri = format!("/api/prep-sessions/{}", session["id"].as_str().unwrap());

    let (status, body) = json_call(&db, "PUT", &uri, json!({ "skipped": true })).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body["skipped_at"].is_string(), "{body}");
    let (_, stored) = get(&db, &uri).await;
    assert_eq!(stored["skipped_at"], body["skipped_at"]);
}

#[tokio::test]
async fn unskipping_through_put_clears_skipped_at() {
    let db = setup_db().await;
    let session = create_session(&db, json!({ "date": "2026-01-04", "title": "Prep" })).await;
    let uri = format!("/api/prep-sessions/{}", session["id"].as_str().unwrap());
    json_call(&db, "PUT", &uri, json!({ "skipped": true })).await;

    let (status, body) = json_call(&db, "PUT", &uri, json!({ "skipped": false })).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body["skipped_at"].is_null(), "{body}");
    let (_, stored) = get(&db, &uri).await;
    assert!(stored["skipped_at"].is_null(), "{stored}");
}

#[tokio::test]
async fn put_replacing_tasks_keeps_completion_for_unchanged_text() {
    let db = setup_db().await;
    let (meal_id, _, _) = seed_meal(&db).await;
    let session = create_session(
        &db,
        json!({
            "date": "2026-01-04", "title": "Prep",
            "tasks": [task_body("Make sauce", &meal_id), task_body("Grate cheese", &meal_id)],
        }),
    )
    .await;
    let first = session["tasks"][0]["id"].as_str().unwrap();
    json_call(
        &db,
        "PUT",
        &format!("/api/prep-tasks/{first}/complete"),
        json!({ "completed": true }),
    )
    .await;
    let uri = format!("/api/prep-sessions/{}", session["id"].as_str().unwrap());

    let (status, body) = json_call(
        &db,
        "PUT",
        &uri,
        json!({ "tasks": [task_body("Make sauce", &meal_id), task_body("Slice bread", &meal_id)] }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body["tasks"][0]["completed_at"].is_string(), "{body}");
    assert!(body["tasks"][1]["completed_at"].is_null(), "{body}");
    let (_, stored) = get(&db, &uri).await;
    assert_eq!(stored, body);
}

#[tokio::test]
async fn delete_removes_the_session() {
    let db = setup_db().await;
    let session = create_session(&db, json!({ "date": "2026-01-04", "title": "Prep" })).await;
    let uri = format!("/api/prep-sessions/{}", session["id"].as_str().unwrap());

    let (status, _) = send(&db, "DELETE", &uri, None, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = get(&db, &uri).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn unknown_ids_answer_404_on_every_route() {
    let db = setup_db().await;
    let session_uri = "/api/prep-sessions/missing";
    let (status, _) = get(&db, session_uri).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "GET session");
    let (status, _) = json_call(&db, "PUT", session_uri, json!({ "title": "x" })).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "PUT session");
    let (status, _) = send(&db, "DELETE", session_uri, None, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "DELETE session");
    let (status, _) = json_call(
        &db,
        "PUT",
        "/api/prep-tasks/missing/complete",
        json!({ "completed": true }),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "PUT task complete");
    let (status, _) = get(&db, "/api/meals/missing/prep").await;
    assert_eq!(status, StatusCode::NOT_FOUND, "GET meal prep");
}

#[tokio::test]
async fn a_form_post_to_prep_sessions_answers_403() {
    let db = setup_db().await;
    let (status, body) = send(
        &db,
        "POST",
        "/api/prep-sessions",
        Some("application/x-www-form-urlencoded"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
}
