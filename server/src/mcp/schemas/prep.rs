//! Input and output types for the prep session tools.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::dto::{
    CreatePrepSessionDto, PrepSessionDto, PrepTaskDto, PrepTaskInputDto, UpdatePrepSessionDto,
};
use crate::mcp::lookups::{normalize_slug, MealLookups};
use crate::urls::{LinkOut, PublicUrls};

use super::errors::{CreateMealError, InputError, ResolveError};

/// One task of a prep session.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PrepTaskInput {
    /// What to do, such as "Brown the beef for Monday and Wednesday".
    pub text: String,
    /// Minutes the task takes, at least 1. Omit when unknown.
    #[serde(default)]
    pub duration_minutes: Option<i32>,
    /// Slug of the recipe the task is for, as `search_recipes` shows it.
    /// Omit for a task that serves no one recipe.
    #[serde(default)]
    pub recipe_slug: Option<String>,
    /// Ids of the scheduled meals the task covers, as `list_meals` returns
    /// them. A task with no `meal_ids` counts toward no meal, so list every
    /// meal it serves.
    #[serde(default)]
    pub meal_ids: Vec<String>,
    /// Names of the family members the task is for, as `list_people` spells
    /// them. Omit it, or send an empty list, for a task that is for everyone
    /// eating the meal.
    #[serde(default)]
    pub person_names: Option<Vec<String>>,
    /// Whether the task is done. Omit to keep the completion of a task with
    /// the same text and links in the list it replaces, or to start it
    /// incomplete.
    #[serde(default)]
    pub completed: Option<bool>,
}

/// Input for `create_prep_session`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreatePrepSessionInput {
    /// Day of the session in YYYY-MM-DD format.
    pub date: String,
    /// Short name for the session, such as "Sunday prep".
    pub title: String,
    /// Free-form notes for the session.
    #[serde(default)]
    pub notes: Option<String>,
    /// The tasks, in the order to do them.
    #[serde(default)]
    pub tasks: Vec<PrepTaskInput>,
}

/// Input for `update_prep_session`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdatePrepSessionInput {
    /// Id of the session, as `list_prep_sessions` returns it.
    pub id: String,
    /// New day in YYYY-MM-DD format. Omit to leave it unchanged.
    #[serde(default)]
    pub date: Option<String>,
    /// New title. Omit to leave it unchanged.
    #[serde(default)]
    pub title: Option<String>,
    /// New notes. Omit or send null to leave the notes unchanged; this tool
    /// cannot clear them.
    #[serde(default)]
    pub notes: Option<String>,
    /// `true` marks the session skipped and `false` clears that. Omit to
    /// leave it unchanged.
    #[serde(default)]
    pub skipped: Option<bool>,
    /// The complete new task list, which replaces the stored one and gives
    /// every task a new id. It is for changing the plan, not for recording
    /// progress. Resend every task to keep with its `recipe_slug`,
    /// `meal_ids`, `person_names` and `duration_minutes`, or the links are
    /// lost. A task keeps its completion only when its text and its
    /// `recipe_slug`, `meal_ids` and `person_names` are unchanged, or
    /// `completed` is set. Omit to leave the tasks unchanged.
    #[serde(default)]
    pub tasks: Option<Vec<PrepTaskInput>>,
    /// Ids of tasks of this session to mark complete, as `get_prep_session`
    /// returns them. Other tasks are untouched. Not allowed together with
    /// `tasks`.
    #[serde(default)]
    pub complete_task_ids: Option<Vec<String>>,
    /// Ids of tasks of this session to mark not complete again. Not allowed
    /// together with `tasks`, and an id may not also be in
    /// `complete_task_ids`.
    #[serde(default)]
    pub reopen_task_ids: Option<Vec<String>>,
}

/// Input for `get_prep_session` and `delete_prep_session`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PrepSessionIdInput {
    /// Id of the session, as `list_prep_sessions` returns it.
    pub id: String,
}

/// A task of a stored prep session.
#[derive(Debug, Serialize, JsonSchema)]
pub struct PrepTaskOut {
    pub id: String,
    /// Position in the session, from 0.
    pub order_index: i32,
    pub text: String,
    pub duration_minutes: Option<i32>,
    /// Slug of the task's recipe. Null when the task has none or the recipe
    /// has been deleted.
    pub recipe_slug: Option<String>,
    pub meal_ids: Vec<String>,
    /// Names of the people the task is for, including people who have been
    /// deactivated. A person who no longer exists is left out. Empty means
    /// the task is for everyone.
    pub person_names: Vec<String>,
    pub completed: bool,
}

/// A stored prep session.
#[derive(Debug, Serialize, JsonSchema)]
pub struct PrepSessionOut {
    pub id: String,
    /// Day in YYYY-MM-DD format.
    pub date: String,
    pub title: String,
    pub notes: Option<String>,
    pub skipped: bool,
    pub tasks: Vec<PrepTaskOut>,
    #[serde(flatten)]
    pub link: LinkOut,
}

