//! Meal-related MCP input/output types, conversions, and resolver helpers.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::dto::{deserialize_prep, CreateMealDto, MealType, PersonServingDto, UpdateMealDto};
use crate::entities::meal;

use crate::mcp::lookups::{normalize_slug, MealLookups};
use crate::services::normalize::person_name_key;
use crate::urls::{LinkOut, PublicUrls};

use super::common::{
    ingredient_in, ingredient_out, parse_json, validate_date_yyyy_mm_dd, IngredientOut,
};
use super::errors::{CreateMealError, InputError, ResolveError};

/// One serving within a meal. The `kind` discriminator distinguishes a recipe
/// assignment from an ad-hoc item list.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ServingOut {
    Recipe {
        person_name: String,
        recipe_slug: String,
        recipe_name: String,
        servings_count: f64,
        notes: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        day_of_note: Option<String>,
    },
    Adhoc {
        person_name: String,
        items: Vec<IngredientOut>,
        notes: Option<String>,
    },
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct MealBrief {
    pub id: String,
    pub date: String,
    pub meal_type: String,
    pub order_index: i32,
    pub servings: Vec<ServingOut>,
    #[serde(flatten)]
    pub link: LinkOut,
}

/// Input for `create_meal`. Uses `person_name` and `recipe_slug` instead of
/// the underlying UUIDs — the tool resolves them.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateMealInput {
    /// Date of the meal in YYYY-MM-DD format.
    pub date: String,
    /// One of "breakfast", "lunch", "dinner", or "snack".
    pub meal_type: String,
    /// Slot position within the day. When omitted, defaults to the
    /// canonical slot for the meal_type (Breakfast=0, Lunch=1, Dinner=2,
    /// Snack=3) so the meal renders in the expected planner slot. Only
    /// override when scheduling a secondary/tertiary meal of the same type
    /// on the same date (e.g. "second dinner").
    #[serde(default)]
    pub order_index: Option<i32>,
    pub servings: Vec<ServingInput>,
}

/// Input for `update_meal`. Only the fields sent are written.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateMealInput {
    /// The meal's `id`, as returned by `list_meals`.
    pub id: String,
    /// New date of the meal in YYYY-MM-DD format.
    #[serde(default)]
    pub date: Option<String>,
    /// New meal type: "breakfast", "lunch", "dinner", or "snack".
    #[serde(default)]
    pub meal_type: Option<String>,
    /// New slot position within the day.
    #[serde(default)]
    pub order_index: Option<i32>,
    /// The complete new list of servings. It replaces the stored list whole,
    /// so include every serving the meal should keep.
    #[serde(default)]
    pub servings: Option<Vec<ServingInput>>,
}

/// Input for `delete_meal`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteMealInput {
    /// The meal's `id`, as returned by `list_meals`.
    pub id: String,
}

/// One serving assignment within a meal. `kind = "recipe"` references an
/// existing recipe; `kind = "adhoc"` carries a loose ingredient list for
/// people who are eating something off-menu.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ServingInput {
    Recipe {
        /// Must match an active family member's name (case-insensitive).
        /// Must not be blank.
        person_name: String,
        /// Must match an existing recipe's slug. Must not be blank.
        recipe_slug: String,
        /// How many recipe-servings this person is eating (e.g. 1.0 for a
        /// standard serving, 0.5 for half). The shopping-list aggregator
        /// scales ingredients by this factor. Defaults to 1.0 (one standard
        /// serving) when omitted.
        #[serde(default = "one_f64")]
        servings_count: f64,
        #[serde(default)]
        notes: Option<String>,
        /// What to do at mealtime once this serving's prep was done ahead, such
        /// as "reheat two squares for 90 seconds and add fruit". Set it only
        /// for make-ahead food; omit it otherwise. A blank value counts as
        /// omitted. `update_meal` replaces servings whole, so a serving sent
        /// without `day_of_note` loses the note it had.
        #[serde(default, deserialize_with = "deserialize_prep")]
        day_of_note: Option<String>,
    },
    Adhoc {
        /// Must match an active family member's name (case-insensitive).
        /// Must not be blank.
        person_name: String,
        /// Ingredients the person is eating without a named recipe.
        items: Vec<IngredientOut>,
        #[serde(default)]
        notes: Option<String>,
    },
}

