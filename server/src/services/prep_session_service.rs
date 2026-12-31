use std::collections::{HashMap, HashSet};

use chrono::{DateTime, NaiveDate, Utc};
use sea_orm::*;

use crate::dto::{
    CreatePrepSessionDto, PrepSessionDto, PrepTaskDto, PrepTaskInputDto, UpdatePrepSessionDto,
};
use crate::entities::meal::Entity as Meal;
use crate::entities::person::Entity as Person;
use crate::entities::prep_session::{self, Entity as PrepSession};
use crate::entities::prep_task::{self, Entity as PrepTask};
use crate::entities::recipe::Entity as Recipe;
use crate::services::service_error::{ServiceError, ValidationError};
use crate::services::{begin_write, to_json};

pub struct PrepSessionService;

/// A task that passed the checks that need no database, with its text
/// trimmed.
struct CheckedTask {
    input: PrepTaskInputDto,
}

/// Parse a session date sent as `YYYY-MM-DD`.
fn parse_date(date: &str) -> Result<NaiveDate, ValidationError> {
    NaiveDate::parse_from_str(date, "%Y-%m-%d")
        .map_err(|_| ValidationError::InvalidDate(date.to_string()))
}

/// Trim a required text field and reject it when nothing is left.
fn required_text(value: &str, field: &'static str) -> Result<String, ValidationError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(ValidationError::EmptyField { field });
    }
    Ok(trimmed.to_string())
}

/// Trim notes and store blank notes as absent.
fn clean_notes(notes: Option<String>) -> Option<String> {
    notes
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
}

/// Run the checks on a task list that need no database, and trim each
/// task's text. Positions in error fields count from 1.
fn check_tasks(tasks: Vec<PrepTaskInputDto>) -> Result<Vec<CheckedTask>, ValidationError> {
    tasks
        .into_iter()
        .enumerate()
        .map(|(i, mut input)| {
            let text = input.text.trim();
            if text.is_empty() {
                return Err(ValidationError::EmptyPrepTaskText {
                    field: format!("tasks[{}].text", i + 1),
                });
            }
            if let Some(minutes) = input.duration_minutes.filter(|m| *m < 1) {
                return Err(ValidationError::PrepTaskDurationTooShort {
                    field: format!("tasks[{}].duration_minutes", i + 1),
                    value: minutes,
                });
            }
            input.text = text.to_string();
            Ok(CheckedTask { input })
        })
        .collect()
}

/// Reject the first `(field, id)` pair whose id is not in `known`.
fn check_ids_exist(
    ids: Vec<(String, String)>,
    kind: &'static str,
    known: HashSet<String>,
) -> Result<(), ValidationError> {
    match ids.into_iter().find(|(_, id)| !known.contains(id)) {
        Some((field, id)) => Err(ValidationError::UnknownPrepTaskReference { field, kind, id }),
        None => Ok(()),
    }
}

/// Check that every meal, recipe and person id the tasks name exists. Runs
/// inside the write transaction, so no id can vanish before the write.
async fn check_references<C: ConnectionTrait>(
    txn: &C,
    tasks: &[CheckedTask],
) -> Result<(), ServiceError> {
    let mut meals = Vec::new();
    let mut recipes = Vec::new();
    let mut people = Vec::new();
    for (i, task) in tasks.iter().enumerate() {
        let n = i + 1;
        for (j, id) in task.input.meal_ids.iter().enumerate() {
            meals.push((format!("tasks[{n}].meal_ids[{}]", j + 1), id.clone()));
        }
        if let Some(id) = &task.input.recipe_id {
            recipes.push((format!("tasks[{n}].recipe_id"), id.clone()));
        }
        for (j, id) in task.input.person_ids.iter().enumerate() {
            people.push((format!("tasks[{n}].person_ids[{}]", j + 1), id.clone()));
        }
    }

    let known = |wanted: &[(String, String)]| -> Vec<String> {
        wanted.iter().map(|(_, id)| id.clone()).collect()
    };
    let known_meals: HashSet<String> = Meal::find()
        .filter(crate::entities::meal::Column::Id.is_in(known(&meals)))
        .all(txn)
        .await?
        .into_iter()
        .map(|m| m.id)
        .collect();
    check_ids_exist(meals, "meal", known_meals)?;
    let known_recipes: HashSet<String> = Recipe::find()
        .filter(crate::entities::recipe::Column::Id.is_in(known(&recipes)))
        .all(txn)
        .await?
        .into_iter()
        .map(|r| r.id)
        .collect();
    check_ids_exist(recipes, "recipe", known_recipes)?;
    let known_people: HashSet<String> = Person::find()
        .filter(crate::entities::person::Column::Id.is_in(known(&people)))
        .all(txn)
        .await?
        .into_iter()
        .map(|p| p.id)
        .collect();
    check_ids_exist(people, "person", known_people)?;
    Ok(())
}

