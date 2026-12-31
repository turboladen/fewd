//! Error types that flow back through the MCP boundary. Tool handlers wrap
//! these via `tool_user_error(e.to_string())` so the Display string surfaces
//! as a tool-level `CallToolResult { is_error: true, … }`. JSON-RPC protocol
//! errors get rendered as a generic "Tool execution failed" by most MCP
//! clients, with the message dropped — tool-level errors carry the
//! actionable text through to the LLM.

use crate::services::recipe_variant::VariantError;
use crate::services::service_error::{ValidationError, KEEPS_DAYS_RANGE};

/// Error returned when a `create_meal` input references a person name or
/// recipe slug that doesn't exist. The tool handler routes this through
/// `tool_user_error` so the Display string reaches the LLM as actionable
/// retry guidance pointing at the relevant discovery tool.
// Each variant names the kind of reference that failed to resolve.
#[allow(clippy::enum_variant_names)]
#[derive(Debug)]
pub enum ResolveError {
    UnknownPerson(String),
    /// A name shared by two or more deactivated people and by no active one.
    AmbiguousInactivePerson(String),
    UnknownRecipe(String),
    UnknownMeal(String),
    UnknownPrepSession(String),
    /// A task id that is not a task of the named prep session.
    UnknownPrepTask {
        id: String,
        session_id: String,
    },
}

impl std::fmt::Display for ResolveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownPerson(name) => write!(
                f,
                "no active family member named '{name}'. Call list_people to see valid names."
            ),
            Self::AmbiguousInactivePerson(name) => write!(
                f,
                "'{name}' matches more than one deactivated family member, so it cannot be resolved. Remove it from the task's person_names, or reactivate the person in the web app."
            ),
            Self::UnknownMeal(id) => write!(
                f,
                "No meal has id \"{id}\". Call list_meals for the date range to see valid ids."
            ),
            Self::UnknownPrepSession(id) => write!(
                f,
                "No prep session has id \"{id}\". Call list_prep_sessions for the date range to see valid ids."
            ),
            Self::UnknownPrepTask { id, session_id } => write!(
                f,
                "Prep session {session_id} has no task with id \"{id}\". Call get_prep_session for its task ids. Nothing was changed."
            ),
            Self::UnknownRecipe(slug) => write!(
                f,
                "no recipe with slug '{slug}'. Call list_curated_recipes for the shortlist or search_recipes with a filter to see valid slugs."
            ),
        }
    }
}

