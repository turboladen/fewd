use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::NaiveDate;
use sea_orm::DatabaseConnection;

use crate::dto::{MealType, NutritionDto, PersonServingDto};
use crate::entities::recipe;
use crate::services::meal_service::MealService;
use crate::services::person_service::PersonService;
use crate::services::recipe_service::RecipeService;
use crate::services::service_error::ServiceError;

/// Nutrition added up across the servings that carry nutrition data.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct NutritionTotals {
    pub calories: f64,
    pub protein_grams: f64,
    pub carbs_grams: f64,
    pub fat_grams: f64,
}

/// Why a serving is missing from, or only partly in, a person's totals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UncountedReason {
    /// The recipe stores no nutrition, or its nutrition cannot be read.
    RecipeHasNoNutrition,
    /// The recipe states some macros but not the ones in `missing`, which
    /// are field names such as `protein_grams`.
    PartialNutrition { missing: Vec<&'static str> },
    /// The recipe was deleted after the meal was scheduled.
    RecipeMissing,
    /// The serving is an ad-hoc ingredient list, which has no nutrition.
    AdhocItems,
    /// The stored serving count is not a finite number above zero, so the
    /// serving adds nothing to the totals.
    InvalidServingsCount,
}

/// A serving that is absent from the totals, or only partly counted.
#[derive(Debug, Clone, PartialEq)]
pub struct UncountedServing {
    pub meal_id: String,
    pub meal_type: MealType,
    /// The recipe the serving names, or `None` for an ad-hoc serving.
    pub recipe_id: Option<String>,
    pub reason: UncountedReason,
}

/// One person's planned nutrition for one day.
#[derive(Debug, Clone, PartialEq)]
pub struct DayNutrition {
    pub person_id: String,
    pub date: NaiveDate,
    pub totals: NutritionTotals,
    pub uncounted: Vec<UncountedServing>,
}

/// A meal whose stored servings could not be read, so its servings are in
/// nobody's totals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnreadableMeal {
    pub meal_id: String,
    pub date: NaiveDate,
    pub meal_type: MealType,
}

/// The result of summarizing a date range.
#[derive(Debug, Clone, PartialEq)]
pub struct NutritionSummary {
    pub days: Vec<DayNutrition>,
    pub unreadable_meals: Vec<UnreadableMeal>,
}

pub struct NutritionSummaryService;

