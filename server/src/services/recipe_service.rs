use std::collections::HashSet;

use sea_orm::sea_query::Expr;
use sea_orm::*;

use crate::dto::{CreateRecipeDto, IngredientDto, TimeValueDto, UpdateRecipeDto};
use crate::entities::recipe::{self, Entity as Recipe};
use crate::services::normalize::{
    drop_unusable_import_ingredients, normalize_tags, required_name, required_text,
    trim_ingredient_names, trimmed_or_none,
};
use crate::services::recipe_parser::DEFAULT_SERVINGS;
use crate::services::recipe_scaler::scale_amounts;
use crate::services::recipe_times::{
    drop_unusable_import_times, resolve_times, SentTimes, StoredTimes,
};
use crate::services::service_error::{
    check_keeps_days, whole_star_rating, ServiceError, ValidationError,
};
use crate::services::to_json;

pub struct RecipeService;

/// Scale `existing`'s stored ingredients from its servings to `new_servings`.
///
/// Returns `None` when the count is unchanged, or when the stored count is
/// below 1 and so gives no ratio to scale by.
///
/// # Errors
///
/// Returns `DbErr::Custom` when the stored ingredients JSON does not parse.
fn rescale_stored_ingredients(
    existing: &recipe::Model,
    new_servings: i32,
) -> Result<Option<Vec<IngredientDto>>, DbErr> {
    if new_servings == existing.servings || existing.servings < 1 {
        return Ok(None);
    }
    let stored: Vec<IngredientDto> = serde_json::from_str(&existing.ingredients).map_err(|e| {
        DbErr::Custom(format!(
            "Failed to parse ingredients for recipe {}: {}",
            existing.id, e
        ))
    })?;
    let ratio = f64::from(new_servings) / f64::from(existing.servings);
    // Stored amounts stay at two decimals, so 3 eggs at 1.5x is stored as 4.5.
    // Rounding a discrete count to a whole number here would compound across
    // repeated servings edits and skew the shopping list's per-person math.
    // A servings-only edit (the web edit form or MCP `update_recipe`) lands
    // here, while the Scale panel's "Save as New Recipe" and "Update This
    // Recipe" send the whole-number amounts the user reviewed, including a
    // range that collapsed to a single amount.
    Ok(Some(scale_amounts(&stored, ratio)))
}

/// Replaces a generated recipe's `servings` below 1 with
/// [`DEFAULT_SERVINGS`], logging a warning that names the recipe and the
/// value it replaced. Call it on every recipe the model produces, whether it
/// is saved at once (import) or handed back as a draft the client saves later
/// (adapt, suggest), and on a variant that copies its count from a stored
/// parent.
//
// This follows `drop_unusable_import_times`: the tokens are already spent,
// so a guessed count the person can edit beats losing the recipe. A variant
// spec has no servings field, so its caller could not fix the copied count.
// Direct create calls still reject the same values.
pub fn default_unusable_import_servings(dto: &mut CreateRecipeDto) {
    if dto.servings < 1 {
        tracing::warn!(
            recipe = %dto.name,
            servings = dto.servings,
            default = DEFAULT_SERVINGS,
            "replacing unusable servings in generated recipe"
        );
        dto.servings = DEFAULT_SERVINGS;
    }
}

/// The instructions [`fill_missing_generated_instructions`] stores when the
/// model produced none.
const MISSING_INSTRUCTIONS_PLACEHOLDER: &str = "No instructions were found. Add the steps here.";

/// Replaces a generated recipe's empty or whitespace-only instructions with
/// [`MISSING_INSTRUCTIONS_PLACEHOLDER`], logging a warning that names the
/// recipe.
//
// Create rejects blank instructions. As with servings, an editable
// placeholder beats losing a recipe whose tokens are already spent.
fn fill_missing_generated_instructions(dto: &mut CreateRecipeDto) {
    if dto.instructions.trim().is_empty() {
        tracing::warn!(
            recipe = %dto.name,
            "replacing blank instructions in generated recipe"
        );
        dto.instructions = MISSING_INSTRUCTIONS_PLACEHOLDER.to_string();
    }
}

