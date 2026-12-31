//! People-related MCP input/output types, conversions, and the Markdown
//! renderer backing the `fewd://family/overview` resource.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::dto::UpdatePersonDto;
use crate::entities::person;

use super::common::{blank_to_none, parse_json, parse_optional_json};

#[derive(Debug, Serialize, JsonSchema)]
pub struct PersonWithPrefs {
    pub name: String,
    pub dietary_goals: Option<String>,
    pub dislikes: Vec<String>,
    pub favorites: Vec<String>,
    pub notes: Option<String>,
    pub drink_preferences: Vec<String>,
    pub drink_dislikes: Vec<String>,
    /// Daily nutrition targets; absent when none of the four is set.
    pub targets: Option<NutritionTargetsOut>,
}

/// A person's daily nutrition targets. Calories are kilocalories and the
/// rest are grams; a target nobody has set is null.
#[derive(Debug, Serialize, JsonSchema)]
pub struct NutritionTargetsOut {
    pub calories: Option<i32>,
    pub protein_grams: Option<i32>,
    pub carbs_grams: Option<i32>,
    pub fat_grams: Option<i32>,
}

fn targets_out(person: &person::Model) -> Option<NutritionTargetsOut> {
    let targets = NutritionTargetsOut {
        calories: person.calorie_target,
        protein_grams: person.protein_target_grams,
        carbs_grams: person.carbs_target_grams,
        fat_grams: person.fat_target_grams,
    };
    let any_set = targets.calories.is_some()
        || targets.protein_grams.is_some()
        || targets.carbs_grams.is_some()
        || targets.fat_grams.is_some();
    any_set.then_some(targets)
}

pub fn person_to_prefs(person: &person::Model) -> Result<PersonWithPrefs, String> {
    let dislikes: Vec<String> = parse_json(&person.dislikes, "person dislikes")?;
    let favorites: Vec<String> = parse_json(&person.favorites, "person favorites")?;
    // The `drink_*` columns are nullable in the schema (unlike `dislikes` /
    // `favorites` which are NOT NULL with a `[]` default). Treat a NULL
    // column as an empty list at the MCP boundary so the JSON Schema can
    // expose a uniform `Vec<String>` and the renderer below doesn't need
    // a third "field never set" state alongside "empty list" and
    // "populated list". The write path can still distinguish them — but
    // the read path doesn't need to.
    let drink_preferences: Vec<String> = parse_optional_json(
        person.drink_preferences.as_deref(),
        "person drink_preferences",
    )?
    .unwrap_or_default();
    let drink_dislikes: Vec<String> =
        parse_optional_json(person.drink_dislikes.as_deref(), "person drink_dislikes")?
            .unwrap_or_default();
    Ok(PersonWithPrefs {
        name: person.name.clone(),
        dietary_goals: person.dietary_goals.clone(),
        dislikes,
        favorites,
        notes: person.notes.clone(),
        drink_preferences,
        drink_dislikes,
        targets: targets_out(person),
    })
}

/// Input for the `update_person` MCP tool.
//
// The tool description carries the caller-facing contract. This tool offers
// no clear for `notes` (the web UI clears it with an explicit null over
// HTTP), so `update_person_input_to_dto` turns a blank `notes` into "no
// change" rather than letting `Some("")` act as a back-door clear. An empty
// list passes through as a real write that replaces the stored list, which is
// how bad data gets cleaned up, so it is never coalesced to "no change".
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdatePersonInput {
    pub name: String,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub dislikes: Option<Vec<String>>,
    #[serde(default)]
    pub favorites: Option<Vec<String>>,
    #[serde(default)]
    pub drink_preferences: Option<Vec<String>>,
    #[serde(default)]
    pub drink_dislikes: Option<Vec<String>>,
    /// Daily calorie target in kilocalories, 1 to 10000. Send 0 to clear it.
    #[serde(default)]
    pub calorie_target: Option<i32>,
    /// Daily protein target in grams, 1 to 1000. Send 0 to clear it.
    #[serde(default)]
    pub protein_target_grams: Option<i32>,
    /// Daily carbohydrate target in grams, 1 to 1000. Send 0 to clear it.
    #[serde(default)]
    pub carbs_target_grams: Option<i32>,
    /// Daily fat target in grams, 1 to 1000. Send 0 to clear it.
    #[serde(default)]
    pub fat_target_grams: Option<i32>,
}

