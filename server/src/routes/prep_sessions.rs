use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::Json;
use chrono::NaiveDate;
use serde::Deserialize;

use crate::dto::{CreatePrepSessionDto, PrepSessionDto, PrepTaskDto, UpdatePrepSessionDto};
use crate::error::AppError;
use crate::services::meal_service::MealService;
use crate::services::prep_session_service::PrepSessionService;
use crate::services::prep_state::{meal_prep as derive_meal_prep, ServingPrepDto};
use crate::AppState;

#[derive(Deserialize)]
pub struct PrepRangeQuery {
    pub start: Option<String>,
    pub end: Option<String>,
}

#[derive(Deserialize)]
pub struct CompleteTaskBody {
    pub completed: bool,
}

fn parse_date_param(name: &str, value: Option<String>) -> Result<NaiveDate, AppError> {
    let value = value.ok_or_else(|| {
        AppError::BadRequest(format!(
            "The {name} query parameter is required (YYYY-MM-DD)"
        ))
    })?;
    NaiveDate::parse_from_str(&value, "%Y-%m-%d").map_err(|_| {
        AppError::BadRequest(format!(
            "The {name} query parameter must be a date in YYYY-MM-DD form"
        ))
    })
}

pub async fn list(
    State(state): State<AppState>,
    Query(params): Query<PrepRangeQuery>,
) -> Result<Json<Vec<PrepSessionDto>>, AppError> {
    let start = parse_date_param("start", params.start)?;
    let end = parse_date_param("end", params.end)?;
    if start > end {
        return Err(AppError::BadRequest(
            "The start query parameter must not be after end".to_string(),
        ));
    }
    PrepSessionService::list_for_date_range(&state.db, start, end)
        .await
        .map(Json)
        .map_err(AppError::from)
}

pub async fn get_one(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<PrepSessionDto>, AppError> {
    PrepSessionService::get_by_id(&state.db, &id)
        .await?
        .map(Json)
        .ok_or_else(|| AppError::NotFound("Prep session not found".to_string()))
}

pub async fn create(
    State(state): State<AppState>,
    Json(data): Json<CreatePrepSessionDto>,
) -> Result<(StatusCode, Json<PrepSessionDto>), AppError> {
    PrepSessionService::create(&state.db, data)
        .await
        .map(|s| (StatusCode::CREATED, Json(s)))
        .map_err(AppError::from)
}

pub async fn update(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(data): Json<UpdatePrepSessionDto>,
) -> Result<Json<PrepSessionDto>, AppError> {
    PrepSessionService::update(&state.db, id, data)
        .await
        .map(Json)
        .map_err(AppError::from)
}

pub async fn remove(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<StatusCode, AppError> {
    PrepSessionService::delete(&state.db, id)
        .await
        .map(|()| StatusCode::NO_CONTENT)
        .map_err(AppError::from)
}

pub async fn complete_task(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<CompleteTaskBody>,
) -> Result<Json<PrepTaskDto>, AppError> {
    PrepSessionService::set_task_completed(&state.db, &id, body.completed)
        .await
        .map(Json)
        .map_err(AppError::from)
}

pub async fn meal_prep(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Vec<ServingPrepDto>>, AppError> {
    let meal = MealService::get_by_id(&state.db, id)
        .await?
        .ok_or_else(|| AppError::NotFound("Meal not found".to_string()))?;
    let sessions =
        PrepSessionService::list_serving_meals(&state.db, std::slice::from_ref(&meal.id)).await?;
    derive_meal_prep(&meal, &sessions)
        .map(Json)
        .map_err(AppError::from)
}
