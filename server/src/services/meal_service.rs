use std::collections::HashSet;

use chrono::NaiveDate;
use sea_orm::*;

use crate::dto::{CreateMealDto, PersonServingDto, UpdateMealDto};
use crate::entities::meal::{self, Entity as Meal};
use crate::services::normalize::trim_adhoc_item_names;
use crate::services::prep_session_service::{detach_meal_from_tasks, remove_meal_from_tasks};
use crate::services::prep_state::task_covers_serving;
use crate::services::service_error::{check_servings_counts, ServiceError, ValidationError};
use crate::services::{begin_write, to_json};

pub struct MealService;

/// Parse a meal date sent as `YYYY-MM-DD`.
fn parse_meal_date(date: &str) -> Result<NaiveDate, ValidationError> {
    NaiveDate::parse_from_str(date, "%Y-%m-%d")
        .map_err(|_| ValidationError::InvalidDate(date.to_string()))
}

impl MealService {
    pub async fn get_all_for_date_range(
        db: &DatabaseConnection,
        start_date: String,
        end_date: String,
    ) -> Result<Vec<meal::Model>, DbErr> {
        let start = NaiveDate::parse_from_str(&start_date, "%Y-%m-%d")
            .map_err(|e| DbErr::Custom(format!("Invalid start_date format: {}", e)))?;
        let end = NaiveDate::parse_from_str(&end_date, "%Y-%m-%d")
            .map_err(|e| DbErr::Custom(format!("Invalid end_date format: {}", e)))?;

        Meal::find()
            .filter(meal::Column::Date.gte(start))
            .filter(meal::Column::Date.lte(end))
            .order_by_asc(meal::Column::Date)
            .order_by_asc(meal::Column::OrderIndex)
            // Two meals may share a date and slot, and the shopping list
            // takes its display names and source order from this order.
            .order_by_asc(meal::Column::CreatedAt)
            .order_by_asc(meal::Column::Id)
            .all(db)
            .await
    }

    pub async fn get_by_id(
        db: &DatabaseConnection,
        id: String,
    ) -> Result<Option<meal::Model>, DbErr> {
        Meal::find_by_id(id).one(db).await
    }

    /// Creates a meal and counts one plan for each distinct recipe it serves.
    /// The meal row and the counters commit together or not at all.
    pub async fn create(
        db: &DatabaseConnection,
        mut data: CreateMealDto,
    ) -> Result<meal::Model, ServiceError> {
        check_servings_counts(&data.servings)?;
        trim_adhoc_item_names(&mut data.servings)?;
        let date = parse_meal_date(&data.date)?;
        let now = chrono::Utc::now();

        let meal = meal::ActiveModel {
            id: Set(uuid::Uuid::new_v4().to_string()),
            date: Set(date),
            meal_type: Set(data.meal_type),
            order_index: Set(data.order_index),
            servings: Set(to_json(&data.servings)?),
            created_at: Set(now),
            updated_at: Set(now),
        };

        let txn = begin_write(db).await?;
        let result = meal.insert(&txn).await?;
        let ids = collect_recipe_ids(&data.servings);
        increment_recipe_usage(&txn, ids.iter().map(String::as_str)).await?;
        txn.commit().await?;

        Ok(result)
    }