/// Map a target input to the DTO's three-state field: 0 clears, any other
/// number is passed on for the service to range-check.
fn target_in(value: Option<i32>) -> Option<Option<i32>> {
    value.map(|n| if n == 0 { None } else { Some(n) })
}

/// Translate `UpdatePersonInput` into the existing `UpdatePersonDto` the
/// service layer accepts. The `name` on the input is the lookup key, NOT a
/// write — the DTO's `name` (which would rename the person) is always left
/// `None` because renames touch other tables that reference person.name and
/// belong in a separate, more deliberate tool.
///
/// `notes` gets one normalization step: empty or whitespace-only input
/// leaves the stored notes unchanged, because this tool cannot clear them.
pub fn update_person_input_to_dto(input: UpdatePersonInput) -> UpdatePersonDto {
    UpdatePersonDto {
        name: None,
        birthdate: None,
        dietary_goals: None,
        is_active: None,
        notes: blank_to_none(input.notes).map(Some),
        dislikes: input.dislikes,
        favorites: input.favorites,
        drink_preferences: input.drink_preferences,
        drink_dislikes: input.drink_dislikes,
        calorie_target: target_in(input.calorie_target),
        protein_target_grams: target_in(input.protein_target_grams),
        carbs_target_grams: target_in(input.carbs_target_grams),
        fat_target_grams: target_in(input.fat_target_grams),
    }
}

/// Render active family members as Markdown for the `fewd://family/overview`
/// resource (and its tool mirror `get_family_overview`). Keeps every person's
/// dietary goals, likes, dislikes, notes, and drink preferences in one place
/// so AI clients that auto-load resources have immediate context.
///
/// Every person's block always emits all seven bullets in the same order so
/// the reader can tell "empty field" from "field not rendered": an empty
/// list, `None`, or whitespace-only value becomes `_none_` rather
/// than a missing line.
pub fn render_family_overview(people: &[person::Model]) -> Result<String, String> {
    let mut out = String::from("# Family overview\n\n");
    if people.is_empty() {
        out.push_str("_No active family members recorded yet._\n");
        return Ok(out);
    }

    for p in people {
        let prefs = person_to_prefs(p)?;
        out.push_str(&format!("## {}\n\n", prefs.name));
        out.push_str(&format!(
            "- **Dietary goals**: {}\n",
            optional_string(prefs.dietary_goals.as_deref())
        ));
        out.push_str(&format!(
            "- **Dislikes**: {}\n",
            list_or_none(&prefs.dislikes)
        ));
        out.push_str(&format!(
            "- **Favorites**: {}\n",
            list_or_none(&prefs.favorites)
        ));
        out.push_str(&format!(
            "- **Notes**: {}\n",
            optional_string(prefs.notes.as_deref())
        ));
        out.push_str(&format!(
            "- **Drink preferences**: {}\n",
            list_or_none(&prefs.drink_preferences)
        ));
        out.push_str(&format!(
            "- **Drink dislikes**: {}\n",
            list_or_none(&prefs.drink_dislikes)
        ));
        out.push_str(&format!(
            "- **Daily targets**: {}\n",
            targets_line(prefs.targets.as_ref())
        ));
        out.push('\n');
    }
    Ok(out)
}

/// Render the targets that are set as `2000 kcal, 120 g protein`, or the
/// none marker when all four are unset.
fn targets_line(targets: Option<&NutritionTargetsOut>) -> String {
    let Some(t) = targets else {
        return NONE_MARKER.to_string();
    };
    let parts: Vec<String> = [
        t.calories.map(|n| format!("{n} kcal")),
        t.protein_grams.map(|n| format!("{n} g protein")),
        t.carbs_grams.map(|n| format!("{n} g carbs")),
        t.fat_grams.map(|n| format!("{n} g fat")),
    ]
    .into_iter()
    .flatten()
    .collect();
    parts.join(", ")
}

const NONE_MARKER: &str = "_none_";

fn list_or_none(items: &[String]) -> String {
    if items.is_empty() {
        NONE_MARKER.to_string()
    } else {
        items.join(", ")
    }
}

