//! Derives whether each meal serving's prep is done from prep-session task rows.

use sea_orm::DbErr;
use serde::{Deserialize, Serialize};

use crate::dto::{PersonServingDto, PrepSessionDto, PrepTaskDto};
use crate::entities::meal;
use crate::services::service_error::ServiceError;

/// A prep task that applies to a serving and is not yet complete.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutstandingTask {
    pub session_id: String,
    pub task_id: String,
    pub text: String,
    /// True when the task's session was skipped, so the task will not be done
    /// in that session.
    pub session_skipped: bool,
}

/// Whether the prep for one serving was done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrepState {
    /// Every applicable task is complete.
    Prepped,
    /// At least one applicable task is incomplete.
    NotPrepped { outstanding: Vec<OutstandingTask> },
    /// No task applies to the serving.
    NonePlanned,
}

/// One serving's prep state as sent to the client. `state` is `"prepped"`,
/// `"not_prepped"`, or `"none_planned"`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServingPrepDto {
    pub person_id: String,
    /// The serving's recipe id; `None` for an ad-hoc serving.
    pub recipe_id: Option<String>,
    pub state: String,
    pub outstanding: Vec<OutstandingTask>,
}

/// Returns the prep state of one person's serving in a meal.
///
/// A task applies when its `meal_ids` contains the meal, its `recipe_id` is
/// absent or equals `recipe_id`, and its `person_ids` is empty or contains the
/// person. An ad-hoc serving passes `None` for `recipe_id`, so only tasks with
/// no recipe apply to it. A completed task counts as complete even when its
/// session was skipped. Outstanding tasks come back in the order of
/// `sessions`, then by task `order_index`.
pub fn serving_prep_state(
    meal_id: &str,
    recipe_id: Option<&str>,
    person_id: &str,
    sessions: &[PrepSessionDto],
) -> PrepState {
    let mut any_applies = false;
    let mut outstanding = Vec::new();
    for session in sessions {
        let mut tasks: Vec<&PrepTaskDto> = session.tasks.iter().collect();
        tasks.sort_by_key(|t| t.order_index);
        for task in tasks {
            if !applies(task, meal_id, recipe_id, person_id) {
                continue;
            }
            any_applies = true;
            if task.completed_at.is_none() {
                outstanding.push(OutstandingTask {
                    session_id: session.id.clone(),
                    task_id: task.id.clone(),
                    text: task.text.clone(),
                    session_skipped: session.skipped_at.is_some(),
                });
            }
        }
    }
    if !any_applies {
        PrepState::NonePlanned
    } else if outstanding.is_empty() {
        PrepState::Prepped
    } else {
        PrepState::NotPrepped { outstanding }
    }
}

fn applies(task: &PrepTaskDto, meal_id: &str, recipe_id: Option<&str>, person_id: &str) -> bool {
    task.meal_ids.iter().any(|m| m == meal_id)
        && task_covers_serving(
            task.recipe_id.as_deref(),
            &task.person_ids,
            recipe_id,
            person_id,
        )
}

/// Returns whether a task with this recipe and people covers a serving,
/// leaving the meal out of the test. A task with no recipe covers any recipe,
/// and one with a recipe covers only that recipe. An empty person list covers
/// everyone.
pub(crate) fn task_covers_serving(
    task_recipe_id: Option<&str>,
    task_person_ids: &[String],
    recipe_id: Option<&str>,
    person_id: &str,
) -> bool {
    let recipe_ok = match task_recipe_id {
        None => true,
        Some(task_recipe) => recipe_id == Some(task_recipe),
    };
    recipe_ok && (task_person_ids.is_empty() || task_person_ids.iter().any(|p| p == person_id))
}