/// Error returned when a write-tool input fails one of the semantic checks
/// we apply in addition to JSON-schema validation.
#[derive(Debug)]
pub enum InputError {
    NonPositiveServings(i32),
    NonPositiveServingsCount(f64),
    UnknownMealType(String),
    /// A required field is empty or whitespace-only.
    EmptyField(&'static str),
    /// An update sent a blank string for a field that null clears.
    BlankClearableField(&'static str),
    /// A blank string was sent for an optional field that cannot be blank, so
    /// the recovery is to omit it.
    BlankUnclearableField(&'static str),
    /// Carries the rating exactly as the caller sent it.
    //
    // The range check runs on the rounded value, so reporting that instead
    // would reject 5.6 with "(got 6)" — a number the caller never sent.
    RatingOutOfRange(f64),
    InvalidDate {
        field: &'static str,
        value: String,
    },
    ReversedDateRange {
        start_date: String,
        end_date: String,
    },
    DateRangeTooWide {
        days: i64,
        max_days: i64,
    },
    /// Specialized variant for the printable tool's tighter cap. The
    /// generic [`DateRangeTooWide`] message mentions "multi-megabyte
    /// responses" — accurate for the 366-day cap but misleading here,
    /// where the real reason is a single-sheet print fit. `days_inclusive`
    /// and `max_days_inclusive` are inclusive day counts (end − start + 1)
    /// so the error message matches the way the docs describe the cap
    /// ("14 inclusive days") rather than the span ("end − start" = 13).
    PrintableSpanTooWide {
        days_inclusive: i64,
        max_days_inclusive: i64,
    },
    /// A field that's documented as non-empty (overlay `prep_notes` entry,
    /// `use_up_notes` entry, `DontForgetItem.prefix`/`body`) was passed as
    /// an empty / whitespace-only string. Surfaced as a validation error so
    /// the LLM gets clear feedback rather than silently dropping the field.
    EmptyOverlayField {
        field: &'static str,
    },
    /// An overlay collection has more items than the printable can fit on a
    /// single US Letter sheet. Each entry adds a fixed vertical chunk; this
    /// is the only validation strong enough to prevent runaway overflow.
    OverlayListTooLong {
        field: &'static str,
        count: usize,
        max_count: usize,
    },
    /// An `adapt_recipe` call carries no ingredient or instruction change.
    NoAdaptationChanges,
    /// An `adapt_recipe` call sends both `instructions` and
    /// `instruction_edits`.
    ConflictingInstructionChanges,
    /// An `adapt_recipe` ingredient change, numbered from 1, names no
    /// ingredient to replace or remove.
    EmptyIngredientChangeName(usize),
    /// A `create_meal` serving, numbered from 1, has a blank `person_name`.
    EmptyServingPersonName(usize),
    /// A `create_meal` serving, numbered from 1, has a blank `recipe_slug`.
    EmptyServingRecipeSlug(usize),
    /// A `search_recipes` `excludes_for_persons` entry, numbered from 1, is
    /// blank.
    EmptyExcludedPerson(usize),
    /// A `search_recipes` `min_keeps_days` is outside 0 to 365. Carries the
    /// value as the caller sent it.
    MinKeepsDaysOutOfRange(i32),
    /// A prep task, numbered from 1, has a blank `recipe_slug`, or a blank
    /// entry in `person_names`.
    EmptyPrepTaskField {
        number: usize,
        field: &'static str,
    },
    /// An `update_prep_session` call sends `complete_task_ids` or
    /// `reopen_task_ids` together with `tasks`.
    TaskIdsWithNewTaskList,
    /// A task id appears in both `complete_task_ids` and `reopen_task_ids`.
    TaskIdInBothLists(String),
    /// An ingredient or ad-hoc item has a blank name. `location` numbers the
    /// entry from 1, such as `ingredient #2` or `serving #1 item #3`, and
    /// `field` is the blank field within it, such as `or_alternative.name`.
    EmptyIngredientName {
        location: String,
        field: String,
    },
}

impl std::fmt::Display for InputError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            // The service layer enforces the same rule, so both surfaces share
            // its message.
            Self::NonPositiveServings(n) => {
                write!(f, "{}", ValidationError::NonPositiveServings(*n))
            }
            Self::NonPositiveServingsCount(n) => {
                write!(f, "{}", ValidationError::NonPositiveServingsCount(*n))
            }
            Self::UnknownMealType(mt) => write!(
                f,
                "meal_type must be one of Breakfast, Lunch, Dinner, or Snack (case-insensitive; got '{mt}')."
            ),
            Self::EmptyField(field) => write!(f, "{field} must not be empty or whitespace-only."),
            Self::BlankClearableField(field) => write!(
                f,
                "{field} must not be empty or whitespace-only. Send null to clear it, or omit it to leave it unchanged."
            ),
            Self::BlankUnclearableField(field) => write!(
                f,
                "{field} must not be empty or whitespace-only. It cannot be cleared, so omit it to leave it unchanged."
            ),
            Self::RatingOutOfRange(n) => write!(
                f,
                "rating must be a whole number from 1 to 5 (got {n}). Fractional values round to the nearest star. Call unrate_recipe to remove a rating entirely — 0 is not a rating."
            ),
            Self::InvalidDate { field, value } => write!(
                f,
                "{field} must be in YYYY-MM-DD format (got '{value}')."
            ),
            Self::ReversedDateRange {
                start_date,
                end_date,
            } => write!(
                f,
                "end_date ('{end_date}') must be on or after start_date ('{start_date}'). Swap them or pick a forward range."
            ),
            Self::DateRangeTooWide { days, max_days } => write!(
                f,
                "date range spans {days} days, exceeding the {max_days}-day per-call cap. Narrow start_date / end_date and call again — wider sweeps would fan out into a multi-megabyte response."
            ),
            Self::PrintableSpanTooWide {
                days_inclusive,
                max_days_inclusive,
            } => write!(
                f,
                "printable covers {days_inclusive} days, exceeding the {max_days_inclusive}-day cap. Narrow start_date / end_date — fridge-card printables are sized for a single US Letter sheet, and wider windows overflow onto a second page."
            ),
            Self::EmptyOverlayField { field } => write!(
                f,
                "{field} must not be empty or whitespace-only. Either supply a value or omit the field."
            ),
            Self::OverlayListTooLong {
                field,
                count,
                max_count,
            } => write!(
                f,
                "{field} has {count} items, exceeding the {max_count}-item cap. Trim the list — each item adds a fixed vertical chunk to the printable, and wider lists overflow onto a second page."
            ),
            Self::NoAdaptationChanges => write!(
                f,
                "adapt_recipe needs at least one ingredient_changes op or an instruction change (instruction_edits or instructions). To change only the name, description, tags, or notes, call update_recipe on the parent, or create_recipe with parent_recipe_slug to save a linked copy."
            ),
            Self::EmptyIngredientChangeName(number) => write!(
                f,
                "ingredient change #{number}: name must not be empty or whitespace-only. Give the whole name of the ingredient to replace or remove, as get_recipe shows it."
            ),
            Self::MinKeepsDaysOutOfRange(days) => write!(
                f,
                "min_keeps_days must be a whole number of days from {} to {} (got {days}).",
                KEEPS_DAYS_RANGE.start(),
                KEEPS_DAYS_RANGE.end()
            ),
            Self::EmptyServingPersonName(number) => write!(
                f,
                "serving #{number}: person_name must not be empty or whitespace-only. Call list_people for valid names."
            ),
            Self::EmptyServingRecipeSlug(number) => write!(
                f,
                "serving #{number}: recipe_slug must not be empty or whitespace-only. Call list_curated_recipes or search_recipes for a slug."
            ),
            Self::EmptyExcludedPerson(number) => write!(
                f,
                "excludes_for_persons entry #{number} must not be empty or whitespace-only. Remove it, or use a name from list_people."
            ),
            Self::EmptyPrepTaskField { number, field } => write!(
                f,
                "task #{number}: {field} must not be empty or whitespace-only. Remove it, or use a value from {}.",
                if *field == "recipe_slug" { "search_recipes" } else { "list_people" }
            ),
            Self::TaskIdsWithNewTaskList => write!(
                f,
                "send complete_task_ids / reopen_task_ids or tasks, not both: task ids change when tasks is replaced, so progress and a new task list go in separate calls. Call get_prep_session after replacing tasks for the new ids."
            ),
            Self::TaskIdInBothLists(id) => write!(
                f,
                "task id \"{id}\" is in both complete_task_ids and reopen_task_ids. Put it in one of them."
            ),
            Self::EmptyIngredientName { location, field } => write!(
                f,
                "{location}: {field} must not be empty or whitespace-only. Give every ingredient a name, such as \"garlic\" (put preparation like \"minced\" in prep), or leave the entry out."
            ),
            Self::ConflictingInstructionChanges => write!(
                f,
                "send instruction_edits or instructions, not both. Use instruction_edits for targeted find/replace changes, or instructions to replace the whole text."
            ),
        }
    }
}