fn optional_string(value: Option<&str>) -> String {
    match value.map(str::trim) {
        Some(s) if !s.is_empty() => s.to_string(),
        _ => NONE_MARKER.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{NaiveDate, Utc};

    fn mk_person(name: &str) -> person::Model {
        person::Model {
            id: format!("id-{name}"),
            name: name.to_string(),
            birthdate: NaiveDate::from_ymd_opt(1990, 1, 1).unwrap(),
            dietary_goals: Some("low-carb".into()),
            dislikes: "[\"olives\",\"beets\"]".into(),
            favorites: "[\"pasta\"]".into(),
            notes: Some("picky about onions".into()),
            drink_preferences: Some("[\"whiskey neat\",\"tonic + lime\"]".into()),
            drink_dislikes: Some("[\"gin\"]".into()),
            calorie_target: None,
            protein_target_grams: None,
            carbs_target_grams: None,
            fat_target_grams: None,
            is_active: true,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            mcp_token_hash: None,
            mcp_token_fingerprint: None,
        }
    }

    #[test]
    fn family_overview_renders_markdown() {
        let out = render_family_overview(&[mk_person("Alice"), mk_person("Bob")]).unwrap();
        assert!(out.starts_with("# Family overview"));
        assert!(out.contains("## Alice"));
        assert!(out.contains("## Bob"));
        assert!(out.contains("**Dietary goals**: low-carb"));
        assert!(out.contains("**Dislikes**: olives, beets"));
        assert!(out.contains("**Favorites**: pasta"));
        assert!(out.contains("**Notes**: picky about onions"));
        assert!(out.contains("**Drink preferences**: whiskey neat, tonic + lime"));
        assert!(out.contains("**Drink dislikes**: gin"));
    }

    #[test]
    fn family_overview_shows_targets_and_none_sentinel() {
        let mut set = mk_person("Alice");
        set.calorie_target = Some(2200);
        set.protein_target_grams = Some(140);
        set.fat_target_grams = Some(70);
        let unset = mk_person("Bob");

        let out = render_family_overview(&[set, unset]).unwrap();
        assert!(
            out.contains("**Daily targets**: 2200 kcal, 140 g protein, 70 g fat\n"),
            "{out}"
        );
        assert!(out.contains("**Daily targets**: _none_\n"), "{out}");
    }

    #[test]
    fn family_overview_with_no_people_is_explicit() {
        let out = render_family_overview(&[]).unwrap();
        assert!(out.contains("No active family members"));
    }

    #[test]
    fn family_overview_always_renders_every_bullet_even_when_empty() {
        // Every person section must emit all seven bullets in the same
        // order so an "empty field" can't be mistaken for "not rendered".
        let mut p = mk_person("Vivienne");
        p.dietary_goals = None;
        p.dislikes = "[]".into();
        p.favorites = "[]".into();
        p.notes = None;
        p.drink_preferences = None;
        p.drink_dislikes = Some("[]".into());

        let out = render_family_overview(&[p]).unwrap();
        assert!(out.contains("## Vivienne"));
        assert!(out.contains("**Dietary goals**: _none_"));
        assert!(out.contains("**Dislikes**: _none_"));
        assert!(out.contains("**Favorites**: _none_"));
        assert!(out.contains("**Notes**: _none_"));
        // NULL column and empty-array column both collapse to `_none_` at
        // the MCP boundary — the read surface treats "field never set" and
        // "field explicitly empty" identically.
        assert!(out.contains("**Drink preferences**: _none_"));
        assert!(out.contains("**Drink dislikes**: _none_"));
    }

    #[test]
    fn family_overview_treats_whitespace_only_fields_as_empty() {
        // A dietary_goals of "   " shouldn't be rendered as-is — that's
        // a data-entry artifact, not a meaningful value.
        let mut p = mk_person("Whitespace");
        p.dietary_goals = Some("   ".into());
        p.notes = Some("\t\n".into());

        let out = render_family_overview(&[p]).unwrap();
        assert!(out.contains("**Dietary goals**: _none_"));
        assert!(out.contains("**Notes**: _none_"));
    }

    #[test]
    fn person_to_prefs_parses_json_arrays() {
        let prefs = person_to_prefs(&mk_person("Alice")).unwrap();
        assert_eq!(prefs.name, "Alice");
        assert_eq!(prefs.dislikes, vec!["olives", "beets"]);
        assert_eq!(prefs.favorites, vec!["pasta"]);
        assert_eq!(
            prefs.drink_preferences,
            vec!["whiskey neat", "tonic + lime"]
        );
        assert_eq!(prefs.drink_dislikes, vec!["gin"]);
    }

    #[test]
    fn person_to_prefs_null_drink_columns_decode_as_empty_vec() {
        // The schema permits NULL in drink_preferences / drink_dislikes,
        // and `person_to_prefs` collapses NULL → empty list so JSON Schema
        // can expose a non-nullable `Vec<String>`.
        let mut p = mk_person("Sober");
        p.drink_preferences = None;
        p.drink_dislikes = None;
        let prefs = person_to_prefs(&p).unwrap();
        assert!(prefs.drink_preferences.is_empty());
        assert!(prefs.drink_dislikes.is_empty());
    }

    #[test]
    fn person_to_prefs_rejects_malformed_json() {
        let mut p = mk_person("Broken");
        p.dislikes = "not-json".into();
        let err = person_to_prefs(&p).unwrap_err();
        assert!(err.contains("person dislikes"));
    }

    #[test]
    fn person_to_prefs_rejects_malformed_drink_json() {
        // Same diagnostic path as the food-side `dislikes` malformed-JSON
        // case, just routed through `parse_optional_json` (since the
        // column is `Option<String>`).
        let mut p = mk_person("Broken");
        p.drink_preferences = Some("not-json".into());
        let err = person_to_prefs(&p).unwrap_err();
        assert!(
            err.contains("person drink_preferences"),
            "error must name the offending field: {err}"
        );
    }

    #[test]
    fn update_person_input_to_dto_drops_the_lookup_name_and_forwards_writable_fields() {
        // `name` on the input is the lookup key — it must NOT propagate
        // into `UpdatePersonDto.name` (which would rename the row).
        let input = UpdatePersonInput {
            name: "Alice".into(),
            notes: Some("needs smaller portion".into()),
            dislikes: None,
            favorites: Some(vec!["mac and cheese".into()]),
            drink_preferences: None,
            drink_dislikes: None,
            ..Default::default()
        };
        let dto = update_person_input_to_dto(input);
        assert!(
            dto.name.is_none(),
            "lookup name must NOT become a rename: {:?}",
            dto.name
        );
        // Fields the tool deliberately doesn't expose stay None so the
        // service-side `if let Some(...)` guards leave them untouched.
        assert!(dto.birthdate.is_none());
        assert!(dto.dietary_goals.is_none());
        assert!(dto.is_active.is_none());
        // Writable fields forward verbatim.
        assert_eq!(dto.notes, Some(Some("needs smaller portion".to_string())));
        assert_eq!(dto.favorites.unwrap(), vec!["mac and cheese".to_string()]);
        assert!(dto.dislikes.is_none());
        assert!(dto.drink_preferences.is_none());
        assert!(dto.drink_dislikes.is_none());
    }

    #[test]
    fn update_person_input_to_dto_omitting_notes_leaves_them_unchanged() {
        // An omitted `notes` must stay "leave unchanged", never a clear.
        let dto = update_person_input_to_dto(UpdatePersonInput {
            name: "Alice".into(),
            notes: None,
            dislikes: Some(vec!["olives".into()]),
            favorites: None,
            drink_preferences: None,
            drink_dislikes: None,
            ..Default::default()
        });
        assert_eq!(dto.notes, None);
        assert_eq!(dto.dietary_goals, None);
    }

    #[test]
    fn update_person_input_to_dto_normalizes_empty_notes_to_none() {
        // Empty and whitespace-only `notes` inputs must mean "no change"
        // at this boundary, because this tool offers no clear; otherwise
        // the caller could persist `Some("")` as a back-door clear (the
        // family-overview renderer collapses it to `_none_`). The four
        // list fields don't get the same treatment: `Some(vec![])` is
        // documented as a legitimate "replace with empty" write.
        for raw in ["", " ", "  \t\n  "] {
            let dto = update_person_input_to_dto(UpdatePersonInput {
                name: "Alice".into(),
                notes: Some(raw.into()),
                dislikes: None,
                favorites: None,
                drink_preferences: None,
                drink_dislikes: None,
                ..Default::default()
            });
            assert!(
                dto.notes.is_none(),
                "empty/whitespace notes ({raw:?}) must coerce to None, got {:?}",
                dto.notes
            );
        }
        // Non-empty notes (even when they contain internal whitespace)
        // forward verbatim so we don't accidentally strip meaningful
        // content.
        let dto = update_person_input_to_dto(UpdatePersonInput {
            name: "Alice".into(),
            notes: Some("  needs smaller portion  ".into()),
            dislikes: None,
            favorites: None,
            drink_preferences: None,
            drink_dislikes: None,
            ..Default::default()
        });
        assert_eq!(
            dto.notes,
            Some(Some("  needs smaller portion  ".to_string()))
        );
    }
}