/// Returns one entry per serving of `meal`, in stored order.
///
/// # Errors
///
/// Returns a database error when the meal's stored servings cannot be parsed.
pub fn meal_prep(
    meal: &meal::Model,
    sessions: &[PrepSessionDto],
) -> Result<Vec<ServingPrepDto>, ServiceError> {
    let servings: Vec<PersonServingDto> = serde_json::from_str(&meal.servings).map_err(|e| {
        DbErr::Custom(format!(
            "Failed to parse servings for meal {}: {}",
            meal.id, e
        ))
    })?;
    Ok(servings
        .iter()
        .map(|serving| {
            let (person_id, recipe_id) = match serving {
                PersonServingDto::Recipe {
                    person_id,
                    recipe_id,
                    ..
                } => (person_id, Some(recipe_id.as_str())),
                PersonServingDto::Adhoc { person_id, .. } => (person_id, None),
            };
            let (state, outstanding) =
                match serving_prep_state(&meal.id, recipe_id, person_id, sessions) {
                    PrepState::Prepped => ("prepped", Vec::new()),
                    PrepState::NotPrepped { outstanding } => ("not_prepped", outstanding),
                    PrepState::NonePlanned => ("none_planned", Vec::new()),
                };
            ServingPrepDto {
                person_id: person_id.clone(),
                recipe_id: recipe_id.map(str::to_string),
                state: state.to_string(),
                outstanding,
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};

    fn task(
        id: &str,
        order: i32,
        recipe: Option<&str>,
        meals: &[&str],
        people: &[&str],
        done: bool,
    ) -> PrepTaskDto {
        PrepTaskDto {
            id: id.to_string(),
            order_index: order,
            text: format!("text {id}"),
            duration_minutes: None,
            recipe_id: recipe.map(str::to_string),
            meal_ids: meals.iter().map(|s| s.to_string()).collect(),
            person_ids: people.iter().map(|s| s.to_string()).collect(),
            completed_at: done.then(|| Utc.with_ymd_and_hms(2026, 1, 4, 12, 0, 0).unwrap()),
        }
    }

    fn session(id: &str, skipped: bool, tasks: Vec<PrepTaskDto>) -> PrepSessionDto {
        PrepSessionDto {
            id: id.to_string(),
            date: "2026-01-04".to_string(),
            title: "Sunday".to_string(),
            notes: None,
            skipped_at: skipped.then(|| Utc.with_ymd_and_hms(2026, 1, 4, 9, 0, 0).unwrap()),
            tasks,
        }
    }

    #[test]
    fn no_task_serving_the_meal_is_none_planned() {
        let s = vec![session(
            "s1",
            false,
            vec![task("t1", 0, None, &["other"], &[], false)],
        )];
        assert_eq!(
            serving_prep_state("m1", Some("r1"), "p1", &s),
            PrepState::NonePlanned
        );
    }

    #[test]
    fn all_applicable_tasks_done_is_prepped() {
        let s = vec![session(
            "s1",
            false,
            vec![
                task("t1", 0, None, &["m1"], &[], true),
                task("t2", 1, Some("r1"), &["m1"], &[], true),
            ],
        )];
        assert_eq!(
            serving_prep_state("m1", Some("r1"), "p1", &s),
            PrepState::Prepped
        );
    }

    #[test]
    fn one_incomplete_task_is_not_prepped_and_listed() {
        let s = vec![session(
            "s1",
            false,
            vec![
                task("t1", 0, None, &["m1"], &[], true),
                task("t2", 1, None, &["m1"], &[], false),
            ],
        )];
        let PrepState::NotPrepped { outstanding } = serving_prep_state("m1", Some("r1"), "p1", &s)
        else {
            panic!("expected NotPrepped");
        };
        assert_eq!(outstanding.len(), 1);
        assert_eq!(outstanding[0].task_id, "t2");
        assert_eq!(outstanding[0].session_id, "s1");
        assert!(!outstanding[0].session_skipped);
    }

    #[test]
    fn task_for_another_recipe_does_not_apply() {
        let s = vec![session(
            "s1",
            false,
            vec![task("t1", 0, Some("A"), &["m1"], &[], false)],
        )];
        assert_eq!(
            serving_prep_state("m1", Some("B"), "p1", &s),
            PrepState::NonePlanned
        );
    }

    #[test]
    fn task_for_another_person_does_not_apply() {
        let s = vec![session(
            "s1",
            false,
            vec![task("t1", 0, None, &["m1"], &["p2"], false)],
        )];
        assert_eq!(
            serving_prep_state("m1", Some("r1"), "p1", &s),
            PrepState::NonePlanned
        );
    }

    #[test]
    fn empty_person_list_applies_to_everyone() {
        let s = vec![session(
            "s1",
            false,
            vec![task("t1", 0, None, &["m1"], &[], false)],
        )];
        assert!(matches!(
            serving_prep_state("m1", Some("r1"), "p1", &s),
            PrepState::NotPrepped { .. }
        ));
    }

    #[test]
    fn completed_task_in_skipped_session_still_counts() {
        let s = vec![session(
            "s1",
            true,
            vec![task("t1", 0, None, &["m1"], &[], true)],
        )];
        assert_eq!(
            serving_prep_state("m1", Some("r1"), "p1", &s),
            PrepState::Prepped
        );
    }

    #[test]
    fn incomplete_task_in_skipped_session_is_flagged() {
        let s = vec![session(
            "s1",
            true,
            vec![task("t1", 0, None, &["m1"], &[], false)],
        )];
        let PrepState::NotPrepped { outstanding } = serving_prep_state("m1", Some("r1"), "p1", &s)
        else {
            panic!("expected NotPrepped");
        };
        assert!(outstanding[0].session_skipped);
    }

    #[test]
    fn adhoc_serving_matches_only_tasks_without_a_recipe() {
        let s = vec![session(
            "s1",
            false,
            vec![
                task("t1", 0, Some("r1"), &["m1"], &[], false),
                task("t2", 1, None, &["m1"], &[], false),
            ],
        )];
        let PrepState::NotPrepped { outstanding } = serving_prep_state("m1", None, "p1", &s) else {
            panic!("expected NotPrepped");
        };
        assert_eq!(outstanding.len(), 1);
        assert_eq!(outstanding[0].task_id, "t2");
    }

    #[test]
    fn meal_prep_returns_one_entry_per_serving_in_stored_order() {
        let servings = serde_json::json!([
            {"food_type": "recipe", "person_id": "p1", "recipe_id": "r1", "servings_count": 1.0, "notes": null},
            {"food_type": "recipe", "person_id": "p2", "recipe_id": "r2", "servings_count": 1.0, "notes": null},
        ]);
        let m = meal::Model {
            id: "m1".to_string(),
            date: chrono::NaiveDate::from_ymd_opt(2026, 1, 5).unwrap(),
            meal_type: crate::entities::sea_orm_active_enums::MealType::Dinner,
            order_index: 0,
            servings: servings.to_string(),
            created_at: Utc::now(),
            updated_at: Utc::now(),
        };
        let s = vec![session(
            "s1",
            false,
            vec![
                task("t1", 0, Some("r1"), &["m1"], &[], true),
                task("t2", 1, Some("r2"), &["m1"], &[], false),
            ],
        )];
        let out = meal_prep(&m, &s).expect("servings parse");
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].person_id, "p1");
        assert_eq!(out[0].recipe_id.as_deref(), Some("r1"));
        assert_eq!(out[1].recipe_id.as_deref(), Some("r2"));
        assert_eq!(out[0].state, "prepped");
        assert!(out[0].outstanding.is_empty());
        assert_eq!(out[1].person_id, "p2");
        assert_eq!(out[1].state, "not_prepped");
        assert_eq!(out[1].outstanding[0].task_id, "t2");
    }

    #[test]
    fn outstanding_tasks_follow_session_order_then_order_index() {
        let s = vec![
            session(
                "s2",
                false,
                vec![
                    task("b2", 1, None, &["m1"], &[], false),
                    task("b1", 0, None, &["m1"], &[], false),
                ],
            ),
            session("s1", false, vec![task("a1", 0, None, &["m1"], &[], false)]),
        ];
        let PrepState::NotPrepped { outstanding } = serving_prep_state("m1", None, "p1", &s) else {
            panic!("expected NotPrepped");
        };
        let ids: Vec<&str> = outstanding.iter().map(|t| t.task_id.as_str()).collect();
        assert_eq!(ids, ["b1", "b2", "a1"]);
    }

    #[test]
    fn meal_prep_treats_an_adhoc_serving_as_having_no_recipe() {
        let servings = serde_json::json!([
            {"food_type": "adhoc", "person_id": "p1", "adhoc_items": [], "notes": null},
        ]);
        let m = meal::Model {
            id: "m1".to_string(),
            date: chrono::NaiveDate::from_ymd_opt(2026, 1, 5).unwrap(),
            meal_type: crate::entities::sea_orm_active_enums::MealType::Dinner,
            order_index: 0,
            servings: servings.to_string(),
            created_at: Utc::now(),
            updated_at: Utc::now(),
        };
        let s = vec![session(
            "s1",
            false,
            vec![task("t1", 0, Some("r1"), &["m1"], &[], false)],
        )];
        let out = meal_prep(&m, &s).expect("servings parse");
        assert_eq!(out[0].state, "none_planned");
        assert_eq!(out[0].recipe_id, None);
    }

    #[test]
    fn task_naming_the_person_applies_to_them() {
        let s = vec![session(
            "s1",
            false,
            vec![task("t1", 0, None, &["m1"], &["p2", "p1"], false)],
        )];
        let PrepState::NotPrepped { outstanding } = serving_prep_state("m1", Some("r1"), "p1", &s)
        else {
            panic!("expected NotPrepped");
        };
        assert_eq!(outstanding[0].task_id, "t1");
    }

    #[test]
    fn task_naming_the_recipe_applies_to_that_recipe() {
        let s = vec![session(
            "s1",
            false,
            vec![task("t1", 0, Some("r1"), &["m1"], &[], false)],
        )];
        let PrepState::NotPrepped { outstanding } = serving_prep_state("m1", Some("r1"), "p1", &s)
        else {
            panic!("expected NotPrepped");
        };
        assert_eq!(outstanding[0].task_id, "t1");
    }

    #[test]
    fn task_serving_several_meals_applies_to_each() {
        let s = vec![session(
            "s1",
            false,
            vec![task("t1", 0, None, &["m1", "m2"], &[], false)],
        )];
        assert!(matches!(
            serving_prep_state("m2", Some("r1"), "p1", &s),
            PrepState::NotPrepped { .. }
        ));
    }
}