/// Repairs a recipe the model produced so that create accepts it. It drops
/// unusable times, replaces unusable servings, drops nameless ingredients,
/// and fills in blank instructions, logging a warning for each repair. A
/// blank description, notes, or icon becomes absent. Call it on every
/// recipe the model produces, whether it is saved at once (import) or handed
/// back as a draft the client saves later (adapt, suggest).
//
// Recipes a person wrote, such as a markdown import or a direct create, are
// not repaired: their errors name the field so the person can fix it.
pub fn sanitize_generated_recipe(dto: &mut CreateRecipeDto) {
    drop_unusable_import_times(dto);
    default_unusable_import_servings(dto);
    drop_unusable_import_ingredients(&dto.name, &mut dto.ingredients);
    fill_missing_generated_instructions(dto);
    // MCP `update_recipe` rejects a blank string for these fields, so a
    // stored blank would fail a client that echoes `get_recipe` back.
    for field in [&mut dto.description, &mut dto.notes, &mut dto.icon] {
        if field.as_deref().is_some_and(|text| text.trim().is_empty()) {
            *field = None;
        }
    }
}

/// Filter set for [`RecipeService::search_filtered`]. All fields are optional;
/// callers (the MCP handler) are responsible for refusing the all-empty case
/// before ever reaching the service. Composes at the DB layer so cost grows
/// with the *result* size, not the catalog.
#[derive(Debug, Default, Clone)]
pub struct SearchFilters {
    /// Case-insensitive substring on `name`. Empty / `*` should be normalized
    /// to `None` by the caller; the service applies this verbatim if `Some`.
    pub query: Option<String>,
    /// Lowercased exact-match tags. Multiple tags compose as AND (recipe must
    /// have every listed tag).
    pub tags: Vec<String>,
    /// Maximum recipe total time in minutes, compared against the normalized
    /// `total_minutes` column (so hour-authored recipes match correctly).
    /// Recipes with no `total_time` are excluded, as are rows whose stored
    /// `total_time` unit is unrecognized.
    pub max_total_time_minutes: Option<i32>,
    pub min_rating: Option<f64>,
    pub is_favorite: Option<bool>,
    /// Recipes not planned in at least N days (or never planned).
    pub unplanned_since_days: Option<i32>,
    /// Lowercased substrings — recipe is excluded if ANY ingredient name
    /// contains ANY listed substring (case-insensitive). Already-flattened
    /// across all `excludes_for_persons` resolved in the handler.
    pub excluded_ingredient_substrings: Vec<String>,
    /// Lowercased substrings — recipe matches only if EVERY substring
    /// appears in SOME ingredient name (case-insensitive). Multiple
    /// substrings AND together; each substring may match a different
    /// ingredient. Empty Vec is a no-op (treated as "no filter on this
    /// axis").
    pub included_ingredient_substrings: Vec<String>,
    /// Recipes that keep at least this many days. A recipe with no stored
    /// `keeps_days` never matches.
    pub min_keeps_days: Option<i32>,
}

impl SearchFilters {
    /// True when no filter has been supplied. Mirrors the equivalent guard
    /// in `SearchRecipesParams::validate_has_filter` at the MCP layer; used
    /// by `RecipeService::search_filtered` as defense-in-depth so a caller
    /// that bypasses the schema-level check still gets a loud error.
    pub fn is_empty(&self) -> bool {
        self.query.is_none()
            && self.tags.is_empty()
            && self.max_total_time_minutes.is_none()
            && self.min_rating.is_none()
            && self.is_favorite.is_none()
            && self.unplanned_since_days.is_none()
            && self.excluded_ingredient_substrings.is_empty()
            && self.included_ingredient_substrings.is_empty()
            && self.min_keeps_days.is_none()
    }
}

impl RecipeService {
    pub async fn get_all(db: &DatabaseConnection) -> Result<Vec<recipe::Model>, DbErr> {
        Recipe::find()
            .order_by_asc(recipe::Column::Name)
            .all(db)
            .await
    }

    pub async fn get_by_id(
        db: &DatabaseConnection,
        id: String,
    ) -> Result<Option<recipe::Model>, DbErr> {
        Recipe::find_by_id(id).one(db).await
    }

    pub async fn get_by_slug(
        db: &DatabaseConnection,
        slug: String,
    ) -> Result<Option<recipe::Model>, DbErr> {
        Recipe::find()
            .filter(recipe::Column::Slug.eq(slug))
            .one(db)
            .await
    }