impl NutritionSummaryService {
    /// Adds up the nutrition of the planned meals from `start` through `end`,
    /// one row per active person and day that has at least one serving, in
    /// date order and then person-id order. A serving contributes its
    /// recipe's per-serving nutrition times `servings_count`.
    ///
    /// `person_ids` limits the rows to those people; `None` includes every
    /// active person. A serving for an inactive or unknown person is
    /// skipped and logged. A meal whose stored servings cannot be read is
    /// listed in `unreadable_meals` and contributes to no total. A recipe
    /// serving whose `servings_count` is not a finite number above zero adds
    /// nothing and is listed as uncounted.
    pub async fn summarize(
        db: &DatabaseConnection,
        start: NaiveDate,
        end: NaiveDate,
        person_ids: Option<&[String]>,
    ) -> Result<NutritionSummary, ServiceError> {
        let meals = MealService::get_all_for_date_range(
            db,
            start.format("%Y-%m-%d").to_string(),
            end.format("%Y-%m-%d").to_string(),
        )
        .await?;
        let active: HashSet<String> = PersonService::get_all(db)
            .await?
            .into_iter()
            .map(|p| p.id)
            .collect();
        let recipes: HashMap<String, recipe::Model> = RecipeService::get_all(db)
            .await?
            .into_iter()
            .map(|r| (r.id.clone(), r))
            .collect();

        let mut days: BTreeMap<(NaiveDate, String), DayNutrition> = BTreeMap::new();
        let mut unreadable_meals = Vec::new();
        for meal in &meals {
            let servings: Vec<PersonServingDto> = match serde_json::from_str(&meal.servings) {
                Ok(servings) => servings,
                Err(err) => {
                    tracing::warn!(meal_id = %meal.id, %err, "skipping meal with unreadable servings");
                    unreadable_meals.push(UnreadableMeal {
                        meal_id: meal.id.clone(),
                        date: meal.date,
                        meal_type: meal.meal_type,
                    });
                    continue;
                }
            };
            for serving in &servings {
                let person_id = match serving {
                    PersonServingDto::Recipe { person_id, .. }
                    | PersonServingDto::Adhoc { person_id, .. } => person_id,
                };
                if !active.contains(person_id) {
                    tracing::warn!(meal_id = %meal.id, %person_id, "skipping serving for a person who is not active");
                    continue;
                }
                if person_ids.is_some_and(|ids| !ids.contains(person_id)) {
                    continue;
                }
                let entry = days
                    .entry((meal.date, person_id.clone()))
                    .or_insert_with(|| DayNutrition {
                        person_id: person_id.clone(),
                        date: meal.date,
                        totals: NutritionTotals::default(),
                        uncounted: Vec::new(),
                    });
                let uncounted = |recipe_id: Option<String>, reason| UncountedServing {
                    meal_id: meal.id.clone(),
                    meal_type: meal.meal_type,
                    recipe_id,
                    reason,
                };
                match serving {
                    PersonServingDto::Adhoc { .. } => {
                        entry
                            .uncounted
                            .push(uncounted(None, UncountedReason::AdhocItems));
                    }
                    PersonServingDto::Recipe {
                        recipe_id,
                        servings_count,
                        ..
                    } => {
                        let Some(recipe) = recipes.get(recipe_id) else {
                            entry.uncounted.push(uncounted(
                                Some(recipe_id.clone()),
                                UncountedReason::RecipeMissing,
                            ));
                            continue;
                        };
                        if !servings_count.is_finite() || *servings_count <= 0.0 {
                            entry.uncounted.push(uncounted(
                                Some(recipe_id.clone()),
                                UncountedReason::InvalidServingsCount,
                            ));
                            continue;
                        }
                        match recipe_nutrition(recipe) {
                            None => entry.uncounted.push(uncounted(
                                Some(recipe_id.clone()),
                                UncountedReason::RecipeHasNoNutrition,
                            )),
                            Some(n) => {
                                let missing = add_scaled(&mut entry.totals, &n, *servings_count);
                                if !missing.is_empty() {
                                    entry.uncounted.push(uncounted(
                                        Some(recipe_id.clone()),
                                        UncountedReason::PartialNutrition { missing },
                                    ));
                                }
                            }
                        }
                    }
                }
            }
        }
        Ok(NutritionSummary {
            days: days.into_values().collect(),
            unreadable_meals,
        })
    }
}

/// The recipe's per-serving nutrition, or `None` when it stores none, when
/// the stored JSON is unreadable, or when every macro is unset.
fn recipe_nutrition(recipe: &recipe::Model) -> Option<NutritionDto> {
    let raw = recipe.nutrition_per_serving.as_deref()?;
    if raw.trim().is_empty() {
        return None;
    }
    let parsed: NutritionDto = match serde_json::from_str(raw) {
        Ok(n) => n,
        Err(err) => {
            tracing::warn!(slug = %recipe.slug, %err, "treating unreadable nutrition as absent");
            return None;
        }
    };
    let any = parsed.calories.is_some()
        || parsed.protein_grams.is_some()
        || parsed.carbs_grams.is_some()
        || parsed.fat_grams.is_some();
    any.then_some(parsed)
}

/// Adds each macro `n` states, scaled by `factor`, to `totals`, and returns
/// the names of the macros it leaves unstated.
fn add_scaled(totals: &mut NutritionTotals, n: &NutritionDto, factor: f64) -> Vec<&'static str> {
    let mut missing = Vec::new();
    let mut add = |value: Option<i32>, slot: &mut f64, name: &'static str| match value {
        Some(v) => *slot += f64::from(v) * factor,
        None => missing.push(name),
    };
    add(n.calories, &mut totals.calories, "calories");
    add(n.protein_grams, &mut totals.protein_grams, "protein_grams");
    add(n.carbs_grams, &mut totals.carbs_grams, "carbs_grams");
    add(n.fat_grams, &mut totals.fat_grams, "fat_grams");
    missing
}