/// Turn a stored task row into its DTO.
fn task_to_dto(task: prep_task::Model) -> Result<PrepTaskDto, DbErr> {
    let ids = |json: &str, column: &str| -> Result<Vec<String>, DbErr> {
        serde_json::from_str(json).map_err(|e| {
            DbErr::Custom(format!(
                "prep task {} has an unreadable {column}: {e}",
                task.id
            ))
        })
    };
    Ok(PrepTaskDto {
        meal_ids: ids(&task.meal_ids, "meal_ids")?,
        person_ids: ids(&task.person_ids, "person_ids")?,
        id: task.id,
        order_index: task.order_index,
        text: task.text,
        duration_minutes: task.duration_minutes,
        recipe_id: task.recipe_id,
        completed_at: task.completed_at,
    })
}

/// Load the tasks of the given sessions in task order and assemble the
/// session DTOs in the order of `sessions`.
async fn assemble<C: ConnectionTrait>(
    db: &C,
    sessions: Vec<prep_session::Model>,
) -> Result<Vec<PrepSessionDto>, ServiceError> {
    let session_ids: Vec<String> = sessions.iter().map(|s| s.id.clone()).collect();
    let rows = PrepTask::find()
        .filter(prep_task::Column::SessionId.is_in(session_ids))
        .order_by_asc(prep_task::Column::OrderIndex)
        .order_by_asc(prep_task::Column::Id)
        .all(db)
        .await?;
    let mut by_session: HashMap<String, Vec<PrepTaskDto>> = HashMap::new();
    for row in rows {
        let session_id = row.session_id.clone();
        by_session
            .entry(session_id)
            .or_default()
            .push(task_to_dto(row)?);
    }
    Ok(sessions
        .into_iter()
        .map(|s| PrepSessionDto {
            tasks: by_session.remove(&s.id).unwrap_or_default(),
            id: s.id,
            date: s.date.format("%Y-%m-%d").to_string(),
            title: s.title,
            notes: s.notes,
            skipped_at: s.skipped_at,
        })
        .collect())
}

async fn assemble_one<C: ConnectionTrait>(
    db: &C,
    session: prep_session::Model,
) -> Result<PrepSessionDto, ServiceError> {
    Ok(assemble(db, vec![session])
        .await?
        .pop()
        .expect("one session in, one session out"))
}

/// Whether a stored task and a new task input are the same task for the
/// purpose of carrying completion: equal text, equal recipe, and equal sets
/// of meal ids and person ids, whatever their order.
fn same_task(old: &prep_task::Model, new: &PrepTaskInputDto) -> bool {
    let id_set = |json: &str| -> Option<HashSet<String>> {
        serde_json::from_str::<Vec<String>>(json)
            .ok()
            .map(|ids| ids.into_iter().collect())
    };
    let new_set = |ids: &[String]| -> HashSet<String> { ids.iter().cloned().collect() };
    old.text == new.text
        && old.recipe_id == new.recipe_id
        && id_set(&old.meal_ids) == Some(new_set(&new.meal_ids))
        && id_set(&old.person_ids) == Some(new_set(&new.person_ids))
}