    pub async fn create(
        db: &DatabaseConnection,
        mut data: CreateRecipeDto,
    ) -> Result<recipe::Model, ServiceError> {
        // The name is checked first, as the MCP converter does.
        let name = required_name("name", data.name)?;
        // The shopping list and the scale preview divide by this count.
        if data.servings < 1 {
            return Err(ValidationError::NonPositiveServings(data.servings).into());
        }
        required_text("instructions", &data.instructions)?;
        trim_ingredient_names("ingredients", &mut data.ingredients)?;
        data.keeps_days.map(check_keeps_days).transpose()?;
        let make_ahead_notes = trimmed_or_none(data.make_ahead_notes.take());
        let now = chrono::Utc::now();
        let base_slug = migration::slugify(&name);

        let times = resolve_times(
            StoredTimes::default(),
            &SentTimes {
                prep_time: data.prep_time,
                cook_time: data.cook_time,
                total_time: data.total_time,
            },
        )?;

        // Serialize the JSON fields once; reuse across retries.
        let prep_time = times.prep_time.map(|t| to_json(&t.to_dto())).transpose()?;
        let cook_time = times.cook_time.map(|t| to_json(&t.to_dto())).transpose()?;
        let total_minutes = times.total_time.as_ref().map(|t| t.minutes);
        let total_time = times.total_time.map(|t| to_json(&t.to_dto())).transpose()?;
        let portion_size = data.portion_size.map(|p| to_json(&p)).transpose()?;
        let ingredients = to_json(&data.ingredients)?;
        let nutrition_per_serving = data
            .nutrition_per_serving
            .map(|n| to_json(&n))
            .transpose()?;
        let tags = to_json(&normalize_tags(data.tags))?;

        // Let the DB's UNIQUE index arbitrate slug collisions: try the base slug,
        // then base-2, base-3, ... incrementing on any unique-constraint violation.
        for attempt in 1..=MAX_SLUG_ATTEMPTS {
            let candidate_slug = migration::slug::with_suffix(&base_slug, attempt);
            let model = recipe::ActiveModel {
                id: Set(uuid::Uuid::new_v4().to_string()),
                slug: Set(candidate_slug),
                name: Set(name.clone()),
                description: Set(data.description.clone()),
                source: Set(data.source.clone()),
                source_url: Set(data.source_url.clone()),
                parent_recipe_id: Set(data.parent_recipe_id.clone()),
                prep_time: Set(prep_time.clone()),
                cook_time: Set(cook_time.clone()),
                total_time: Set(total_time.clone()),
                total_minutes: Set(total_minutes),
                servings: Set(data.servings),
                portion_size: Set(portion_size.clone()),
                instructions: Set(data.instructions.clone()),
                ingredients: Set(ingredients.clone()),
                nutrition_per_serving: Set(nutrition_per_serving.clone()),
                tags: Set(tags.clone()),
                notes: Set(data.notes.clone()),
                icon: Set(data.icon.clone()),
                keeps_days: Set(data.keeps_days),
                freezer_friendly: Set(data.freezer_friendly),
                make_ahead_notes: Set(make_ahead_notes.clone()),
                is_favorite: Set(false),
                times_planned: Set(0),
                last_planned: Set(None),
                rating: Set(None),
                created_at: Set(now),
                updated_at: Set(now),
            };

            match model.insert(db).await {
                Ok(r) => return Ok(r),
                Err(e) if is_slug_conflict(&e) => continue,
                Err(e) => return Err(e.into()),
            }
        }
        Err(DbErr::Custom(format!(
            "Could not find a unique recipe slug after {MAX_SLUG_ATTEMPTS} attempts"
        ))
        .into())
    }

