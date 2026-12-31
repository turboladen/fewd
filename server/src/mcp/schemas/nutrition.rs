//! Input and output types for the `get_nutrition_summary` tool.

use chrono::NaiveDate;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::entities::person;
use crate::mcp::lookups::MealLookups;
use crate::services::nutrition_summary_service::{
    DayNutrition, NutritionTotals, UncountedReason, UncountedServing, UnreadableMeal,
};

use super::common::{validate_date_yyyy_mm_dd, DateRangeParams};
use super::errors::InputError;
use super::people::NutritionTargetsOut;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NutritionSummaryParams {
    /// Inclusive start date in YYYY-MM-DD format.
    pub start_date: String,
    /// Inclusive end date in YYYY-MM-DD format.
    pub end_date: String,
    /// Names of the family members to summarize, as `list_people` spells
    /// them. Omit for everyone.
    #[serde(default)]
    pub person_names: Option<Vec<String>>,
}

impl NutritionSummaryParams {
    /// Checks the dates as `DateRangeParams::validate` does and returns the
    /// parsed range.
    pub fn validate(&self) -> Result<(NaiveDate, NaiveDate), InputError> {
        let range = DateRangeParams {
            start_date: self.start_date.clone(),
            end_date: self.end_date.clone(),
        };
        range.validate()?;
        Ok((
            validate_date_yyyy_mm_dd(&self.start_date, "start_date")?,
            validate_date_yyyy_mm_dd(&self.end_date, "end_date")?,
        ))
    }
}

/// The `get_nutrition_summary` output.
#[derive(Debug, Serialize, JsonSchema)]
pub struct NutritionSummaryOut {
    /// One row per person and day that has servings.
    pub days: Vec<DayNutritionOut>,
    /// Meals whose stored servings could not be read. Their servings are in
    /// nobody's totals, so a day that has such a meal is incomplete. Empty
    /// when every meal could be read.
    pub unreadable_meals: Vec<UnreadableMealOut>,
}

/// A meal that could not be read.
#[derive(Debug, Serialize, JsonSchema)]
pub struct UnreadableMealOut {
    pub meal_id: String,
    /// Day in YYYY-MM-DD format.
    pub date: String,
    pub meal_type: String,
}

/// Planned nutrition for one person on one day.
#[derive(Debug, Serialize, JsonSchema)]
pub struct DayNutritionOut {
    pub person_name: String,
    /// Day in YYYY-MM-DD format.
    pub date: String,
    /// Planned total for the day, rounded to whole numbers. Servings in
    /// `uncounted` add nothing, or only the macros their recipe states.
    pub totals: TotalsOut,
    /// The person's daily targets.
    pub targets: NutritionTargetsOut,
    /// Target minus total, only for the macros that have a target. A
    /// negative number means the plan is over the target.
    pub remaining: RemainingOut,
    /// Servings missing from `totals`, or only partly in them.
    pub uncounted: Vec<UncountedOut>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TotalsOut {
    pub calories: i64,
    pub protein_grams: i64,
    pub carbs_grams: i64,
    pub fat_grams: i64,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct RemainingOut {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub calories: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub protein_grams: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub carbs_grams: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fat_grams: Option<i64>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct UncountedOut {
    pub meal_id: String,
    pub meal_type: String,
    /// Null for an ad-hoc serving and for a recipe that was deleted.
    pub recipe_slug: Option<String>,
    pub reason: String,
}

fn rounded(value: f64) -> i64 {
    value.round() as i64
}

fn totals_out(totals: &NutritionTotals) -> TotalsOut {
    TotalsOut {
        calories: rounded(totals.calories),
        protein_grams: rounded(totals.protein_grams),
        carbs_grams: rounded(totals.carbs_grams),
        fat_grams: rounded(totals.fat_grams),
    }
}

fn reason_text(reason: &UncountedReason) -> String {
    match reason {
        UncountedReason::RecipeHasNoNutrition => {
            "The recipe has no nutrition information, so it adds nothing to the totals.".into()
        }
        UncountedReason::PartialNutrition { missing } => format!(
            "The recipe does not state {}, so the totals for those are low.",
            missing.join(", ")
        ),
        UncountedReason::RecipeMissing => {
            "The recipe was deleted, so its nutrition is unknown.".into()
        }
        UncountedReason::InvalidServingsCount => "The stored serving count is not a positive number, so the serving adds nothing to the totals. Re-save the meal with `update_meal`.".into(),
        UncountedReason::AdhocItems => {
            "Ad-hoc items carry no nutrition information, so they add nothing to the totals.".into()
        }
    }
}

fn uncounted_out(serving: &UncountedServing, lookups: &MealLookups) -> UncountedOut {
    UncountedOut {
        meal_id: serving.meal_id.clone(),
        meal_type: serving.meal_type.to_string(),
        recipe_slug: serving
            .recipe_id
            .as_deref()
            .and_then(|id| lookups.recipe_display(id))
            .map(|(slug, _)| slug.to_string()),
        reason: reason_text(&serving.reason),
    }
}

pub fn unreadable_meal_out(meal: &UnreadableMeal) -> UnreadableMealOut {
    UnreadableMealOut {
        meal_id: meal.meal_id.clone(),
        date: meal.date.format("%Y-%m-%d").to_string(),
        meal_type: meal.meal_type.to_string(),
    }
}

fn remaining(target: Option<i32>, total: i64) -> Option<i64> {
    target.map(|t| i64::from(t) - total)
}

/// Builds the output row for one person-day. Returns `None` when the person
/// has no display name in `lookups`, which means they are no longer active.
pub fn day_nutrition_to_out(
    day: &DayNutrition,
    person: &person::Model,
    lookups: &MealLookups,
) -> Option<DayNutritionOut> {
    let person_name = lookups.person_display_name(&day.person_id)?.to_string();
    let totals = totals_out(&day.totals);
    let remaining = RemainingOut {
        calories: remaining(person.calorie_target, totals.calories),
        protein_grams: remaining(person.protein_target_grams, totals.protein_grams),
        carbs_grams: remaining(person.carbs_target_grams, totals.carbs_grams),
        fat_grams: remaining(person.fat_target_grams, totals.fat_grams),
    };
    Some(DayNutritionOut {
        person_name,
        date: day.date.format("%Y-%m-%d").to_string(),
        totals,
        targets: NutritionTargetsOut {
            calories: person.calorie_target,
            protein_grams: person.protein_target_grams,
            carbs_grams: person.carbs_target_grams,
            fat_grams: person.fat_target_grams,
        },
        remaining,
        uncounted: day
            .uncounted
            .iter()
            .map(|u| uncounted_out(u, lookups))
            .collect(),
    })
}