/// Insert the tasks of a session at positions 0, 1, 2, ... in list order.
/// `carried` holds the completion time each task keeps from the old list.
async fn insert_tasks<C: ConnectionTrait>(
    txn: &C,
    session_id: &str,
    tasks: Vec<CheckedTask>,
    carried: Vec<Option<DateTime<Utc>>>,
    now: DateTime<Utc>,
) -> Result<(), DbErr> {
    for (i, (task, carried)) in tasks.into_iter().zip(carried).enumerate() {
        let completed_at = match task.input.completed {
            Some(true) => Some(carried.unwrap_or(now)),
            Some(false) => None,
            None => carried,
        };
        prep_task::ActiveModel {
            id: Set(uuid::Uuid::new_v4().to_string()),
            session_id: Set(session_id.to_string()),
            order_index: Set(i as i32),
            text: Set(task.input.text),
            duration_minutes: Set(task.input.duration_minutes),
            recipe_id: Set(task.input.recipe_id),
            meal_ids: Set(to_json(&task.input.meal_ids)?),
            person_ids: Set(to_json(&task.input.person_ids)?),
            completed_at: Set(completed_at),
        }
        .insert(txn)
        .await?;
    }
    Ok(())
}

/// Delete every task of a session.
async fn delete_tasks<C: ConnectionTrait>(txn: &C, session_id: &str) -> Result<(), DbErr> {
    txn.execute(Statement::from_sql_and_values(
        DatabaseBackend::Sqlite,
        "DELETE FROM prep_tasks WHERE session_id = ?",
        [session_id.into()],
    ))
    .await?;
    Ok(())
}

impl PrepSessionService {
    /// Creates a session and its tasks in list order.
    ///
    /// # Errors
    ///
    /// Returns a validation error for a bad date, a blank title or task text,
    /// a `duration_minutes` below 1, or a meal, recipe or person id that does
    /// not exist. Nothing is stored in that case.
    pub async fn create(
        db: &DatabaseConnection,
        data: CreatePrepSessionDto,
    ) -> Result<PrepSessionDto, ServiceError> {
        let date = parse_date(&data.date)?;
        let title = required_text(&data.title, "title")?;
        let tasks = check_tasks(data.tasks)?;
        let now = Utc::now();

        let txn = begin_write(db).await?;
        check_references(&txn, &tasks).await?;
        let session = prep_session::ActiveModel {
            id: Set(uuid::Uuid::new_v4().to_string()),
            date: Set(date),
            title: Set(title),
            notes: Set(clean_notes(data.notes)),
            skipped_at: Set(None),
            created_at: Set(now),
            updated_at: Set(now),
        }
        .insert(&txn)
        .await?;
        let carried = vec![None; tasks.len()];
        insert_tasks(&txn, &session.id, tasks, carried, now).await?;
        let dto = assemble_one(&txn, session).await?;
        txn.commit().await?;
        Ok(dto)
    }

    /// Returns the session with its tasks in order, or `None` when no
    /// session has the id.
    pub async fn get_by_id(
        db: &DatabaseConnection,
        id: &str,
    ) -> Result<Option<PrepSessionDto>, ServiceError> {
        match PrepSession::find_by_id(id).one(db).await? {
            Some(session) => Ok(Some(assemble_one(db, session).await?)),
            None => Ok(None),
        }
    }

    /// Returns the sessions dated from `start` to `end` inclusive, by date.
    pub async fn list_for_date_range(
        db: &DatabaseConnection,
        start: NaiveDate,
        end: NaiveDate,
    ) -> Result<Vec<PrepSessionDto>, ServiceError> {
        let sessions = PrepSession::find()
            .filter(prep_session::Column::Date.gte(start))
            .filter(prep_session::Column::Date.lte(end))
            .order_by_asc(prep_session::Column::Date)
            .order_by_asc(prep_session::Column::CreatedAt)
            .order_by_asc(prep_session::Column::Id)
            .all(db)
            .await?;
        assemble(db, sessions).await
    }