    /// Updates a meal. When the servings change, recipes that left the meal
    /// lose one plan and recipes that joined it gain one. When the stored
    /// servings cannot be read, no recipe's count changes and a warning
    /// names the meal. The meal row and the counters commit together or not
    /// at all. A finished prep task stops covering the meal when the new servings hold
    /// food it covers that the stored servings did not, and a task for a recipe
    /// that leaves the meal stops covering it.
    pub async fn update(
        db: &DatabaseConnection,
        id: String,
        mut data: UpdateMealDto,
    ) -> Result<meal::Model, ServiceError> {
        // Every check runs before the transaction opens.
        if let Some(servings) = &mut data.servings {
            check_servings_counts(servings)?;
            trim_adhoc_item_names(servings)?;
        }
        let date = data.date.as_deref().map(parse_meal_date).transpose()?;

        // Lock before reading, so the stored servings cannot change before the
        // counters move.
        let txn = begin_write(db).await?;
        let existing = Meal::find_by_id(id)
            .one(&txn)
            .await?
            .ok_or(DbErr::RecordNotFound("Meal not found".to_string()))?;

        // Counters move only when both the old and the new recipe sets are
        // known; otherwise a recipe in both could be counted twice.
        if let Some(new_servings) = &data.servings {
            if let Some(old_ids) = stored_recipe_ids(&existing) {
                let new_ids = collect_recipe_ids(new_servings);
                decrement_recipe_usage(&txn, old_ids.difference(&new_ids).map(String::as_str))
                    .await?;
                increment_recipe_usage(&txn, new_ids.difference(&old_ids).map(String::as_str))
                    .await?;
            }
        }

        // A finished task stops covering the meal when the new servings hold a
        // person's food that the task covers and the stored servings did not,
        // because the task was not done for that food. Removing a person or
        // changing only a count, note or day-of note adds no such food. Unreadable
        // stored servings count as holding none. A task for a recipe that is gone
        // from every serving stops covering the meal whether or not it is done.
        if let Some(new_servings) = &data.servings {
            let stored = stored_servings(&existing);
            let old_servings = stored.as_deref().unwrap_or_default();
            let new_ids = collect_recipe_ids(new_servings);
            let old_ids = stored.as_deref().map(collect_recipe_ids);
            detach_meal_from_tasks(&txn, &existing.id, |task| {
                if let Some(recipe_id) = &task.recipe_id {
                    let gone = match &old_ids {
                        Some(old) => old.contains(recipe_id) && !new_ids.contains(recipe_id),
                        None => !new_ids.contains(recipe_id),
                    };
                    if gone {
                        return true;
                    }
                }
                if task.completed_at.is_none() {
                    return false;
                }
                let people: Vec<String> =
                    serde_json::from_str(&task.person_ids).unwrap_or_default();
                let covered_before =
                    covered_foods(old_servings, task.recipe_id.as_deref(), &people);
                let covered_after = covered_foods(new_servings, task.recipe_id.as_deref(), &people);
                !covered_after.is_subset(&covered_before)
            })
            .await?;
        }

        let mut meal: meal::ActiveModel = existing.into();

        if let Some(date) = date {
            meal.date = Set(date);
        }
        if let Some(meal_type) = data.meal_type {
            meal.meal_type = Set(meal_type);
        }
        if let Some(order_index) = data.order_index {
            meal.order_index = Set(order_index);
        }
        if let Some(ref servings) = data.servings {
            meal.servings = Set(to_json(servings)?);
        }

        meal.updated_at = Set(chrono::Utc::now());

        let updated = meal.update(&txn).await?;
        txn.commit().await?;
        Ok(updated)
    }

    /// Deletes a meal and removes one plan from each distinct recipe it
    /// served. When the stored servings cannot be read, no recipe's count
    /// changes and a warning names the meal. The meal's id also leaves every
    /// prep task that listed it, and a task left with no meals stays. The
    /// deletion, the counters and the prep tasks commit together or not at
    /// all.
    pub async fn delete(db: &DatabaseConnection, id: String) -> Result<(), DbErr> {
        // Lock before reading, so the stored servings cannot change before the
        // counters move.
        let txn = begin_write(db).await?;
        let existing = Meal::find_by_id(id)
            .one(&txn)
            .await?
            .ok_or(DbErr::RecordNotFound("Meal not found".to_string()))?;

        if let Some(ids) = stored_recipe_ids(&existing) {
            decrement_recipe_usage(&txn, ids.iter().map(String::as_str)).await?;
        }

        remove_meal_from_tasks(&txn, &existing.id).await?;
        existing.delete(&txn).await?;
        txn.commit().await?;
        Ok(())
    }
}