    pub async fn update(
        db: &DatabaseConnection,
        id: String,
        mut data: UpdateRecipeDto,
    ) -> Result<recipe::Model, ServiceError> {
        // No check below depends on the stored row, so a bad value answers
        // a validation error even when the id names no recipe.
        let name = data.name.map(|n| required_name("name", n)).transpose()?;
        // A count below 1 would scale every stored amount to zero or below,
        // and nothing could scale them back.
        if let Some(servings) = data.servings.filter(|&s| s < 1) {
            return Err(ValidationError::NonPositiveServings(servings).into());
        }
        if let Some(instructions) = &data.instructions {
            required_text("instructions", instructions)?;
        }
        if let Some(ingredients) = &mut data.ingredients {
            trim_ingredient_names("ingredients", ingredients)?;
        }
        let rating = data
            .rating
            .map(|rating| rating.map(whole_star_rating).transpose())
            .transpose()?;
        if let Some(Some(keeps_days)) = data.keeps_days {
            check_keeps_days(keeps_days)?;
        }

        let existing = Recipe::find_by_id(id)
            .one(db)
            .await?
            .ok_or(DbErr::RecordNotFound("Recipe not found".to_string()))?;

        // A null time clears its column, and clearing a column that is
        // already NULL is no change. A clear never moves the total: the
        // cleared column reaches `resolve_times` as missing, so only a phase
        // sent as a value re-derives the total. An explicit total clear wins
        // over that derivation in the same write.
        let cleared = |sent: &Option<Option<TimeValueDto>>, stored: &Option<String>| {
            matches!(sent, Some(None)) && stored.is_some()
        };
        let clear_prep = cleared(&data.prep_time, &existing.prep_time);
        let clear_cook = cleared(&data.cook_time, &existing.cook_time);
        let clear_total = cleared(&data.total_time, &existing.total_time);
        let mut times = resolve_times(
            StoredTimes {
                prep_time: existing.prep_time.as_deref().filter(|_| !clear_prep),
                cook_time: existing.cook_time.as_deref().filter(|_| !clear_cook),
                total_time: existing.total_time.as_deref().filter(|_| !clear_total),
            },
            &SentTimes {
                prep_time: data.prep_time.flatten(),
                cook_time: data.cook_time.flatten(),
                total_time: data.total_time.flatten(),
            },
        )?;
        if clear_total {
            times.total_time = None;
        }

        // Ingredients sent alongside a new count are taken as already sized
        // for it.
        let rescaled = match (data.servings, &data.ingredients) {
            (Some(servings), None) => rescale_stored_ingredients(&existing, servings)?,
            _ => None,
        };

        let mut recipe: recipe::ActiveModel = existing.into();

        if let Some(name) = name {
            recipe.name = Set(name);
        }
        if let Some(description) = data.description {
            recipe.description = Set(description);
        }
        if clear_prep {
            recipe.prep_time = Set(None);
        }
        if let Some(prep_time) = times.prep_time {
            recipe.prep_time = Set(Some(to_json(&prep_time.to_dto())?));
        }
        if clear_cook {
            recipe.cook_time = Set(None);
        }
        if let Some(cook_time) = times.cook_time {
            recipe.cook_time = Set(Some(to_json(&cook_time.to_dto())?));
        }
        if clear_total {
            recipe.total_minutes = Set(None);
            recipe.total_time = Set(None);
        }
        if let Some(total_time) = times.total_time {
            recipe.total_minutes = Set(Some(total_time.minutes));
            recipe.total_time = Set(Some(to_json(&total_time.to_dto())?));
        }
        if let Some(servings) = data.servings {
            recipe.servings = Set(servings);
        }
        if let Some(portion_size) = data.portion_size {
            recipe.portion_size = Set(portion_size.map(|p| to_json(&p)).transpose()?);
        }
        if let Some(instructions) = data.instructions {
            recipe.instructions = Set(instructions);
        }
        if let Some(ingredients) = data.ingredients.or(rescaled) {
            recipe.ingredients = Set(to_json(&ingredients)?);
        }
        if let Some(nutrition) = data.nutrition_per_serving {
            recipe.nutrition_per_serving = Set(Some(to_json(&nutrition)?));
        }
        if let Some(tags) = data.tags {
            recipe.tags = Set(to_json(&normalize_tags(tags))?);
        }
        if let Some(notes) = data.notes {
            recipe.notes = Set(notes);
        }
        if let Some(icon) = data.icon {
            recipe.icon = Set(icon);
        }
        if let Some(keeps_days) = data.keeps_days {
            recipe.keeps_days = Set(keeps_days);
        }
        if let Some(freezer_friendly) = data.freezer_friendly {
            recipe.freezer_friendly = Set(freezer_friendly);
        }
        if let Some(make_ahead_notes) = data.make_ahead_notes {
            recipe.make_ahead_notes = Set(trimmed_or_none(make_ahead_notes));
        }
        if let Some(is_favorite) = data.is_favorite {
            recipe.is_favorite = Set(is_favorite);
        }
        if let Some(rating) = rating {
            recipe.rating = Set(rating);
        }

        recipe.updated_at = Set(chrono::Utc::now());

        Ok(recipe.update(db).await?)
    }