    /// Returns the sessions with a task that serves any of the meals, each
    /// with all of its tasks.
    pub async fn list_serving_meals(
        db: &DatabaseConnection,
        meal_ids: &[String],
    ) -> Result<Vec<PrepSessionDto>, ServiceError> {
        if meal_ids.is_empty() {
            return Ok(vec![]);
        }
        // `instr` narrows the candidates in SQL. The JSON parse below is the
        // exact test, since an id may be a substring of another id.
        let mut any_meal = Condition::any();
        for id in meal_ids {
            any_meal = any_meal.add(sea_orm::sea_query::Expr::cust_with_values(
                "instr(meal_ids, ?) > 0",
                [format!("\"{id}\"")],
            ));
        }
        let wanted: HashSet<&str> = meal_ids.iter().map(String::as_str).collect();
        let mut session_ids = HashSet::new();
        for row in PrepTask::find().filter(any_meal).all(db).await? {
            let task = task_to_dto(row.clone())?;
            if task.meal_ids.iter().any(|id| wanted.contains(id.as_str())) {
                session_ids.insert(row.session_id);
            }
        }
        let sessions = PrepSession::find()
            .filter(prep_session::Column::Id.is_in(session_ids))
            .order_by_asc(prep_session::Column::Date)
            .order_by_asc(prep_session::Column::CreatedAt)
            .order_by_asc(prep_session::Column::Id)
            .all(db)
            .await?;
        assemble(db, sessions).await
    }

    /// Updates a session. A field left `None` is unchanged, and `tasks:
    /// None` leaves the task list alone. `tasks: Some(list)` replaces the
    /// whole list: each new task keeps the completion time of the first old
    /// task with the same text, recipe, meal ids and person ids (order within
    /// each list does not matter) that no earlier new task claimed, unless
    /// its `completed` is given. `skipped: Some(true)` stamps `skipped_at` with
    /// the current time and `Some(false)` clears it.
    ///
    /// # Errors
    ///
    /// Returns a validation error under the rules of [`Self::create`], and a
    /// `RecordNotFound` database error when no session has the id.
    pub async fn update(
        db: &DatabaseConnection,
        id: String,
        data: UpdatePrepSessionDto,
    ) -> Result<PrepSessionDto, ServiceError> {
        let date = data.date.as_deref().map(parse_date).transpose()?;
        let title = data
            .title
            .as_deref()
            .map(|t| required_text(t, "title"))
            .transpose()?;
        let tasks = data.tasks.map(check_tasks).transpose()?;
        let now = Utc::now();

        let txn = begin_write(db).await?;
        let existing = PrepSession::find_by_id(id)
            .one(&txn)
            .await?
            .ok_or(DbErr::RecordNotFound("Prep session not found".to_string()))?;
        if let Some(tasks) = &tasks {
            check_references(&txn, tasks).await?;
        }

        let session_id = existing.id.clone();
        let mut session: prep_session::ActiveModel = existing.into();
        if let Some(date) = date {
            session.date = Set(date);
        }
        if let Some(title) = title {
            session.title = Set(title);
        }
        if let Some(notes) = data.notes {
            session.notes = Set(clean_notes(notes));
        }
        if let Some(skipped) = data.skipped {
            session.skipped_at = Set(skipped.then_some(now));
        }
        session.updated_at = Set(now);
        let updated = session.update(&txn).await?;

        if let Some(tasks) = tasks {
            let old = PrepTask::find()
                .filter(prep_task::Column::SessionId.eq(session_id.clone()))
                .order_by_asc(prep_task::Column::OrderIndex)
                .all(&txn)
                .await?;
            let mut claimed = vec![false; old.len()];
            let carried = tasks
                .iter()
                .map(|task| {
                    let matches: Vec<usize> = (0..old.len())
                        .filter(|&i| same_task(&old[i], &task.input))
                        .collect();
                    let &first = matches.first()?;
                    let copies_sent = tasks
                        .iter()
                        .filter(|t| same_task(&old[first], &t.input))
                        .count();
                    if matches.len() > copies_sent {
                        // Copies were dropped, so which one is meant is unknown.
                        // The task counts as done only when every copy was.
                        return matches
                            .iter()
                            .map(|&i| old[i].completed_at)
                            .collect::<Option<Vec<_>>>()
                            .and_then(|times| times.into_iter().min());
                    }
                    let unclaimed = matches.into_iter().find(|&i| !claimed[i])?;
                    claimed[unclaimed] = true;
                    old[unclaimed].completed_at
                })
                .collect();
            delete_tasks(&txn, &session_id).await?;
            insert_tasks(&txn, &session_id, tasks, carried, now).await?;
        }

        let dto = assemble_one(&txn, updated).await?;
        txn.commit().await?;
        Ok(dto)
    }