/// Render a [`VariantError`] for the LLM, adding the MCP tool call that
/// recovers from it. `parent_slug` is the canonical slug of the recipe being
/// adapted.
//
// `VariantError` lives in the service layer and names no tools, so the MCP
// recovery advice is attached here. A malformed parent is a server fault that
// the handler reports as an internal error; it gets no hint. A change after
// the first one runs against what the earlier changes left, which `get_recipe`
// on the parent does not show, so its hint says so.
pub fn variant_error_message(err: &VariantError, parent_slug: &str) -> String {
    let (number, hint) = match err {
        VariantError::AmbiguousIngredient {
            number,
            prep_separation: crate::services::recipe_variant::PrepSeparation::Unseparable,
            ..
        } => (
            *number,
            format!("No adapt_recipe change can target just one of them. Call create_recipe with parent_recipe_slug '{parent_slug}' and the full ingredient list instead, or retry adapt_recipe without this change and then fix the new variant's ingredients with update_recipe on its slug."),
        ),
        VariantError::AmbiguousIngredient {
            number,
            prep_separation: crate::services::recipe_variant::PrepSeparation::Partial,
            ..
        } => (
            *number,
            format!("For an ingredient that shares its prep with another, call create_recipe with parent_recipe_slug '{parent_slug}' and the full ingredient list instead, or retry adapt_recipe without this change and then fix the new variant's ingredients with update_recipe on its slug."),
        ),
        VariantError::UnmatchedIngredient { number, .. }
        | VariantError::AmbiguousIngredient { number, .. } => (
            *number,
            format!("Call get_recipe on '{parent_slug}' for its current ingredient names."),
        ),
        VariantError::EmptyEditFind { number }
        | VariantError::EditNotFound { number, .. }
        | VariantError::EditAmbiguous { number, .. } => (
            *number,
            format!("Call get_recipe on '{parent_slug}' for its current instruction text."),
        ),
        VariantError::EmptyInstructions => {
            return format!(
                "{err} Send `instructions` with the full steps, in place of any `instruction_edits`."
            )
        }
        VariantError::MalformedParent(_) => return err.to_string(),
    };
    if number > 1 {
        format!("{err} {hint} The earlier changes in this call apply first, so #{number} sees what they left rather than the parent as stored.")
    } else {
        format!("{err} {hint}")
    }
}

/// Error returned when a `create_meal` input fails validation OR references
/// a person name or recipe slug that doesn't exist.
#[derive(Debug)]
pub enum CreateMealError {
    Input(InputError),
    Resolve(ResolveError),
}

impl std::fmt::Display for CreateMealError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Input(e) => write!(f, "{e}"),
            Self::Resolve(e) => write!(f, "{e}"),
        }
    }
}

impl From<InputError> for CreateMealError {
    fn from(e: InputError) -> Self {
        Self::Input(e)
    }
}

impl From<ResolveError> for CreateMealError {
    fn from(e: ResolveError) -> Self {
        Self::Resolve(e)
    }
}