/// Serde default for `ServingInput::Recipe::servings_count`: one standard
/// serving, the overwhelming common case for this household.
fn one_f64() -> f64 {
    1.0
}

// ─── Read side: meal → MealBrief ────────────────────────────────

pub fn meal_to_brief(
    meal: &meal::Model,
    lookups: &MealLookups,
    urls: &PublicUrls,
) -> Result<MealBrief, String> {
    let servings: Vec<PersonServingDto> = parse_json(&meal.servings, "meal servings")?;
    let servings_out = servings
        .into_iter()
        .map(|s| serving_out(&meal.id, s, lookups))
        .collect::<Vec<_>>();
    Ok(MealBrief {
        id: meal.id.clone(),
        date: meal.date.format("%Y-%m-%d").to_string(),
        meal_type: meal.meal_type.to_string(),
        order_index: meal.order_index,
        servings: servings_out,
        link: urls.meal(&meal.id, None),
    })
}

/// Convert a [`PersonServingDto`] into its LLM-facing form. Dangling
/// references to soft-deleted people or deleted recipes are surfaced with a
/// clearly-unreal placeholder (so the LLM won't try to round-trip the
/// placeholder back through `get_recipe`) and logged as a warning so
/// operators can see referential-integrity drift.
fn serving_out(meal_id: &str, s: PersonServingDto, lookups: &MealLookups) -> ServingOut {
    match s {
        PersonServingDto::Recipe {
            person_id,
            recipe_id,
            servings_count,
            notes,
            day_of_note,
        } => {
            let person_name = resolve_person_name(meal_id, &person_id, lookups);
            let (recipe_slug, recipe_name) = resolve_recipe_info(meal_id, &recipe_id, lookups);
            ServingOut::Recipe {
                person_name,
                recipe_slug,
                recipe_name,
                servings_count,
                notes,
                day_of_note,
            }
        }
        PersonServingDto::Adhoc {
            person_id,
            adhoc_items,
            notes,
        } => {
            let person_name = resolve_person_name(meal_id, &person_id, lookups);
            ServingOut::Adhoc {
                person_name,
                items: adhoc_items.iter().map(ingredient_out).collect(),
                notes,
            }
        }
    }
}

fn resolve_person_name(meal_id: &str, person_id: &str, lookups: &MealLookups) -> String {
    match lookups.person_display_name(person_id) {
        Some(name) => name.to_string(),
        None => {
            tracing::warn!(
                meal_id,
                person_id,
                "meal references a person that isn't in the active-family map \
                 (likely soft-deleted). Surfacing as placeholder."
            );
            // A parenthetical sentinel — not a valid name, so the LLM
            // won't attempt to reuse it as an identifier.
            format!("(inactive person, id={person_id})")
        }
    }
}

fn resolve_recipe_info(meal_id: &str, recipe_id: &str, lookups: &MealLookups) -> (String, String) {
    match lookups.recipe_display(recipe_id) {
        Some((slug, name)) => (slug.to_string(), name.to_string()),
        None => {
            tracing::warn!(
                meal_id,
                recipe_id,
                "meal references a recipe that no longer exists. \
                 Surfacing as placeholder."
            );
            (
                "(unknown)".to_string(),
                format!("(deleted recipe, id={recipe_id})"),
            )
        }
    }
}

// ─── Write side: CreateMealInput → CreateMealDto ────────────────