    /// Deletes a session and its tasks together.
    ///
    /// # Errors
    ///
    /// Returns a `RecordNotFound` database error when no session has the id.
    pub async fn delete(db: &DatabaseConnection, id: String) -> Result<(), ServiceError> {
        let txn = begin_write(db).await?;
        let existing = PrepSession::find_by_id(id)
            .one(&txn)
            .await?
            .ok_or(DbErr::RecordNotFound("Prep session not found".to_string()))?;
        delete_tasks(&txn, &existing.id).await?;
        existing.delete(&txn).await?;
        txn.commit().await?;
        Ok(())
    }

    /// Marks a task complete or incomplete and returns the stored task.
    /// Completing a task that is already complete keeps its original time.
    ///
    /// # Errors
    ///
    /// Returns a `RecordNotFound` database error when no task has the id.
    pub async fn set_task_completed(
        db: &DatabaseConnection,
        task_id: &str,
        completed: bool,
    ) -> Result<PrepTaskDto, ServiceError> {
        let txn = begin_write(db).await?;
        let existing = PrepTask::find_by_id(task_id)
            .one(&txn)
            .await?
            .ok_or(DbErr::RecordNotFound("Prep task not found".to_string()))?;
        let completed_at = if completed {
            Some(existing.completed_at.unwrap_or_else(Utc::now))
        } else {
            None
        };
        let mut task: prep_task::ActiveModel = existing.into();
        task.completed_at = Set(completed_at);
        let updated = task.update(&txn).await?;
        txn.commit().await?;
        Ok(task_to_dto(updated)?)
    }
}

/// Removes a meal id from every task that lists it. A task left with no
/// meals stays. Runs inside the caller's transaction.
pub(crate) async fn remove_meal_from_tasks<C: ConnectionTrait>(
    txn: &C,
    meal_id: &str,
) -> Result<(), DbErr> {
    detach_meal_from_tasks(txn, meal_id, |_| true).await
}

/// Removes a meal id from the tasks that list it and for which `detach`
/// returns true. A task left with no meals stays. Runs inside the caller's
/// transaction.
pub(crate) async fn detach_meal_from_tasks<C: ConnectionTrait>(
    txn: &C,
    meal_id: &str,
    detach: impl Fn(&prep_task::Model) -> bool,
) -> Result<(), DbErr> {
    let rows = PrepTask::find()
        .filter(sea_orm::sea_query::Expr::cust_with_values(
            "instr(meal_ids, ?) > 0",
            [format!("\"{meal_id}\"")],
        ))
        .all(txn)
        .await?;
    for row in rows {
        if !detach(&row) {
            continue;
        }
        let ids: Vec<String> = match serde_json::from_str(&row.meal_ids) {
            Ok(ids) => ids,
            Err(e) => {
                tracing::warn!(
                    task_id = %row.id,
                    error = %e,
                    "prep task meal_ids is not valid JSON; left unchanged"
                );
                continue;
            }
        };
        if !ids.iter().any(|id| id == meal_id) {
            continue;
        }
        let remaining: Vec<String> = ids.into_iter().filter(|id| id != meal_id).collect();
        let mut task: prep_task::ActiveModel = row.into();
        task.meal_ids = Set(to_json(&remaining)?);
        task.update(txn).await?;
    }
    Ok(())
}