    pub async fn delete(db: &DatabaseConnection, id: String) -> Result<(), DbErr> {
        Recipe::delete_by_id(id).exec(db).await?;
        Ok(())
    }

    pub async fn search(
        db: &DatabaseConnection,
        query: String,
    ) -> Result<Vec<recipe::Model>, DbErr> {
        Recipe::find()
            .filter(recipe::Column::Name.contains(&query))
            .order_by_asc(recipe::Column::Name)
            .all(db)
            .await
    }

    /// Bounded shortlist for the MCP `list_curated_recipes` tool.
    ///
    /// Policy: every is_favorite first (never truncated — the user's explicit
    /// signal), then most-recently-planned, then top-rated. Deduped by id. Capped
    /// at `max(CURATED_CAP, favorite_count)` so a family with 50 favorites
    /// gets all 50, while a family with 5 favorites gets a 30-row blend.
    /// Within the favorites bucket, ordered by slug ascending — slugs are
    /// always lowercase by construction so the ordering is deterministic
    /// regardless of the original recipe-name capitalization (`Name` ASC
    /// would put "garlicky potatoes" after "Thai Green Curry" because
    /// SQLite's BINARY collation puts uppercase before lowercase).
    pub async fn get_curated(db: &DatabaseConnection) -> Result<Vec<recipe::Model>, DbErr> {
        let favorites = Recipe::find()
            .filter(recipe::Column::IsFavorite.eq(true))
            .order_by_asc(recipe::Column::Slug)
            .all(db)
            .await?;
        // Slug ASC tiebreaker on both buckets: same-second timestamps and
        // same ratings would otherwise let SQLite return rows in
        // implementation-defined order, so the curated shortlist could
        // shift between calls. Slug is the deterministic, stable choice
        // (always lowercase, never rewritten after creation).
        let recent = Recipe::find()
            .filter(recipe::Column::LastPlanned.is_not_null())
            .order_by_desc(recipe::Column::LastPlanned)
            .order_by_asc(recipe::Column::Slug)
            .limit(CURATED_CAP)
            .all(db)
            .await?;
        let top_rated = Recipe::find()
            .filter(recipe::Column::Rating.is_not_null())
            .order_by_desc(recipe::Column::Rating)
            .order_by_asc(recipe::Column::Slug)
            .limit(CURATED_CAP)
            .all(db)
            .await?;

        let target_total = (CURATED_CAP as usize).max(favorites.len());
        let mut seen: HashSet<String> = HashSet::with_capacity(target_total);
        let mut out: Vec<recipe::Model> = Vec::with_capacity(target_total);

        for r in favorites {
            if seen.insert(r.id.clone()) {
                out.push(r);
            }
        }
        for r in recent.into_iter().chain(top_rated) {
            if out.len() >= target_total {
                break;
            }
            if seen.insert(r.id.clone()) {
                out.push(r);
            }
        }
        Ok(out)
    }