pub fn create_meal_input_to_dto(
    input: CreateMealInput,
    lookups: &MealLookups,
) -> Result<CreateMealDto, CreateMealError> {
    validate_date_yyyy_mm_dd(&input.date, "date")?;

    // The MCP schema keeps meal_type as a lenient String (the LLM sends lowercase);
    // MealType::from_str absorbs the old canonical_meal_type normalizer and the
    // actionable error is preserved via InputError::UnknownMealType.
    let meal_type: MealType = input
        .meal_type
        .parse()
        .map_err(|_| InputError::UnknownMealType(input.meal_type.clone()))?;

    let order_index = input
        .order_index
        .unwrap_or_else(|| default_order_index(meal_type));

    let servings = servings_input_to_dto(input.servings, lookups)?;
    Ok(CreateMealDto {
        date: input.date,
        meal_type,
        order_index,
        servings,
    })
}

/// Converts a list of serving inputs into DTOs, rejecting a non-positive
/// `servings_count` and resolving person names and recipe slugs.
pub fn servings_input_to_dto(
    servings: Vec<ServingInput>,
    lookups: &MealLookups,
) -> Result<Vec<PersonServingDto>, CreateMealError> {
    for s in &servings {
        if let ServingInput::Recipe { servings_count, .. } = s {
            if !servings_count.is_finite() || *servings_count <= 0.0 {
                return Err(InputError::NonPositiveServingsCount(*servings_count).into());
            }
        }
    }
    servings
        .into_iter()
        .enumerate()
        .map(|(index, s)| serving_input_to_dto(index + 1, s, lookups))
        .collect()
}

/// Converts an `update_meal` input into the meal id and the partial update
/// the service applies. Omitted fields stay `None`, so they are not written.
///
/// `stored` is the meal as it is now. Changing `meal_type` without an
/// `order_index` moves a meal that sits in its type's default slot to the new
/// type's default slot, so the planner still shows it; a meal in a custom slot
/// keeps its index.
pub fn update_meal_input_to_dto(
    input: UpdateMealInput,
    stored: &crate::entities::meal::Model,
    lookups: &MealLookups,
) -> Result<(String, UpdateMealDto), CreateMealError> {
    if let Some(date) = &input.date {
        validate_date_yyyy_mm_dd(date, "date")?;
    }
    let meal_type = input
        .meal_type
        .map(|raw| {
            raw.parse::<MealType>()
                .map_err(|_| InputError::UnknownMealType(raw))
        })
        .transpose()?;
    let servings = input
        .servings
        .map(|s| servings_input_to_dto(s, lookups))
        .transpose()?;
    let order_index = input.order_index.or_else(|| {
        let new_type = meal_type?;
        (stored.order_index == default_order_index(stored.meal_type))
            .then(|| default_order_index(new_type))
    });
    Ok((
        input.id,
        UpdateMealDto {
            date: input.date,
            meal_type,
            order_index,
            servings,
        },
    ))
}

/// Default `order_index` for a given canonical meal_type, matching the UI's
/// `DEFAULT_MEALS` slot mapping in `src/components/MealPlanner.tsx`. The
/// planner renders per-day slots by doing strict `meal_type === X &&
/// order_index === Y` equality, so a Dinner at order 0 would silently not
/// appear in any slot even though it's in the data. Snack has no slot in
/// the current UI — it gets 3 as a stable non-colliding default.
fn default_order_index(meal_type: MealType) -> i32 {
    match meal_type {
        MealType::Breakfast => 0,
        MealType::Lunch => 1,
        MealType::Dinner => 2,
        MealType::Snack => 3,
    }
}