/// Translate task inputs into service inputs, resolving recipe slugs and
/// person names to ids. Meal ids pass through; the caller checks them.
pub fn prep_tasks_to_dtos(
    tasks: Vec<PrepTaskInput>,
    lookups: &MealLookups,
) -> Result<Vec<PrepTaskInputDto>, CreateMealError> {
    tasks
        .into_iter()
        .enumerate()
        .map(|(i, task)| {
            let number = i + 1;
            let recipe_id = match task.recipe_slug {
                None => None,
                Some(raw) => {
                    let slug = normalize_slug(&raw).ok_or(InputError::EmptyPrepTaskField {
                        number,
                        field: "recipe_slug",
                    })?;
                    let id = lookups
                        .recipe_id_for_slug(&slug)
                        .ok_or(ResolveError::UnknownRecipe(raw))?;
                    Some(id.to_string())
                }
            };
            let mut person_ids = Vec::new();
            for name in task.person_names.unwrap_or_default() {
                if name.trim().is_empty() {
                    return Err(InputError::EmptyPrepTaskField {
                        number,
                        field: "person_names",
                    }
                    .into());
                }
                let Some(id) = lookups.person_id_for_name_including_inactive(&name) else {
                    return Err(if lookups.is_ambiguous_inactive_name(&name) {
                        ResolveError::AmbiguousInactivePerson(name)
                    } else {
                        ResolveError::UnknownPerson(name)
                    }
                    .into());
                };
                person_ids.push(id.to_string());
            }
            Ok(PrepTaskInputDto {
                text: task.text,
                duration_minutes: task.duration_minutes,
                recipe_id,
                meal_ids: task.meal_ids,
                person_ids,
                completed: task.completed,
            })
        })
        .collect()
}

pub fn create_prep_session_input_to_dto(
    input: CreatePrepSessionInput,
    lookups: &MealLookups,
) -> Result<CreatePrepSessionDto, CreateMealError> {
    Ok(CreatePrepSessionDto {
        date: input.date,
        title: input.title,
        notes: input.notes,
        tasks: prep_tasks_to_dtos(input.tasks, lookups)?,
    })
}

/// Returns the session id and the service update. A blank `notes` is
/// rejected, since the tool cannot clear notes.
pub fn update_prep_session_input_to_dto(
    input: UpdatePrepSessionInput,
    lookups: &MealLookups,
) -> Result<(String, UpdatePrepSessionDto), CreateMealError> {
    if input.notes.as_deref().is_some_and(|n| n.trim().is_empty()) {
        return Err(InputError::BlankUnclearableField("notes").into());
    }
    let tasks = input
        .tasks
        .map(|tasks| prep_tasks_to_dtos(tasks, lookups))
        .transpose()?;
    Ok((
        input.id,
        UpdatePrepSessionDto {
            date: input.date,
            title: input.title,
            notes: input.notes.map(Some),
            skipped: input.skipped,
            tasks,
        },
    ))
}

fn task_to_out(session_id: &str, task: &PrepTaskDto, lookups: &MealLookups) -> PrepTaskOut {
    let recipe_slug = task.recipe_id.as_deref().and_then(|id| {
        let slug = lookups.recipe_display(id).map(|(slug, _)| slug.to_string());
        if slug.is_none() {
            tracing::warn!(
                session_id,
                task_id = %task.id,
                recipe_id = id,
                "prep task references a recipe that no longer exists; omitting recipe_slug"
            );
        }
        slug
    });
    let person_names = task
        .person_ids
        .iter()
        .filter_map(|id| {
            let name = lookups
                .person_name_including_inactive(id)
                .map(str::to_string);
            if name.is_none() {
                tracing::warn!(
                    session_id,
                    task_id = %task.id,
                    person_id = id.as_str(),
                    "prep task references a person who no longer exists; omitting the name"
                );
            }
            name
        })
        .collect();
    PrepTaskOut {
        id: task.id.clone(),
        order_index: task.order_index,
        text: task.text.clone(),
        duration_minutes: task.duration_minutes,
        recipe_slug,
        meal_ids: task.meal_ids.clone(),
        person_names,
        completed: task.completed_at.is_some(),
    }
}

pub fn prep_session_to_out(
    session: &PrepSessionDto,
    lookups: &MealLookups,
    urls: &PublicUrls,
) -> PrepSessionOut {
    PrepSessionOut {
        id: session.id.clone(),
        date: session.date.clone(),
        title: session.title.clone(),
        notes: session.notes.clone(),
        skipped: session.skipped_at.is_some(),
        tasks: session
            .tasks
            .iter()
            .map(|t| task_to_out(&session.id, t, lookups))
            .collect(),
        link: urls.prep_session(&session.id),
    }
}