    /// Filtered search for the MCP `search_recipes` tool. All clauses compose
    /// at the DB layer (including JSON-field filters via SQLite's `json_each`
    /// / `json_extract`).
    ///
    /// Results are ordered by `slug` ascending — slugs are always lowercase
    /// by construction so the ordering is deterministic regardless of the
    /// original recipe-name capitalization. Sorting by `Name` would use
    /// SQLite's BINARY collation which puts uppercase ASCII before lowercase
    /// (so "garlicky potatoes" would sort after "Thai Green Curry"); slug
    /// avoids the case-folding issue without needing COLLATE NOCASE.
    ///
    /// Rejects the all-default filter set with `DbErr::Custom` so a future
    /// caller that forgets to validate via `SearchRecipesParams::
    /// validate_has_filter` gets a loud error instead of silently returning
    /// the entire catalog (which is exactly what `list_curated_recipes`
    /// exists to replace).
    pub async fn search_filtered(
        db: &DatabaseConnection,
        filters: SearchFilters,
    ) -> Result<Vec<recipe::Model>, DbErr> {
        if filters.is_empty() {
            return Err(DbErr::Custom(
                "RecipeService::search_filtered called with no filters; \
                 callers must validate via SearchRecipesParams::validate_has_filter \
                 before invoking the service"
                    .to_string(),
            ));
        }

        let mut q = Recipe::find();

        if let Some(query) = filters.query.as_deref() {
            q = q.filter(recipe::Column::Name.contains(query));
        }

        for tag in &filters.tags {
            // EXISTS over json_each lets us match exact tags inside the JSON
            // array column without resorting to fragile substring matching on
            // the raw JSON text.
            q = q.filter(Expr::cust_with_values(
                "EXISTS (SELECT 1 FROM json_each(\"recipes\".\"tags\") AS je WHERE LOWER(je.value) = ?)",
                [tag.clone()],
            ));
        }

        if let Some(n) = filters.max_total_time_minutes {
            // Compare the normalized `total_minutes` column (populated from
            // total_time via migration::total_minutes, regardless of whether the
            // unit was minutes or hours). Recipes with NULL total_minutes — no
            // total_time, or a stored total_time whose unit is unrecognized —
            // are excluded (NULL <= n is NULL).
            q = q.filter(recipe::Column::TotalMinutes.lte(n));
        }

        if let Some(min) = filters.min_rating {
            q = q.filter(recipe::Column::Rating.gte(min));
        }

        if let Some(b) = filters.is_favorite {
            q = q.filter(recipe::Column::IsFavorite.eq(b));
        }

        if let Some(days) = filters.unplanned_since_days {
            let cutoff = chrono::Utc::now() - chrono::Duration::days(days as i64);
            q = q.filter(
                Condition::any()
                    .add(recipe::Column::LastPlanned.is_null())
                    .add(recipe::Column::LastPlanned.lt(cutoff)),
            );
        }

        for substring in &filters.excluded_ingredient_substrings {
            // Match against the ingredient `name` field specifically — not the
            // raw JSON blob — so unrelated fields (`prep`, `unit`, `notes`)
            // don't trigger false exclusions. Substring match is intentional
            // (per the bead): "olive oil" is excluded when "olive" is disliked.
            //
            // `instr(haystack, needle) > 0` instead of LIKE because LIKE would
            // treat `%` and `_` in the needle as wildcards. A family member
            // with "100% pure olive oil" or "a_b mix" in their dislikes would
            // otherwise over-match. instr() does true substring matching.
            q = q.filter(Expr::cust_with_values(
                "NOT EXISTS (SELECT 1 FROM json_each(\"recipes\".\"ingredients\") AS ie WHERE instr(LOWER(json_extract(ie.value, '$.name')), ?) > 0)",
                [substring.clone()],
            ));
        }

        for substring in &filters.included_ingredient_substrings {
            // Mirror of the exclude loop above (drops the `NOT`); see that
            // comment for the `instr` vs `LIKE` rationale. One EXISTS per
            // substring (chained `.filter()` calls AND together) matches
            // the bead-specified semantics: every substring must appear
            // in SOME ingredient name, possibly a different one each.
            q = q.filter(Expr::cust_with_values(
                "EXISTS (SELECT 1 FROM json_each(\"recipes\".\"ingredients\") AS ie WHERE instr(LOWER(json_extract(ie.value, '$.name')), ?) > 0)",
                [substring.clone()],
            ));
        }

        if let Some(min) = filters.min_keeps_days {
            // A NULL `keeps_days` fails the comparison, so recipes with no
            // stored value never match.
            q = q.filter(recipe::Column::KeepsDays.gte(min));
        }

        q.order_by_asc(recipe::Column::Slug).all(db).await
    }

    /// Remove a recipe's star rating. Takes the loaded row, which every
    /// caller already holds from resolving the recipe.
    //
    // `update` with `rating: Some(None)` writes the same NULL, but it looks
    // the row up by id again; MCP's `unrate_recipe` already holds the row
    // from resolving its slug. Clearing has to exist because
    // `search_filtered`'s `min_rating` compares `rating >= n` and NULL
    // fails that comparison, so an unrated recipe and a 1-star recipe
    // answer different searches.
    pub async fn clear_rating(
        db: &DatabaseConnection,
        existing: recipe::Model,
    ) -> Result<recipe::Model, DbErr> {
        let mut recipe: recipe::ActiveModel = existing.into();
        recipe.rating = Set(None);
        recipe.updated_at = Set(chrono::Utc::now());

        recipe.update(db).await
    }