/// Returns a stored meal's servings. When the stored JSON cannot be read, it
/// logs a warning naming the meal and returns `None`.
fn stored_servings(meal: &meal::Model) -> Option<Vec<PersonServingDto>> {
    match serde_json::from_str::<Vec<PersonServingDto>>(&meal.servings) {
        Ok(servings) => Some(servings),
        Err(e) => {
            tracing::warn!(
                meal_id = %meal.id,
                error = %e,
                "stored meal servings are not valid JSON; recipe plan counts left unchanged"
            );
            None
        }
    }
}

/// Returns the recipe ids in a stored meal's servings, or `None` when they
/// cannot be read; the caller's write still goes ahead but leaves every
/// recipe's count unchanged.
fn stored_recipe_ids(meal: &meal::Model) -> Option<HashSet<String>> {
    stored_servings(meal).map(|servings| collect_recipe_ids(&servings))
}

/// Returns the identity of each serving that a task with this recipe and
/// people covers. A serving's identity is its person plus its food: the recipe
/// id, or the serialized items of an ad-hoc serving.
fn covered_foods(
    servings: &[PersonServingDto],
    task_recipe_id: Option<&str>,
    task_person_ids: &[String],
) -> HashSet<(String, String)> {
    servings
        .iter()
        .filter_map(|s| {
            let (person_id, recipe_id, food) = match s {
                PersonServingDto::Recipe {
                    person_id,
                    recipe_id,
                    ..
                } => (
                    person_id,
                    Some(recipe_id.as_str()),
                    format!("recipe:{recipe_id}"),
                ),
                PersonServingDto::Adhoc {
                    person_id,
                    adhoc_items,
                    ..
                } => (
                    person_id,
                    None,
                    format!(
                        "adhoc:{}",
                        serde_json::to_string(adhoc_items).unwrap_or_default()
                    ),
                ),
            };
            task_covers_serving(task_recipe_id, task_person_ids, recipe_id, person_id)
                .then(|| (person_id.clone(), food))
        })
        .collect()
}

/// Collect unique recipe IDs from a list of servings
fn collect_recipe_ids(servings: &[PersonServingDto]) -> HashSet<String> {
    servings
        .iter()
        .filter_map(|s| match s {
            PersonServingDto::Recipe { recipe_id, .. } => Some(recipe_id.clone()),
            _ => None,
        })
        .collect()
}

// Each counter changes in one UPDATE statement, so the read and the
// arithmetic happen under SQLite's write lock and concurrent meal writes
// cannot lose a count. An id with no recipe row matches nothing.

/// Increments times_planned and sets last_planned for each recipe id.
async fn increment_recipe_usage<'a, C: ConnectionTrait>(
    db: &C,
    recipe_ids: impl IntoIterator<Item = &'a str>,
) -> Result<(), DbErr> {
    let now = chrono::Utc::now();
    for recipe_id in recipe_ids {
        db.execute(Statement::from_sql_and_values(
            DatabaseBackend::Sqlite,
            "UPDATE recipes SET times_planned = times_planned + 1, last_planned = ?, \
             updated_at = ? WHERE id = ?",
            [now.into(), now.into(), recipe_id.into()],
        ))
        .await?;
    }
    Ok(())
}

/// Decrements times_planned for each recipe id, never below 0.
async fn decrement_recipe_usage<'a, C: ConnectionTrait>(
    db: &C,
    recipe_ids: impl IntoIterator<Item = &'a str>,
) -> Result<(), DbErr> {
    let now = chrono::Utc::now();
    for recipe_id in recipe_ids {
        db.execute(Statement::from_sql_and_values(
            DatabaseBackend::Sqlite,
            "UPDATE recipes SET times_planned = MAX(times_planned - 1, 0), updated_at = ? \
             WHERE id = ?",
            [now.into(), recipe_id.into()],
        ))
        .await?;
    }
    Ok(())
}