// `number` counts servings from 1, so a blank item name is reported by
// position.
fn serving_input_to_dto(
    number: usize,
    serving: ServingInput,
    lookups: &MealLookups,
) -> Result<PersonServingDto, CreateMealError> {
    match serving {
        ServingInput::Recipe {
            person_name,
            recipe_slug,
            servings_count,
            notes,
            day_of_note,
        } => {
            let person_id = resolve_person(number, &person_name, lookups)?;
            let recipe_id = resolve_recipe(number, &recipe_slug, lookups)?;
            Ok(PersonServingDto::Recipe {
                person_id,
                recipe_id,
                servings_count,
                notes,
                day_of_note,
            })
        }
        ServingInput::Adhoc {
            person_name,
            items,
            notes,
        } => {
            let person_id = resolve_person(number, &person_name, lookups)?;
            let adhoc_items = items
                .into_iter()
                .enumerate()
                .map(|(index, item)| {
                    ingredient_in(item).map_err(|field| InputError::EmptyIngredientName {
                        location: format!("serving #{number} item #{}", index + 1),
                        field,
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok(PersonServingDto::Adhoc {
                person_id,
                adhoc_items,
                notes,
            })
        }
    }
}

// A blank name or slug is a missing value, reported for its serving number,
// rather than an unknown one that sends the caller looking for a typo.
fn resolve_person(
    number: usize,
    name: &str,
    lookups: &MealLookups,
) -> Result<String, CreateMealError> {
    if person_name_key(name).is_empty() {
        return Err(InputError::EmptyServingPersonName(number).into());
    }
    lookups
        .person_id_for_name(name)
        .map(|s| s.to_string())
        .ok_or_else(|| ResolveError::UnknownPerson(name.to_string()).into())
}

fn resolve_recipe(
    number: usize,
    slug: &str,
    lookups: &MealLookups,
) -> Result<String, CreateMealError> {
    if normalize_slug(slug).is_none() {
        return Err(InputError::EmptyServingRecipeSlug(number).into());
    }
    lookups
        .recipe_id_for_slug(slug)
        .map(|s| s.to_string())
        .ok_or_else(|| ResolveError::UnknownRecipe(slug.to_string()).into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{NaiveDate, Utc};

    fn mk_lookups() -> MealLookups {
        MealLookups::from_people_and_recipes(
            vec![("pid".into(), "Alice".into())],
            vec![("rid".into(), "carbonara".into(), "Carbonara".into())],
        )
    }

    #[test]
    fn create_meal_input_defaults_order_index_to_ui_slot_for_meal_type() {
        // The MealPlanner UI renders per-day slots by strict equality on
        // both meal_type AND order_index (DEFAULT_MEALS in MealPlanner.tsx).
        // Default order_index must match the slot the LLM would expect for
        // each canonical meal_type.
        for (meal_type, expected_order) in
            [("breakfast", 0), ("lunch", 1), ("dinner", 2), ("snack", 3)]
        {
            let input = CreateMealInput {
                date: "2026-04-22".into(),
                meal_type: meal_type.into(),
                order_index: None,
                servings: vec![],
            };
            let dto = create_meal_input_to_dto(input, &mk_lookups()).unwrap();
            assert_eq!(
                dto.order_index, expected_order,
                "{meal_type} should default to order_index {expected_order}"
            );
        }
    }

    #[test]
    fn create_meal_input_respects_explicit_order_index() {
        // If the LLM passes order_index explicitly, we honor it rather than
        // overriding with the meal-type default.
        let input = CreateMealInput {
            date: "2026-04-22".into(),
            meal_type: "dinner".into(),
            order_index: Some(7),
            servings: vec![ServingInput::Recipe {
                person_name: "Alice".into(),
                recipe_slug: "carbonara".into(),
                servings_count: 1.0,
                notes: None,
                day_of_note: None,
            }],
        };
        let dto = create_meal_input_to_dto(input, &mk_lookups()).unwrap();
        assert_eq!(dto.order_index, 7);
        assert_eq!(dto.servings.len(), 1);
    }

    #[test]
    fn create_meal_input_reports_unknown_recipe_slug_with_helpful_message() {
        let input = CreateMealInput {
            date: "2026-04-22".into(),
            meal_type: "dinner".into(),
            order_index: Some(0),
            servings: vec![ServingInput::Recipe {
                person_name: "Alice".into(),
                recipe_slug: "ghost-recipe".into(),
                servings_count: 1.0,
                notes: None,
                day_of_note: None,
            }],
        };
        let err = create_meal_input_to_dto(input, &mk_lookups()).unwrap_err();
        let msg = format!("{err}");
        assert!(msg.contains("ghost-recipe"));
        assert!(msg.contains("search_recipes"));
    }

    fn meal_with(servings: Vec<ServingInput>) -> CreateMealInput {
        CreateMealInput {
            date: "2026-04-22".into(),
            meal_type: "dinner".into(),
            order_index: None,
            servings,
        }
    }

    fn recipe_serving(person_name: &str, recipe_slug: &str) -> ServingInput {
        ServingInput::Recipe {
            person_name: person_name.into(),
            recipe_slug: recipe_slug.into(),
            servings_count: 1.0,
            notes: None,
            day_of_note: None,
        }
    }

    #[test]
    fn create_meal_input_numbers_a_blank_person_name_in_either_serving_kind() {
        for blank in ["", "  "] {
            for serving in [
                recipe_serving(blank, "carbonara"),
                ServingInput::Adhoc {
                    person_name: blank.into(),
                    items: vec![],
                    notes: None,
                },
            ] {
                let input = meal_with(vec![recipe_serving("Alice", "carbonara"), serving]);
                let err = create_meal_input_to_dto(input, &mk_lookups()).unwrap_err();
                assert!(
                    matches!(
                        err,
                        CreateMealError::Input(InputError::EmptyServingPersonName(2))
                    ),
                    "{blank:?}: {err:?}"
                );
            }
        }
    }

    #[test]
    fn create_meal_input_numbers_a_blank_recipe_slug() {
        let input = meal_with(vec![recipe_serving("Alice", " ")]);
        let err = create_meal_input_to_dto(input, &mk_lookups()).unwrap_err();
        assert!(
            matches!(
                err,
                CreateMealError::Input(InputError::EmptyServingRecipeSlug(1))
            ),
            "{err:?}"
        );
    }

    #[test]
    fn create_meal_input_checks_the_person_before_the_recipe() {
        let input = meal_with(vec![recipe_serving("", "")]);
        let err = create_meal_input_to_dto(input, &mk_lookups()).unwrap_err();
        assert!(
            matches!(
                err,
                CreateMealError::Input(InputError::EmptyServingPersonName(1))
            ),
            "{err:?}"
        );
    }

    #[test]
    fn create_meal_input_reports_unknown_person_name_with_helpful_message() {
        let input = CreateMealInput {
            date: "2026-04-22".into(),
            meal_type: "dinner".into(),
            order_index: None,
            servings: vec![ServingInput::Recipe {
                person_name: "Nobody".into(),
                recipe_slug: "carbonara".into(),
                servings_count: 1.0,
                notes: None,
                day_of_note: None,
            }],
        };
        let err = create_meal_input_to_dto(input, &mk_lookups()).unwrap_err();
        let msg = format!("{err}");
        assert!(msg.contains("Nobody"));
        assert!(msg.contains("list_people"));
    }

    #[test]
    fn create_meal_input_rejects_malformed_date() {
        let input = CreateMealInput {
            date: "not-a-date".into(),
            meal_type: "dinner".into(),
            order_index: None,
            servings: vec![],
        };
        let err = create_meal_input_to_dto(input, &mk_lookups()).unwrap_err();
        let msg = format!("{err}");
        assert!(msg.contains("date"));
        assert!(msg.contains("YYYY-MM-DD"));
        assert!(msg.contains("not-a-date"));
    }

    #[test]
    fn create_meal_input_accepts_valid_date() {
        let input = CreateMealInput {
            date: "2026-04-26".into(),
            meal_type: "dinner".into(),
            order_index: None,
            servings: vec![],
        };
        assert!(create_meal_input_to_dto(input, &mk_lookups()).is_ok());
    }

    #[test]
    fn create_meal_input_rejects_unknown_meal_type() {
        let input = CreateMealInput {
            date: "2026-04-22".into(),
            meal_type: "brunch".into(),
            order_index: None,
            servings: vec![],
        };
        let err = create_meal_input_to_dto(input, &mk_lookups()).unwrap_err();
        let msg = format!("{err}");
        assert!(msg.contains("brunch"));
        assert!(msg.contains("Breakfast"));
    }

    #[test]
    fn create_meal_input_rejects_non_positive_servings_count() {
        let input = CreateMealInput {
            date: "2026-04-22".into(),
            meal_type: "dinner".into(),
            order_index: None,
            servings: vec![ServingInput::Recipe {
                person_name: "Alice".into(),
                recipe_slug: "carbonara".into(),
                servings_count: -1.0,
                notes: None,
                day_of_note: None,
            }],
        };
        let err = create_meal_input_to_dto(input, &mk_lookups()).unwrap_err();
        let msg = format!("{err}");
        assert!(msg.contains("servings_count"));
    }

    #[test]
    fn create_meal_input_rejects_non_finite_servings_count() {
        let input = CreateMealInput {
            date: "2026-04-22".into(),
            meal_type: "dinner".into(),
            order_index: None,
            servings: vec![ServingInput::Recipe {
                person_name: "Alice".into(),
                recipe_slug: "carbonara".into(),
                servings_count: f64::NAN,
                notes: None,
                day_of_note: None,
            }],
        };
        assert!(create_meal_input_to_dto(input, &mk_lookups()).is_err());
    }

    #[test]
    fn create_meal_input_defaults_omitted_servings_count_to_one() {
        // Weak models routinely omit servings_count. Deserializing from JSON
        // (not a struct literal — literals can't exercise serde defaults)
        // must fill it with 1.0 and survive the full input→dto conversion.
        let input: CreateMealInput = serde_json::from_str(
            r#"{
                "date": "2026-04-22",
                "meal_type": "dinner",
                "servings": [
                    {"kind": "recipe", "person_name": "Alice", "recipe_slug": "carbonara"}
                ]
            }"#,
        )
        .expect("minimal payload without servings_count should deserialize");

        let dto = create_meal_input_to_dto(input, &mk_lookups()).unwrap();
        match &dto.servings[0] {
            PersonServingDto::Recipe { servings_count, .. } => {
                assert_eq!(*servings_count, 1.0);
            }
            _ => panic!("expected Recipe serving"),
        }
    }

    #[test]
    fn create_meal_input_honors_explicit_servings_count_from_json() {
        // The default must never clobber a caller-supplied value: a partial
        // serving (0.5) sent in JSON must survive unchanged to the DTO.
        let input: CreateMealInput = serde_json::from_str(
            r#"{
                "date": "2026-04-22",
                "meal_type": "dinner",
                "servings": [
                    {"kind": "recipe", "person_name": "Alice", "recipe_slug": "carbonara", "servings_count": 0.5}
                ]
            }"#,
        )
        .expect("payload with explicit servings_count should deserialize");

        let dto = create_meal_input_to_dto(input, &mk_lookups()).unwrap();
        match &dto.servings[0] {
            PersonServingDto::Recipe { servings_count, .. } => {
                assert_eq!(*servings_count, 0.5);
            }
            _ => panic!("expected Recipe serving"),
        }
    }

    #[test]
    fn create_meal_input_normalizes_meal_type_to_title_case() {
        // Title Case matches the web UI convention (MealPlanner.tsx does
        // strict `meal_type === 'Dinner'` equality).
        for variant in ["dinner", "DINNER", "Dinner", "  Dinner  ", "dINnEr"] {
            let input = CreateMealInput {
                date: "2026-04-22".into(),
                meal_type: variant.into(),
                order_index: None,
                servings: vec![],
            };
            let dto = create_meal_input_to_dto(input, &mk_lookups()).unwrap();
            assert_eq!(
                dto.meal_type,
                MealType::Dinner,
                "expected {variant:?} to normalize to Dinner"
            );
        }
    }

    #[test]
    fn create_meal_input_normalizes_all_four_meal_types() {
        for (input_value, expected) in [
            ("breakfast", MealType::Breakfast),
            ("lunch", MealType::Lunch),
            ("dinner", MealType::Dinner),
            ("snack", MealType::Snack),
        ] {
            let input = CreateMealInput {
                date: "2026-04-22".into(),
                meal_type: input_value.into(),
                order_index: None,
                servings: vec![],
            };
            let dto = create_meal_input_to_dto(input, &mk_lookups()).unwrap();
            assert_eq!(dto.meal_type, expected);
        }
    }

    #[test]
    fn meal_to_brief_surfaces_dangling_recipe_with_unreal_slug() {
        let meal = meal::Model {
            id: "meal-1".into(),
            date: NaiveDate::from_ymd_opt(2026, 4, 24).unwrap(),
            meal_type: MealType::Dinner,
            order_index: 0,
            servings: serde_json::to_string(&[PersonServingDto::Recipe {
                person_id: "alice-id".into(),
                recipe_id: "dangling-recipe-id".into(),
                servings_count: 1.0,
                notes: None,
                day_of_note: None,
            }])
            .unwrap(),
            created_at: Utc::now(),
            updated_at: Utc::now(),
        };
        // Lookups know about Alice but NOT the dangling recipe id.
        let lookups =
            MealLookups::from_people_and_recipes(vec![("alice-id".into(), "Alice".into())], vec![]);

        let brief = meal_to_brief(&meal, &lookups, &PublicUrls::default()).unwrap();
        assert_eq!(brief.servings.len(), 1);
        match &brief.servings[0] {
            ServingOut::Recipe {
                person_name,
                recipe_slug,
                recipe_name,
                ..
            } => {
                assert_eq!(person_name, "Alice");
                // Placeholder is clearly-unreal; the LLM won't try to
                // round-trip it through get_recipe.
                assert_eq!(recipe_slug, "(unknown)");
                assert!(recipe_name.contains("dangling-recipe-id"));
            }
            _ => panic!("expected Recipe serving"),
        }
    }

    #[test]
    fn meal_to_brief_surfaces_dangling_person_with_placeholder() {
        let meal = meal::Model {
            id: "meal-2".into(),
            date: NaiveDate::from_ymd_opt(2026, 4, 24).unwrap(),
            meal_type: MealType::Dinner,
            order_index: 0,
            servings: serde_json::to_string(&[PersonServingDto::Recipe {
                person_id: "ghost".into(),
                recipe_id: "rid".into(),
                servings_count: 1.0,
                notes: None,
                day_of_note: None,
            }])
            .unwrap(),
            created_at: Utc::now(),
            updated_at: Utc::now(),
        };
        let lookups = MealLookups::from_people_and_recipes(
            vec![],
            vec![("rid".into(), "carbonara".into(), "Carbonara".into())],
        );
        let brief = meal_to_brief(&meal, &lookups, &PublicUrls::default()).unwrap();
        match &brief.servings[0] {
            ServingOut::Recipe { person_name, .. } => {
                assert!(person_name.contains("inactive"));
                assert!(person_name.contains("ghost"));
            }
            _ => panic!("expected Recipe serving"),
        }
    }

    #[test]
    fn create_meal_input_rejects_a_blank_adhoc_item_name_by_number() {
        let item = |name: &str| IngredientOut {
            name: name.into(),
            prep: None,
            amount: super::super::common::IngredientAmountOut::Single { value: 1.0 },
            unit: String::new(),
            notes: None,
            or_alternative: None,
        };
        let input = CreateMealInput {
            date: "2026-04-22".into(),
            meal_type: "dinner".into(),
            order_index: None,
            servings: vec![
                ServingInput::Recipe {
                    person_name: "Alice".into(),
                    recipe_slug: "carbonara".into(),
                    servings_count: 1.0,
                    notes: None,
                    day_of_note: None,
                },
                ServingInput::Adhoc {
                    person_name: "Alice".into(),
                    items: vec![item("bread"), item("  ")],
                    notes: None,
                },
            ],
        };
        let msg = create_meal_input_to_dto(input, &mk_lookups())
            .unwrap_err()
            .to_string();
        assert!(
            msg.starts_with("serving #2 item #2: name must not be empty"),
            "{msg}"
        );
    }
}