    /// Flips the recipe's favorite flag and returns the updated row.
    pub async fn toggle_favorite(
        db: &DatabaseConnection,
        id: String,
    ) -> Result<recipe::Model, DbErr> {
        // The flip is one UPDATE, so concurrent toggles all count, and the
        // read-back inside the transaction sees this call's result.
        let txn = crate::services::begin_write(db).await?;
        let flipped = txn
            .execute(Statement::from_sql_and_values(
                DatabaseBackend::Sqlite,
                "UPDATE recipes SET is_favorite = NOT is_favorite, updated_at = ? WHERE id = ?",
                [chrono::Utc::now().into(), id.clone().into()],
            ))
            .await?;
        if flipped.rows_affected() == 0 {
            return Err(DbErr::RecordNotFound("Recipe not found".to_string()));
        }
        let recipe = Recipe::find_by_id(id)
            .one(&txn)
            .await?
            .ok_or(DbErr::RecordNotFound("Recipe not found".to_string()))?;
        txn.commit().await?;
        Ok(recipe)
    }
}

/// Cap on slug-suffix retries. `recipes` has only one UNIQUE constraint (slug),
/// so any unique violation from INSERT is a slug collision and we bump the suffix.
const MAX_SLUG_ATTEMPTS: u32 = 1000;

/// Soft cap on `get_curated` output. Soft because favorites are never
/// truncated — if a family marks 50 favorites we return all 50.
const CURATED_CAP: u64 = 30;

fn is_slug_conflict(err: &DbErr) -> bool {
    matches!(
        err.sql_err(),
        Some(sea_orm::SqlErr::UniqueConstraintViolation(_))
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dto_with_servings(servings: i32) -> CreateRecipeDto {
        CreateRecipeDto {
            name: "Imported".to_string(),
            description: None,
            source: "url_import".to_string(),
            source_url: None,
            parent_recipe_id: None,
            prep_time: None,
            cook_time: None,
            total_time: None,
            servings,
            portion_size: None,
            instructions: String::new(),
            ingredients: vec![],
            nutrition_per_serving: None,
            tags: vec![],
            notes: None,
            icon: None,
            keeps_days: None,
            freezer_friendly: None,
            make_ahead_notes: None,
        }
    }

    #[test]
    fn default_unusable_import_servings_replaces_nonpositive_with_the_default() {
        for servings in [0, -2] {
            let mut dto = dto_with_servings(servings);
            default_unusable_import_servings(&mut dto);
            assert_eq!(dto.servings, DEFAULT_SERVINGS);
        }
    }

    #[test]
    fn default_unusable_import_servings_leaves_a_valid_count_alone() {
        for servings in [1, 6] {
            let mut dto = dto_with_servings(servings);
            default_unusable_import_servings(&mut dto);
            assert_eq!(dto.servings, servings);
        }
    }

    #[test]
    fn fill_missing_generated_instructions_uses_the_placeholder() {
        for blank in ["", " \n\t"] {
            let mut dto = CreateRecipeDto {
                instructions: blank.to_string(),
                ..dto_with_servings(4)
            };
            fill_missing_generated_instructions(&mut dto);
            assert_eq!(dto.instructions, MISSING_INSTRUCTIONS_PLACEHOLDER);
        }
    }

    async fn setup_db() -> DatabaseConnection {
        use migration::MigratorTrait;
        let db = Database::connect("sqlite::memory:")
            .await
            .expect("in-memory sqlite connects");
        migration::Migrator::up(&db, None)
            .await
            .expect("migrations run");
        db
    }

    #[tokio::test]
    async fn update_rejects_blank_instructions_before_the_lookup() {
        // The id names no recipe, so only a check that runs before the
        // lookup can answer a validation error.
        let db = setup_db().await;
        let err = RecipeService::update(
            &db,
            "no-such-id".to_string(),
            UpdateRecipeDto {
                instructions: Some(" ".to_string()),
                ..Default::default()
            },
        )
        .await
        .expect_err("blank instructions are rejected");
        assert!(
            matches!(
                err,
                ServiceError::Validation(ValidationError::EmptyField {
                    field: "instructions"
                })
            ),
            "{err:?}"
        );
    }
}
