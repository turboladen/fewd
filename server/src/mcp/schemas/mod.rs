//! LLM-friendly JSON-schema types for MCP tool inputs and outputs, plus the
//! conversion helpers that translate between domain DTOs and these shapes.
//!
//! Organized by MCP surface area:
//!
//! - [`common`] — shared input types (`EmptyParams`, `DateRangeParams`, …),
//!   bidirectional value types (`IngredientOut`, `TimeOut`, …), and the
//!   low-level conversion helpers both directions use.
//! - [`recipes`] — recipe list/full payloads plus `create_recipe`,
//!   `update_recipe`, `adapt_recipe`, `favorite_recipe`, `rate_recipe`,
//!   `unrate_recipe`, and `read_recipe_page` input.
//! - [`diet_tags`] — canonical diet-tag vocabulary backing the
//!   `list_diet_tags` tool and the `fewd://diet-tags` resource.
//! - [`meals`] — meal list payload, `create_meal` input, and the
//!   slug/name → id resolvers.
//! - [`nutrition`] — `get_nutrition_summary` input and per-person-day output.
//! - [`people`] — family-member payload + the `fewd://family/overview`
//!   Markdown renderer.
//! - [`prep`] — prep session inputs and output for the `*_prep_session`
//!   tools.
//! - [`shopping`] — shopping-list output.
//! - [`errors`] — `InputError`, `ResolveError`, `CreateMealError`, and the
//!   `adapt_recipe` recovery hints. Only `CreateMealError` is re-exported
//!   below (handler.rs's exhaustive match on it needs the type at runtime).
//!   `InputError`, `ResolveError`, and the hints are reached through the
//!   explicit `schemas::errors::` path instead, which keeps clippy quiet
//!   about unused re-exports.
//!
//! All public items used by `handler.rs`'s production code are re-exported
//! at this level so the runtime path can keep a single
//! `use super::schemas::{…}` import.

// Every tool input type, and every type nested inside one, carries
// `#[serde(deny_unknown_fields)]` so a misspelled or unsupported field fails
// the call instead of being dropped. The handler test
// `every_tool_input_schema_denies_unknown_fields` enforces this.
//
// Keep `#[serde(flatten)]` out of tool inputs. serde ignores
// `deny_unknown_fields` on the flattened type. On the outer struct the
// attribute catches a flattened struct's unknown fields, but it reports every
// field of a flattened enum as unknown, so valid input fails too.

mod common;
pub(crate) mod diet_tags;
pub(crate) mod errors;
mod meals;
mod nutrition;
mod people;
mod prep;
pub(crate) mod printable;
mod prompts;
mod recipes;
mod shopping;

// Most re-exports stay scoped to `mcp` (the parent of `schemas`) — the
// schemas exist to feed handler.rs, not the rest of the crate. `printable`
// is the exception: the renderer lives in `services::printable_service` and
// imports the input types directly through this re-export.
pub(crate) use common::validate_date_yyyy_mm_dd;
pub(super) use common::{DateRangeParams, EmptyParams, GetRecipeParams};
pub(super) use diet_tags::{diet_tags_payload, render_diet_tags_markdown};
pub(super) use errors::CreateMealError;
pub(super) use meals::{
    create_meal_input_to_dto, meal_to_brief, update_meal_input_to_dto, CreateMealInput,
    DeleteMealInput, UpdateMealInput,
};
pub(super) use nutrition::{
    day_nutrition_to_out, unreadable_meal_out, NutritionSummaryOut, NutritionSummaryParams,
};
pub(super) use people::{
    person_to_prefs, render_family_overview, update_person_input_to_dto, UpdatePersonInput,
};
pub(super) use prep::{
    create_prep_session_input_to_dto, prep_session_to_out, update_prep_session_input_to_dto,
    CreatePrepSessionInput, PrepSessionIdInput, UpdatePrepSessionInput,
};
pub(super) use printable::PrintableInput;
pub(super) use prompts::{PlanMealsWithPrepArgs, WeeklyDinnerPlanArgs};
pub(super) use recipes::{
    adapt_recipe_input_to_spec, create_recipe_input_to_dto, favorite_recipe_input_to_dto,
    rate_recipe_input_to_dto, recipe_to_brief, recipe_to_full, update_recipe_input_to_dto,
    AdaptRecipeInput, CreateRecipeInput, FavoriteRecipeInput, RateRecipeInput, ReadRecipePageInput,
    RecipePageOut, SearchRecipesParams, UnrateRecipeInput, UpdateRecipeInput,
};
pub(super) use shopping::shopping_item_from_dto;

#[cfg(test)]
mod link_schema_tests {
    use super::meals::MealBrief;
    use super::prep::PrepSessionOut;
    use super::recipes::{RecipeBrief, RecipeFull};

    fn schema<T: schemars::JsonSchema>() -> serde_json::Value {
        serde_json::to_value(schemars::schema_for!(T)).expect("schema serializes")
    }

    // The flattened link fields must appear as ordinary properties, so the
    // generated output schemas describe the `url` the tools return.
    #[test]
    fn link_bearing_outputs_generate_a_schema_with_url_properties() {
        for schema in [
            schema::<MealBrief>(),
            schema::<PrepSessionOut>(),
            schema::<RecipeBrief>(),
            schema::<RecipeFull>(),
        ] {
            let props = &schema["properties"];
            assert!(props.get("url").is_some(), "{schema}");
            assert!(props.get("url_note").is_some(), "{schema}");
        }
    }
}
